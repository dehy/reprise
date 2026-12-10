// SPDX-License-Identifier: AGPL-3.0-or-later

//! The open snapshot: per entity type, a store of documents, a redirect
//! table and, for most types, stores of `inc=` misc data and relationships.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result, ensure};
use reprise_snapshot::collation;
use reprise_snapshot::manifest::Manifest;
use reprise_snapshot::redirects::Redirects;
use reprise_snapshot::store::Store;
use reprise_snapshot::{Mbid, format_mbid};

use crate::inc::ENTITIES;

struct Entity {
    store: Store,
    redirects: Redirects,
    /// Aliases, annotation, tags, genres and rating; none on genres and urls.
    misc: Option<Store>,
    /// Relationships; none on genres.
    rels: Option<Store>,
}

pub struct Found {
    pub id: Mbid,
    pub doc: Vec<u8>,
    pub misc: Option<Vec<u8>>,
    pub rels: Option<Vec<u8>>,
}

/// The oldest snapshot format with every store this server reads.
const MIN_FORMAT_MINOR: u32 = 2;

pub struct Genre {
    pub id: String,
    pub name: String,
    pub disambiguation: String,
}

pub struct Snapshot {
    pub dump: String,
    entities: BTreeMap<&'static str, Entity>,
    /// Every genre, by name: `/ws/2/genre/all` pages through them.
    pub genres: Vec<Genre>,
}

impl Snapshot {
    /// Opens a snapshot after checking its manifest (format and file sizes,
    /// not checksums: those are checked once, when the snapshot is fetched).
    pub fn open(dir: &Path) -> Result<Self> {
        let manifest = Manifest::open(dir)?;
        let minor = manifest
            .format
            .split('.')
            .nth(1)
            .and_then(|m| m.parse::<u32>().ok());
        ensure!(
            minor >= Some(MIN_FORMAT_MINOR),
            "snapshot format {} lacks stores this server reads: rebuild it with this version",
            manifest.format
        );
        let mut entities = BTreeMap::new();
        for (name, _) in ENTITIES {
            let misc = !matches!(name, "genre" | "url");
            let entity = Entity {
                store: Store::open(dir, name)?,
                redirects: Redirects::open(dir, name)?,
                misc: misc
                    .then(|| Store::open(dir, &format!("{name}.misc")))
                    .transpose()?,
                rels: (name != "genre")
                    .then(|| Store::open(dir, &format!("{name}.rels")))
                    .transpose()?,
            };
            entities.insert(name, entity);
        }
        let genres = genres(&entities["genre"].store)?;
        Ok(Self {
            dump: manifest.dump,
            entities,
            genres,
        })
    }

    /// The document of `id`, following a redirect if the entity was merged,
    /// with the MBID it is stored under and, if `misc`, its misc document
    /// (none when it has no aliases, annotation, tags, genres or rating),
    /// and if `rels`, its relationships (none when it has none).
    pub fn lookup(&self, entity: &str, id: &Mbid, misc: bool, rels: bool) -> Result<Option<Found>> {
        let e = &self.entities[entity];
        let id = e.redirects.get(id).unwrap_or(*id);
        let Some(doc) = e.store.reader()?.get(&id)? else {
            return Ok(None);
        };
        let read = |store: &Option<Store>, wanted: bool| match (store, wanted) {
            (Some(store), true) => Ok::<_, anyhow::Error>(store.reader()?.get(&id)?),
            _ => Ok(None),
        };
        Ok(Some(Found {
            id,
            doc,
            misc: read(&e.misc, misc)?,
            rels: read(&e.rels, rels)?,
        }))
    }
}

/// Every genre, sorted by name in MusicBrainz's collation.
fn genres(store: &Store) -> Result<Vec<Genre>> {
    let mut reader = store.reader()?;
    let mut genres = Vec::with_capacity(store.len());
    for i in 0..store.len() {
        let id = store.id_at(i);
        let doc = reader
            .get(&id)?
            .context("genre listed in the index but missing")?;
        let doc: serde_json::Value = serde_json::from_slice(&doc)?;
        let text = |key| doc[key].as_str().unwrap_or_default().to_owned();
        genres.push(Genre {
            id: format_mbid(&id),
            name: text("name"),
            disambiguation: text("disambiguation"),
        });
    }
    genres.sort_by_cached_key(|g| (collation::sort_key(&g.name), g.name.clone()));
    Ok(genres)
}

#[cfg(test)]
mod tests {
    use super::Snapshot;

    #[test]
    fn refuses_a_snapshot_older_than_its_stores() {
        let dir = std::env::temp_dir().join(format!("reprise-server-old-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("manifest.json"),
            r#"{"format": "1.1", "dump": "20261205-002220", "counts": {}, "files": []}"#,
        )
        .unwrap();
        let error = Snapshot::open(&dir).err().unwrap().to_string();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(
            error.contains("format 1.1") && error.contains("rebuild"),
            "{error}"
        );
    }
}
