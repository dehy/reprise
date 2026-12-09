// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fetching a MusicBrainz full dump and proving it is the one MetaBrainz
//! published: `SHA256SUMS` signed by the dump signing key, then every archive
//! against `SHA256SUMS`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use tokio::io::AsyncWriteExt;

pub const BASE_URL: &str = "https://data.metabrainz.org/pub/musicbrainz/data/fullexport";

/// The archives a snapshot is built from.
pub const ARCHIVES: [&str; 4] = [
    "mbdump.tar.bz2",
    "mbdump-derived.tar.bz2",
    "mbdump-cover-art-archive.tar.bz2",
    "mbdump-event-art-archive.tar.bz2",
];

/// The MusicBrainz data dump signing key, as a binary keyring for `gpgv`.
/// Fingerprint D5E6 3B4B DCCE 1956 4294 8684 B8FC 2375 C777 580F.
const SIGNING_KEY: &[u8] = include_bytes!("../keys/musicbrainz-dumps.gpg");

pub const USER_AGENT: &str = concat!(
    "reprise/",
    env!("CARGO_PKG_VERSION"),
    " ( https://github.com/dehy/reprise )"
);

/// A dump id looks like `20261205-002220`. Anything else is refused before it
/// becomes part of a URL or a path.
pub fn check_id(id: &str) -> Result<&str> {
    let b = id.as_bytes();
    ensure!(
        b.len() == 15
            && b[8] == b'-'
            && b.iter()
                .enumerate()
                .all(|(i, c)| i == 8 || c.is_ascii_digit()),
        "not a dump id: {id:?}"
    );
    Ok(id)
}

pub fn client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(30))
        // Between two reads, not for the whole download: an archive takes minutes.
        .read_timeout(Duration::from_secs(120))
        .build()?)
}

/// The id of the newest full dump.
pub async fn latest(client: &reqwest::Client) -> Result<String> {
    let text = client
        .get(format!("{BASE_URL}/LATEST"))
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    Ok(check_id(text.trim())?.to_owned())
}

async fn download(client: &reqwest::Client, url: &str, dest: &Path) -> Result<()> {
    let tmp = dest.with_extension("part");
    let mut resp = client.get(url).send().await?.error_for_status()?;
    let mut file = tokio::fs::File::create(&tmp)
        .await
        .with_context(|| tmp.display().to_string())?;
    while let Some(chunk) = resp.chunk().await? {
        file.write_all(&chunk).await?;
    }
    file.sync_all().await?;
    tokio::fs::rename(&tmp, dest).await?;
    Ok(())
}

/// Downloads `SHA256SUMS`, its signature and the archives of dump `id` into
/// `dir/<id>/`, then verifies them; returns that directory. Files already
/// there are kept and verified, so an interrupted fetch resumes.
pub async fn fetch(client: &reqwest::Client, id: &str, dir: &Path) -> Result<PathBuf> {
    let id = check_id(id)?;
    // One directory per dump: files of another dump are never reused.
    let dir = &dir.join(id);
    tokio::fs::create_dir_all(dir).await?;
    for name in ["SHA256SUMS", "SHA256SUMS.asc"].iter().chain(&ARCHIVES) {
        let dest = dir.join(name);
        if !dest.exists() {
            eprintln!("downloading {name}");
            download(client, &format!("{BASE_URL}/{id}/{name}"), &dest).await?;
        }
    }
    verify_signature(dir)?;
    verify_archives(dir, &ARCHIVES)?;
    Ok(dir.to_owned())
}

