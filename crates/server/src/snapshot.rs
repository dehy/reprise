// SPDX-License-Identifier: AGPL-3.0-or-later

//! The open snapshot: artists and releases, each with a store of documents
//! and a redirect table; the genres of a release and of what it shows; and
//! the artists' relationships.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, PoisonError, RwLock};

use anyhow::Result;
use reprise_snapshot::Mbid;
use reprise_snapshot::manifest::Manifest;
use reprise_snapshot::redirects::Redirects;
use reprise_snapshot::search::SEARCHED;
use reprise_snapshot::store::Store;

use crate::search::Searcher;

/// The entity types looked up.
pub const LOOKED_UP: [&str; 2] = ["artist", "release"];

/// The entity types with genres: a release and what it shows.
const GENRED: [&str; 5] = ["artist", "label", "recording", "release", "release-group"];

/// The snapshot being served. A newer one replaces it whole; requests already
/// running keep the one they started with.
pub struct Live(RwLock<Arc<Snapshot>>);

impl Live {
    pub fn new(snapshot: Arc<Snapshot>) -> Self {
        Self(RwLock::new(snapshot))
    }

    pub fn get(&self) -> Arc<Snapshot> {
        Arc::clone(&self.0.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// Serves `snapshot` from now on; returns the one it replaces.
    pub fn set(&self, snapshot: Arc<Snapshot>) -> Arc<Snapshot> {
        std::mem::replace(
            &mut self.0.write().unwrap_or_else(PoisonError::into_inner),
            snapshot,
        )
    }
}

pub struct Found {
    pub id: Mbid,
    pub doc: Vec<u8>,
    pub rels: Option<Vec<u8>>,
}

pub struct Snapshot {
    pub dump: String,
    entities: BTreeMap<&'static str, (Store, Redirects)>,
    genres: BTreeMap<&'static str, Store>,
    rels: Store,
    /// The search indexes, for snapshots that have them.
    pub search: BTreeMap<&'static str, Searcher>,
}

impl Snapshot {
    /// Opens a snapshot after checking its manifest (format and file sizes,
    /// not checksums: those are checked once, when the snapshot is fetched).
    pub fn open(dir: &Path) -> Result<Self> {
        let manifest = Manifest::open(dir)?;
        let mut entities = BTreeMap::new();
        for name in LOOKED_UP {
            entities.insert(name, (Store::open(dir, name)?, Redirects::open(dir, name)?));
        }
        let mut genres = BTreeMap::new();
        for name in GENRED {
            genres.insert(name, Store::open(dir, &format!("{name}.misc"))?);
        }
        let mut search = BTreeMap::new();
        for name in SEARCHED {
            if dir.join("search").join(name).exists() {
                search.insert(name, Searcher::open(dir, name)?);
            }
        }
        Ok(Self {
            dump: manifest.dump,
            search,
            entities,
            genres,
            rels: Store::open(dir, "artist.rels")?,
        })
    }

    /// The document of `id`, an artist or a release, following a redirect if
    /// it was merged, with the MBID it is stored under and, if `rels`, an
    /// artist's relationships (none when it has none).
    pub fn lookup(&self, entity: &str, id: &Mbid, rels: bool) -> Result<Option<Found>> {
        let (store, redirects) = &self.entities[entity];
        let id = redirects.get(id).unwrap_or(*id);
        let Some(doc) = store.reader()?.get(&id)? else {
            return Ok(None);
        };
        let rels = match rels && entity == "artist" {
            true => self.rels.reader()?.get(&id)?,
            false => None,
        };
        Ok(Some(Found { id, doc, rels }))
    }

    /// The genres document of `id`, an MBID a release document names (never
    /// a merged one): none if it has no genres.
    pub fn genres(&self, entity: &str, id: &Mbid) -> Result<Option<Vec<u8>>> {
        match self.genres.get(entity) {
            Some(store) => Ok(store.reader()?.get(id)?),
            None => Ok(None),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Snapshot;

    #[test]
    fn refuses_a_snapshot_of_another_format() {
        let dir = std::env::temp_dir().join(format!("reprise-server-old-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("manifest.json"),
            r#"{"format": "1.4", "dump": "20261205-002220", "counts": {}, "files": []}"#,
        )
        .unwrap();
        let error = Snapshot::open(&dir).err().unwrap().to_string();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(error.contains("1.4"), "{error}");
    }
}
