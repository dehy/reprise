// SPDX-License-Identifier: AGPL-3.0-or-later

//! Pulling the newest snapshot from where the builder uploads them, and
//! switching to it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use object_store::path::Path as Key;
use object_store::{ObjectStore, ObjectStoreExt};
use reprise_snapshot::destination::{self, is_dump_id};
use reprise_snapshot::manifest::{self, Manifest};
use tokio::io::AsyncWriteExt;

use crate::snapshot::{Live, Snapshot};

/// How often the destination is checked for a newer snapshot.
const EVERY: Duration = Duration::from_secs(3600);
/// Bytes per request when downloading a file.
const RANGE: u64 = 64 * 1024 * 1024;

pub struct Source {
    store: Box<dyn ObjectStore>,
    prefix: Key,
}

impl Source {
    pub fn new(dest: &str) -> Result<Self> {
        let (store, prefix) = destination::store(dest)?;
        Ok(Self { store, prefix })
    }

    /// The newest dump published with its manifest, the last file uploaded.
    pub async fn newest(&self) -> Result<Option<String>> {
        let list = self.store.list_with_delimiter(Some(&self.prefix)).await?;
        let mut ids: Vec<_> = list
            .common_prefixes
            .iter()
            .filter_map(|p| p.filename())
            .filter(|id| is_dump_id(id))
            .map(str::to_owned)
            .collect();
        ids.sort();
        for id in ids.into_iter().rev() {
            let key = self
                .prefix
                .clone()
                .join(id.as_str())
                .join(manifest::FILE_NAME);
            match self.store.head(&key).await {
                Ok(_) => return Ok(Some(id)),
                Err(object_store::Error::NotFound { .. }) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(None)
    }

    /// Downloads dump `id` to `data/<id>/`, every file checked against the
    /// manifest; a failed download leaves only `data/<id>.partial/`.
    pub async fn fetch(&self, id: &str, data: &Path) -> Result<PathBuf> {
        if !is_dump_id(id) {
            bail!("not a dump id: {id:?}");
        }
        let (part, done) = (data.join(format!("{id}.partial")), data.join(id));
        let _ = tokio::fs::remove_dir_all(&part).await;
        tokio::fs::create_dir_all(&part).await?;
        let base = self.prefix.clone().join(id);
        self.copy(
            &base.clone().join(manifest::FILE_NAME),
            &part.join(manifest::FILE_NAME),
        )
        .await?;
        let m = Manifest::read(&part)?;
        for f in &m.files {
            let to = manifest::safe(&part, &f.path)?;
            if let Some(dir) = to.parent() {
                tokio::fs::create_dir_all(dir).await?;
            }
            let key = f.path.split('/').fold(base.clone(), |k, p| k.join(p));
            self.copy(&key, &to).await?;
        }
        let checked = part.clone();
        tokio::task::spawn_blocking(move || m.verify(&checked)).await??;
        tokio::fs::rename(&part, &done).await?;
        Ok(done)
    }

    /// Copies one object to `to`, in ranges, so no file is held in memory.
    async fn copy(&self, key: &Key, to: &Path) -> Result<()> {
        let size = self
            .store
            .head(key)
            .await
            .with_context(|| key.to_string())?
            .size;
        let mut file = tokio::fs::File::create(to).await?;
        let mut at = 0;
        while at < size {
            let end = (at + RANGE).min(size);
            file.write_all(&self.store.get_range(key, at..end).await?)
                .await?;
            at = end;
        }
        file.sync_all().await?;
        Ok(())
    }
}

/// The newest complete snapshot already in `data`, if any.
pub fn local(data: &Path) -> Result<Option<PathBuf>> {
    let mut ids = Vec::new();
    for entry in std::fs::read_dir(data).with_context(|| data.display().to_string())? {
        let name = entry?.file_name();
        if let Some(id) = name.to_str().filter(|id| is_dump_id(id)) {
            ids.push(id.to_owned());
        }
    }
    ids.sort();
    Ok(ids.pop().map(|id| data.join(id)))
}

/// Checks `source` every hour and switches to a newer snapshot when there is
/// one; then deletes every other snapshot and download in `data`.
pub async fn follow(source: Source, data: PathBuf, live: Arc<Live>) {
    let mut failed = None;
    loop {
        if let Err(e) = update(&source, &data, &live, &mut failed).await {
            eprintln!("snapshot update: {e:#}");
        }
        tokio::time::sleep(EVERY).await;
    }
}

/// `failed` is the last dump that downloaded but would not open: it is not
/// pulled again, only a newer one.
async fn update(
    source: &Source,
    data: &Path,
    live: &Live,
    failed: &mut Option<String>,
) -> Result<()> {
    let Some(id) = source.newest().await? else {
        return Ok(());
    };
    if id <= live.get().dump || failed.as_ref() == Some(&id) {
        return Ok(());
    }
    eprintln!("pulling dump {id}");
    let dir = source.fetch(&id, data).await?;
    let open = dir.clone();
    let snapshot = match tokio::task::spawn_blocking(move || Snapshot::open(&open)).await? {
        Ok(snapshot) => snapshot,
        Err(e) => {
            // Left on disk, it would be the one served after a restart.
            std::fs::remove_dir_all(&dir)?;
            *failed = Some(id);
            return Err(e.context("the new snapshot does not open"));
        }
    };
    let old = live.set(Arc::new(snapshot));
    eprintln!("serving dump {id}, was {}", old.dump);
    // Requests still on the old snapshot keep reading it: on Unix a deleted
    // file stays readable while it is mapped.
    for entry in std::fs::read_dir(data)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let stem = name.strip_suffix(".partial").unwrap_or(&name);
        if is_dump_id(stem) && entry.path() != dir {
            std::fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn tempdir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("reprise-pull-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A published snapshot of two files under `dest/<id>/`.
    fn publish(dest: &Path, id: &str) {
        let dir = dest.join(id);
        std::fs::create_dir_all(dir.join("search/release")).unwrap();
        std::fs::write(dir.join("release.docs"), vec![7u8; 200_000]).unwrap();
        std::fs::write(dir.join("search/release/meta.json"), b"{}").unwrap();
        Manifest::write(&dir, id, BTreeMap::new()).unwrap();
    }

    #[tokio::test]
    async fn pulls_the_newest_complete_snapshot() {
        let (dest, data) = (tempdir("dest"), tempdir("data"));
        publish(&dest, "20261205-002220");
        publish(&dest, "20261209-001500");
        // Newer, but its manifest is not there yet: still uploading.
        std::fs::create_dir_all(dest.join("20261212-001500")).unwrap();
        std::fs::create_dir_all(dest.join("not-a-dump")).unwrap();
        let source = Source::new(&format!("file://{}", dest.display())).unwrap();

        let id = source.newest().await.unwrap().unwrap();
        assert_eq!(id, "20261209-001500");
        let dir = source.fetch(&id, &data).await.unwrap();
        assert_eq!(
            std::fs::read(dir.join("release.docs")).unwrap(),
            vec![7u8; 200_000]
        );
        assert_eq!(local(&data).unwrap(), Some(dir));
    }

    #[tokio::test]
    async fn swaps_then_skips_a_snapshot_that_does_not_open() {
        let (dest, data) = (tempdir("swap-dest"), tempdir("swap-data"));
        let (old, new) = ("20261205-002220", "20261209-001500");
        crate::api::tests::fixture(&data.join(old), old);
        crate::api::tests::fixture(&dest.join(new), new);
        std::fs::create_dir_all(data.join("20261201-000000.partial")).unwrap();
        std::fs::create_dir_all(data.join("notes")).unwrap();
        let live = Live::new(Arc::new(Snapshot::open(&data.join(old)).unwrap()));
        let source = Source::new(&format!("file://{}", dest.display())).unwrap();
        let mut failed = None;

        update(&source, &data, &live, &mut failed).await.unwrap();
        assert_eq!(live.get().dump, new);
        let mut left: Vec<_> = std::fs::read_dir(&data)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(left, ["20261209-001500", "notes"]);

        // Complete and checked, but not a snapshot the server can open.
        let broken = "20261212-001500";
        publish(&dest, broken);
        assert!(update(&source, &data, &live, &mut failed).await.is_err());
        assert_eq!(failed.as_deref(), Some(broken));
        assert_eq!(live.get().dump, new);
        assert_eq!(local(&data).unwrap(), Some(data.join(new)));
        // Not downloaded again.
        update(&source, &data, &live, &mut failed).await.unwrap();
        assert!(!data.join(format!("{broken}.partial")).exists());
    }

    #[tokio::test]
    async fn refuses_a_corrupt_download() {
        let (dest, data) = (tempdir("bad-dest"), tempdir("bad-data"));
        publish(&dest, "20261209-001500");
        std::fs::write(
            dest.join("20261209-001500/release.docs"),
            vec![8u8; 200_000],
        )
        .unwrap();
        let source = Source::new(&format!("file://{}", dest.display())).unwrap();

        assert!(source.fetch("20261209-001500", &data).await.is_err());
        assert_eq!(local(&data).unwrap(), None);
        assert!(source.fetch("../etc", &data).await.is_err());
    }
}
