// SPDX-License-Identifier: AGPL-3.0-or-later

//! The open snapshot: one store and one redirect table per entity type.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context, Result};
use reprise_snapshot::manifest::Manifest;
use reprise_snapshot::redirects::Redirects;
use reprise_snapshot::store::Store;
use reprise_snapshot::{Mbid, format_mbid};

use crate::inc::ENTITIES;

struct Entity {
    store: Store,
    redirects: Redirects,
}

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
        let mut entities = BTreeMap::new();
        for (name, _) in ENTITIES {
            let entity = Entity {
                store: Store::open(dir, name)?,
                redirects: Redirects::open(dir, name)?,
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
    /// with the MBID it is stored under.
    pub fn lookup(&self, entity: &str, id: &Mbid) -> Result<Option<(Mbid, Vec<u8>)>> {
        let e = &self.entities[entity];
        let mut reader = e.store.reader()?;
        let id = e.redirects.get(id).unwrap_or(*id);
        Ok(reader.get(&id)?.map(|doc| (id, doc)))
    }
}

/// Every genre, sorted by name.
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
    // shortcut: byte order of the names; MusicBrainz's collation is checked against the oracle in M2.
    genres.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(genres)
}
