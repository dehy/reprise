// SPDX-License-Identifier: AGPL-3.0-or-later

//! Publishing a finished snapshot to `<destination>/<dump-id>/`: every file,
//! then the manifest, so a reader never sees a manifest whose files are not
//! all there.

use std::path::Path;

use anyhow::{Context, Result, bail};
use object_store::local::LocalFileSystem;
use object_store::path::Path as Key;
use object_store::{ObjectStore, ObjectStoreExt, WriteMultipart};
use reprise_snapshot::manifest::{self, Manifest};
use tokio::io::AsyncReadExt;
use url::Url;

/// Parts of 64 MB: some S3 providers allow only 1,000 parts per upload, so
/// this keeps the largest file (the release documents, 7 GB) well inside.
const PART: usize = 64 * 1024 * 1024;

/// The store for `s3://bucket/prefix` (credentials from the `AWS_*`
/// environment variables) or `file:///dir`.
fn store(dest: &str) -> Result<(Box<dyn ObjectStore>, Key)> {
    let url = Url::parse(dest).with_context(|| format!("not a URL: {dest}"))?;
    if url.scheme() == "file" {
        // `file://data/x` would quietly mean `/x`: the host part is ignored.
        anyhow::ensure!(
            url.host().is_none(),
            "write file:///absolute/path, not {dest}"
        );
        // Synced like the builder's own writes: the manifest must not reach
        // the disk before the files it lists.
        let store = LocalFileSystem::new().with_fsync(true);
        let prefix = Key::from_url_path(url.path())?;
        return Ok((Box::new(store), prefix));
    }
    // Anything else (`memory://` above all) would report success and keep nothing.
    anyhow::ensure!(
        url.scheme() == "s3",
        "the destination is s3://… or file:///…, not {dest}"
    );
    let aws = std::env::vars().filter(|(k, _)| k.starts_with("AWS_"));
    Ok(object_store::parse_url_opts(&url, aws)?)
}

async fn put_file(store: &dyn ObjectStore, key: &Key, file: &Path) -> Result<()> {
    let mut src = tokio::fs::File::open(file)
        .await
        .with_context(|| file.display().to_string())?;
    let mut upload = WriteMultipart::new_with_chunk_size(store.put_multipart(key).await?, PART);
    // An unfinished multipart upload keeps its parts, and S3 bills them: abort on error.
    let sent: Result<()> = async {
        let mut buf = vec![0; 1 << 20];
        loop {
            let n = src.read(&mut buf).await?;
            if n == 0 {
                return Ok(());
            }
            upload.wait_for_capacity(4).await?;
            upload.write(&buf[..n]);
        }
    }
    .await;
    if let Err(e) = sent {
        let _ = upload.abort().await;
        return Err(e);
    }
    upload.finish().await?;
    Ok(())
}

/// Uploads the snapshot in `dir` to `dest`; returns where it went. Refuses a
/// dump that is already published: snapshots are immutable.
pub async fn upload(dir: &Path, dest: &str) -> Result<String> {
    let manifest = Manifest::open(dir)?;
    let id = crate::dump::check_id(&manifest.dump)?;
    let (store, prefix) = store(dest)?;
    let base = prefix.join(id);
    let manifest_key = base.clone().join(manifest::FILE_NAME);
    match store.head(&manifest_key).await {
        Ok(_) => bail!("{dest}/{id} is already published"),
        Err(object_store::Error::NotFound { .. }) => {}
        Err(e) => return Err(e.into()),
    }
    for f in &manifest.files {
        eprintln!("uploading {}", f.path);
        let key = f.path.split('/').fold(base.clone(), |k, part| k.join(part));
        put_file(store.as_ref(), &key, &dir.join(&f.path)).await?;
    }
    put_file(
        store.as_ref(),
        &manifest_key,
        &dir.join(manifest::FILE_NAME),
    )
    .await?;
    Ok(format!("{}/{id}", dest.trim_end_matches('/')))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    fn tempdir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("reprise-upload-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[tokio::test]
    async fn publishes_a_snapshot_once() {
        let src = tempdir("src");
        std::fs::create_dir_all(src.join("search")).unwrap();
        std::fs::write(src.join("artist.docs"), b"documents").unwrap();
        std::fs::write(src.join("search/meta.json"), b"{}").unwrap();
        Manifest::write(&src, "20261205-002220", BTreeMap::new()).unwrap();

        let dest = tempdir("dest");
        let url = Url::from_directory_path(&dest).unwrap().to_string();
        upload(&src, &url).await.unwrap();

        let published = dest.join("20261205-002220");
        Manifest::open(&published)
            .unwrap()
            .verify(&published)
            .unwrap();
        for bad in ["file://data/snapshots", "memory:///snapshots"] {
            assert!(upload(&src, bad).await.is_err(), "{bad}");
        }
        let again = upload(&src, &url).await.unwrap_err();
        assert!(again.to_string().contains("already published"), "{again}");
    }
}
