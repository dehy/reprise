// SPDX-License-Identifier: AGPL-3.0-or-later

//! `manifest.json`: what a snapshot holds. It is written last, so a directory
//! without one is an incomplete snapshot and is never served.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{Error, Result};

/// Format version this code writes. A reader accepts any minor version of
/// its own major version.
pub const FORMAT_MAJOR: u32 = 1;
pub const FORMAT_MINOR: u32 = 0;
pub const FILE_NAME: &str = "manifest.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// `major.minor`.
    pub format: String,
    /// The MusicBrainz dump the snapshot was built from, e.g. `20261205-002220`.
    pub dump: String,
    /// Number of entities per type.
    pub counts: BTreeMap<String, u64>,
    /// Every other file of the snapshot, sorted by path.
    pub files: Vec<FileEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileEntry {
    /// Relative to the snapshot directory, `/`-separated.
    pub path: String,
    pub size: u64,
    /// Lowercase hex.
    pub sha256: String,
}

fn io<T>(path: &Path, r: std::io::Result<T>) -> Result<T> {
    r.map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })
}

fn corrupt(path: &Path, reason: &'static str) -> Error {
    Error::Corrupt {
        path: path.to_owned(),
        reason,
    }
}

fn sha256(path: &Path) -> Result<String> {
    let mut file = io(path, File::open(path))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = io(path, file.read(&mut buf))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Every file under `dir` except the manifest, as sorted `/`-separated paths.
fn list(dir: &Path, prefix: &str, out: &mut Vec<String>) -> Result<()> {
    for entry in io(dir, std::fs::read_dir(dir))? {
        let entry = io(dir, entry)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let rel = format!("{prefix}{name}");
        if io(&entry.path(), entry.file_type())?.is_dir() {
            list(&entry.path(), &format!("{rel}/"), out)?;
        } else if rel != FILE_NAME && rel != format!("{FILE_NAME}.tmp") {
            out.push(rel);
        }
    }
    out.sort();
    Ok(())
}

/// A manifest path is relative and stays inside the snapshot directory.
fn safe(dir: &Path, rel: &str) -> Result<PathBuf> {
    let p = Path::new(rel);
    if rel.is_empty() || !p.components().all(|c| matches!(c, Component::Normal(_))) {
        return Err(corrupt(
            &dir.join(FILE_NAME),
            "file path leaves the snapshot",
        ));
    }
    Ok(dir.join(p))
}

impl Manifest {
    /// Hashes every file in `dir`, then writes the manifest, last.
    pub fn write(dir: &Path, dump: &str, counts: BTreeMap<String, u64>) -> Result<Self> {
        let mut paths = Vec::new();
        list(dir, "", &mut paths)?;
        let files = paths
            .into_iter()
            .map(|rel| {
                let p = dir.join(&rel);
                Ok(FileEntry {
                    size: io(&p, std::fs::metadata(&p))?.len(),
                    sha256: sha256(&p)?,
                    path: rel,
                })
            })
            .collect::<Result<_>>()?;
        let manifest = Self {
            format: format!("{FORMAT_MAJOR}.{FORMAT_MINOR}"),
            dump: dump.to_owned(),
            counts,
            files,
        };
        let path = dir.join(FILE_NAME);
        let tmp = dir.join(format!("{FILE_NAME}.tmp"));
        let mut json = serde_json::to_vec_pretty(&manifest)
            .map_err(|_| corrupt(&path, "manifest does not serialise"))?;
        json.push(b'\n');
        io(&tmp, std::fs::write(&tmp, json))?;
        io(&tmp, File::open(&tmp).and_then(|f| f.sync_all()))?;
        // The rename makes the snapshot complete in one step.
        io(&path, std::fs::rename(&tmp, &path))?;
        Ok(manifest)
    }

    /// Reads the manifest, checks its format version and that every file it
    /// lists is present with its size. Cheap: hashes nothing.
    pub fn open(dir: &Path) -> Result<Self> {
        let path = dir.join(FILE_NAME);
        let bytes = match std::fs::read(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(Error::Incomplete(dir.to_owned()));
            }
            r => io(&path, r)?,
        };
        let manifest: Self =
            serde_json::from_slice(&bytes).map_err(|_| corrupt(&path, "manifest is not valid"))?;
        let major = manifest
            .format
            .split('.')
            .next()
            .and_then(|m| m.parse().ok());
        if major != Some(FORMAT_MAJOR) {
            return Err(Error::UnsupportedFormat(manifest.format));
        }
        for f in &manifest.files {
            let p = safe(dir, &f.path)?;
            if io(&p, std::fs::metadata(&p))?.len() != f.size {
                return Err(corrupt(&p, "size differs from the manifest"));
            }
        }
        Ok(manifest)
    }

    /// Recomputes every file's SHA-256. Run it once after a download, before
    /// the snapshot is served.
    pub fn verify(&self, dir: &Path) -> Result<()> {
        for f in &self.files {
            let p = safe(dir, &f.path)?;
            if sha256(&p)? != f.sha256 {
                return Err(corrupt(&p, "checksum differs from the manifest"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("reprise-manifest-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("search")).unwrap();
        std::fs::write(dir.join("release.docs"), b"documents").unwrap();
        std::fs::write(dir.join("release.idx"), b"index").unwrap();
        std::fs::write(dir.join("search/meta.json"), b"{}").unwrap();
        dir
    }

    fn counts() -> BTreeMap<String, u64> {
        BTreeMap::from([("release".to_owned(), 3)])
    }

    #[test]
    fn writes_opens_and_verifies() {
        let dir = snapshot("ok");
        let written = Manifest::write(&dir, "20261205-002220", counts()).unwrap();
        let paths: Vec<&str> = written.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, ["release.docs", "release.idx", "search/meta.json"]);
        // `printf documents | shasum -a 256`
        assert_eq!(
            written.files[0].sha256,
            "9b16b44d0e0a5cac4f968befb0b5b5eba913f9ef3dfa1501ed728b6ead72a357"
        );
        assert_eq!(written.files[0].size, 9);
        let opened = Manifest::open(&dir).unwrap();
        assert_eq!(opened, written);
        opened.verify(&dir).unwrap();
        // Same files, same manifest, byte for byte.
        let first = std::fs::read(dir.join(FILE_NAME)).unwrap();
        Manifest::write(&dir, "20261205-002220", counts()).unwrap();
        assert_eq!(std::fs::read(dir.join(FILE_NAME)).unwrap(), first);
    }

    #[test]
    fn refuses_a_snapshot_without_manifest() {
        let dir = snapshot("missing");
        assert!(matches!(Manifest::open(&dir), Err(Error::Incomplete(_))));
    }

    #[test]
    fn refuses_a_changed_file() {
        let dir = snapshot("changed");
        Manifest::write(&dir, "d", counts()).unwrap();
        std::fs::write(dir.join("release.idx"), b"INDEX").unwrap();
        let m = Manifest::open(&dir).unwrap();
        assert!(matches!(m.verify(&dir), Err(Error::Corrupt { .. })));
        std::fs::write(dir.join("release.idx"), b"short").unwrap();
        std::fs::write(dir.join("release.docs"), b"doc").unwrap();
        assert!(matches!(Manifest::open(&dir), Err(Error::Corrupt { .. })));
    }

    #[test]
    fn refuses_an_unknown_major_version() {
        let dir = snapshot("version");
        let mut m = Manifest::write(&dir, "d", counts()).unwrap();
        m.format = "2.0".to_owned();
        std::fs::write(dir.join(FILE_NAME), serde_json::to_vec(&m).unwrap()).unwrap();
        assert!(matches!(
            Manifest::open(&dir),
            Err(Error::UnsupportedFormat(v)) if v == "2.0"
        ));
        m.format = "1.7".to_owned();
        std::fs::write(dir.join(FILE_NAME), serde_json::to_vec(&m).unwrap()).unwrap();
        assert!(Manifest::open(&dir).is_ok());
    }

    #[test]
    fn refuses_paths_outside_the_snapshot() {
        let dir = snapshot("escape");
        let mut m = Manifest::write(&dir, "d", counts()).unwrap();
        for bad in ["../outside", "/etc/passwd", "search/../../x", ""] {
            m.files[0].path = bad.to_owned();
            std::fs::write(dir.join(FILE_NAME), serde_json::to_vec(&m).unwrap()).unwrap();
            assert!(
                matches!(Manifest::open(&dir), Err(Error::Corrupt { .. })),
                "{bad}"
            );
        }
    }
}