/// Checks `SHA256SUMS.asc` against `SHA256SUMS` with `gpgv` and the pinned key.
pub fn verify_signature(dir: &Path) -> Result<()> {
    let keyring = dir.join("signing-key.gpg");
    std::fs::write(&keyring, SIGNING_KEY)?;
    // gpgv reads a relative keyring path from its home directory: pass it absolute.
    let keyring = std::path::absolute(&keyring)?;
    let out = Command::new("gpgv")
        .arg("--keyring")
        .arg(&keyring)
        .arg(dir.join("SHA256SUMS.asc"))
        .arg(dir.join("SHA256SUMS"))
        .output()
        .context("running gpgv (install the gpgv package)")?;
    if !out.status.success() {
        bail!(
            "SHA256SUMS is not signed by the MusicBrainz dump signing key:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    Ok(())
}

/// The expected SHA-256 of `name` in a `SHA256SUMS` file.
fn expected<'a>(sums: &'a str, name: &str) -> Option<&'a str> {
    sums.lines().find_map(|line| {
        let (hash, file) = line.split_once(' ')?;
        (file.trim_start_matches(['*', ' ']) == name).then_some(hash)
    })
}

/// Checks every archive against `SHA256SUMS`. Run after `verify_signature`.
/// An archive that fails is deleted, so the next fetch downloads it again.
pub fn verify_archives(dir: &Path, names: &[&str]) -> Result<()> {
    let sums = std::fs::read_to_string(dir.join("SHA256SUMS"))?;
    for name in names {
        let want = expected(&sums, name).with_context(|| format!("{name} is not in SHA256SUMS"))?;
        let path = dir.join(name);
        let got = reprise_snapshot::sha256_file(&path)?;
        if got != want {
            std::fs::remove_file(&path)?;
            bail!("{name}: checksum {got} differs from SHA256SUMS; deleted, fetch again");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/dump");

    fn tempdir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("reprise-dump-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn copy_fixtures(dir: &Path) {
        for f in ["SHA256SUMS", "SHA256SUMS.asc"] {
            std::fs::copy(Path::new(FIXTURES).join(f), dir.join(f)).unwrap();
        }
    }

    #[test]
    fn accepts_only_dump_ids() {
        assert!(check_id("20261205-002220").is_ok());
        for bad in [
            "",
            "latest",
            "20261205002220",
            "2026120-5002220",
            "../../etc/x1234",
            "20261205-00222a",
        ] {
            assert!(check_id(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn accepts_the_real_signature() {
        let dir = tempdir("sig-ok");
        copy_fixtures(&dir);
        verify_signature(&dir).unwrap();
    }

    #[test]
    fn refuses_a_changed_sums_file() {
        let dir = tempdir("sig-bad");
        copy_fixtures(&dir);
        let sums = std::fs::read_to_string(dir.join("SHA256SUMS")).unwrap();
        std::fs::write(dir.join("SHA256SUMS"), sums.replacen('4', "5", 1)).unwrap();
        assert!(verify_signature(&dir).is_err());
    }

    #[test]
    fn checks_archives_against_the_sums() {
        let dir = tempdir("sums");
        std::fs::write(dir.join("mbdump.tar.bz2"), b"documents").unwrap();
        std::fs::write(
            dir.join("SHA256SUMS"),
            "9b16b44d0e0a5cac4f968befb0b5b5eba913f9ef3dfa1501ed728b6ead72a357 *mbdump.tar.bz2\n",
        )
        .unwrap();
        verify_archives(&dir, &["mbdump.tar.bz2"]).unwrap();
        std::fs::write(dir.join("mbdump.tar.bz2"), b"tampered!").unwrap();
        assert!(verify_archives(&dir, &["mbdump.tar.bz2"]).is_err());
        assert!(
            !dir.join("mbdump.tar.bz2").exists(),
            "a bad archive is deleted"
        );
        assert!(verify_archives(&dir, &["mbdump-derived.tar.bz2"]).is_err());
    }

    #[test]
    fn reads_both_sums_formats() {
        let sums = "aa *mbdump.tar.bz2\nbb  mbdump-derived.tar.bz2\n";
        assert_eq!(expected(sums, "mbdump.tar.bz2"), Some("aa"));
        assert_eq!(expected(sums, "mbdump-derived.tar.bz2"), Some("bb"));
        assert_eq!(expected(sums, "mbdump-edit.tar.bz2"), None);
    }
}
