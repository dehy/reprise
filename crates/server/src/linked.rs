// SPDX-License-Identifier: AGPL-3.0-or-later

//! The linked lists of `inc=` (an artist's `releases`, a label's
//! `releases`…): each entity's whole list is stored in MusicBrainz's order
//! with what `type=` and `status=` filter on; the first 25 kept are read from
//! their own documents and given the shape MusicBrainz nests them in.

use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

use crate::inc::{self, Fetch};

/// At most this many linked entities, as MusicBrainz answers.
const MAX_ITEMS: usize = 25;

/// The lists: entity type, `inc=` value (also the answer's key), store, and
/// the entity type of its items.
const LISTS: [(&str, &str, &str, &str); 7] = [
    ("artist", "recordings", "artist.recordings", "recording"),
    ("artist", "releases", "artist.releases", "release"),
    (
        "artist",
        "release-groups",
        "artist.release-groups",
        "release-group",
    ),
    ("artist", "works", "artist.works", "work"),
    ("label", "releases", "label.releases", "release"),
    ("recording", "releases", "recording.releases", "release"),
    (
        "release-group",
        "releases",
        "release-group.releases",
        "release",
    ),
];

/// Every list store; `artist.va-releases` replaces `artist.releases` with
/// `inc=various-artists`.
pub const STORES: [&str; 8] = [
    "artist.recordings",
    "artist.releases",
    "artist.va-releases",
    "artist.release-groups",
    "artist.works",
    "label.releases",
    "recording.releases",
    "release-group.releases",
];

/// Primary release-group types; the other `type=` values are secondary.
const PRIMARY: [&str; 5] = ["album", "single", "ep", "broadcast", "other"];

/// What `type=` and `status=` ask for, already checked by `inc::parse`.
#[derive(Default)]
pub struct Filter {
    primary: Vec<String>,
    secondary: Vec<String>,
    status: Vec<String>,
}

impl Filter {
    pub fn new(params: &[(String, String)]) -> Self {
        let mut filter = Self::default();
        for (key, value) in params {
            for v in value.split('|').filter(|v| !v.is_empty()) {
                match key.as_str() {
                    "type" if PRIMARY.contains(&v) => filter.primary.push(v.to_owned()),
                    "type" => filter.secondary.push(v.to_owned()),
                    "status" => filter.status.push(v.to_owned()),
                    _ => {}
                }
            }
        }
        filter
    }

    /// Whether a list item is kept. A release (`[id, status, primary type,
    /// [secondary types]]`) needs one of the statuses and one of each kind of
    /// type asked for; a release group (`[id, primary type, [secondary
    /// types]]`) one of the primary types and every secondary type asked for.
    /// A release group's releases are filtered by status only.
    fn keeps(&self, list: &str, item: &Value) -> bool {
        let text = |i: usize| item.get(i).and_then(Value::as_str);
        let has = |asked: &[String], v: Option<&str>| {
            asked.is_empty() || v.is_some_and(|v| asked.iter().any(|a| a == v))
        };
        let secondary = |i: usize| -> Vec<&str> {
            item.get(i)
                .and_then(Value::as_array)
                .map(|s| s.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default()
        };
        match list {
            "artist.recordings" | "artist.works" => true,
            "artist.release-groups" => {
                let types = secondary(2);
                has(&self.primary, text(1))
                    && self.secondary.iter().all(|s| types.contains(&s.as_str()))
            }
            "release-group.releases" => has(&self.status, text(1)),
            _ => {
                let types = secondary(3);
                has(&self.status, text(1))
                    && has(&self.primary, text(2))
                    && (self.secondary.is_empty()
                        || types.iter().any(|t| self.secondary.iter().any(|s| s == t)))
            }
        }
    }
}

/// Whether the request asks for a linked list of `entity`.
pub fn wanted(entity: &str, incs: &BTreeSet<String>) -> bool {
    LISTS
        .iter()
        .any(|(e, inc, _, _)| *e == entity && incs.contains(*inc))
}

/// Adds the linked lists asked for to `doc`, the document of `entity` `id`.
pub fn add(
    entity: &str,
    id: &str,
    doc: &mut Map<String, Value>,
    incs: &BTreeSet<String>,
    filter: &Filter,
    fetch: &mut dyn Fetch,
) -> anyhow::Result<()> {
    for (_, inc, store, item_type) in LISTS
        .iter()
        .filter(|(e, inc, _, _)| *e == entity && incs.contains(*inc))
    {
        let store = match *store {
            "artist.releases" if incs.contains("various-artists") => "artist.va-releases",
            s => s,
        };
        let list = match fetch.get(store, id)? {
            Some(bytes) => serde_json::from_slice::<Vec<Value>>(&bytes)?,
            // An entity with an empty list has no document.
            None => Vec::new(),
        };
        let mut items = Vec::new();
        for item in list
            .iter()
            .filter(|i| filter.keeps(store, i))
            .take(MAX_ITEMS)
        {
            let Some(item_id) = item
                .as_str()
                .or_else(|| item.get(0).and_then(Value::as_str))
            else {
                continue;
            };
            let Some(bytes) = fetch.get(item_type, item_id)? else {
                continue;
            };
            let Value::Object(mut linked) = serde_json::from_slice(&bytes)? else {
                continue;
            };
            let recording = (entity == "recording").then_some(id);
            shape(item_type, &mut linked, incs, recording);
            let misc = match fetch.get(&format!("{item_type}.misc"), item_id)? {
                Some(bytes) => Some(serde_json::from_slice(&bytes)?),
                None => None,
            };
            inc::nested_misc(&mut linked, misc, incs);
            linked.insert("id".to_owned(), Value::String(item_id.to_owned()));
            items.push(Value::Object(linked));
        }
        doc.insert((*inc).to_owned(), Value::Array(items));
    }
    Ok(())
}

/// Gives a linked entity's lookup document the shape MusicBrainz nests it in
/// ([compatibility](docs/compatibility.md#lookups)). `recording` is the
/// recording looked up, whose releases show only its medium and track.
fn shape(
    item_type: &str,
    doc: &mut Map<String, Value>,
    incs: &BTreeSet<String>,
    recording: Option<&str>,
) {
    let has = |i: &str| incs.contains(i);
    if !has("artist-credits") {
        doc.remove("artist-credit");
    }
    match item_type {
        "recording" => {
            doc.remove("first-release-date");
        }
        "release-group" => {
            if has("releases") {
                doc.insert("releases".to_owned(), json!([]));
            }
        }
        "release" => {
            for key in ["asin", "cover-art-archive", "label-info"] {
                doc.remove(key);
            }
            match doc.get_mut("release-group") {
                Some(Value::Object(group)) if has("release-groups") => {
                    shape("release-group", group, incs, None)
                }
                _ => {
                    doc.remove("release-group");
                }
            }
            if has("media") || has("discids") || has("recordings") {
                if let Some(Value::Array(media)) = doc.get_mut("media") {
                    linked_media(media, incs, recording);
                }
            } else {
                doc.remove("media");
            }
        }
        _ => {}
    }
}

/// A linked release's media: without tracks, or for a recording's releases,
/// only the first medium holding the recording, with its track.
fn linked_media(media: &mut Vec<Value>, incs: &BTreeSet<String>, recording: Option<&str>) {
    let Some(recording) = recording else {
        for medium in media.iter_mut().filter_map(Value::as_object_mut) {
            medium.remove("tracks");
            medium.remove("track-offset");
        }
        return;
    };
    let holds =
        |track: &Value| track.pointer("/recording/id").and_then(Value::as_str) == Some(recording);
    media.retain(|m| {
        m.get("tracks")
            .and_then(Value::as_array)
            .is_some_and(|t| t.iter().any(holds))
    });
    media.truncate(1);
    if let Some(Value::Object(medium)) = media.first_mut() {
        let mut track = medium
            .get("tracks")
            .and_then(Value::as_array)
            .and_then(|t| t.iter().find(|t| holds(t)))
            .cloned()
            .unwrap_or_default();
        if let Value::Object(t) = &mut track {
            t.remove("recording");
            if !incs.contains("artist-credits") {
                t.remove("artist-credit");
            }
        }
        let position = track.get("position").and_then(Value::as_i64).unwrap_or(1);
        medium.insert("track-offset".to_owned(), json!(position - 1));
        medium.insert("tracks".to_owned(), json!([track]));
    }
}
