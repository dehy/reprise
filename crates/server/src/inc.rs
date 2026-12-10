// SPDX-License-Identifier: AGPL-3.0-or-later

//! `inc=`: which values each lookup allows, which Reprise serves, and how a
//! stored document is cut down to the ones a request asked for.

use std::collections::{BTreeSet, HashMap};

use anyhow::Result;
use axum::http::StatusCode;
use reprise_snapshot::{format_mbid, parse_mbid};
use serde_json::{Map, Value, json};

use crate::snapshot::{Found, Snapshot};

const RELS: [&str; 13] = [
    "area-rels",
    "artist-rels",
    "event-rels",
    "genre-rels",
    "instrument-rels",
    "label-rels",
    "place-rels",
    "recording-rels",
    "release-rels",
    "release-group-rels",
    "series-rels",
    "url-rels",
    "work-rels",
];

/// Every entity type MusicBrainz looks up: only artists and releases are
/// served, the others answer 501.
const ENTITIES: [&str; 13] = [
    "area",
    "artist",
    "event",
    "genre",
    "instrument",
    "label",
    "place",
    "recording",
    "release",
    "release-group",
    "series",
    "url",
    "work",
];

/// The `inc=` values each served lookup accepts (`rels` stands for the 13
/// `<entity>-rels`), as musicbrainz.org answered on 2026-12-10, and those
/// Reprise serves: the ones Heron Broadcaster asks for. The others answer 501.
const INCS: [(&str, &str, &str); 2] = [
    (
        "artist",
        "rels aliases annotation artist-credits discids genres isrcs media ratings recordings release-groups releases tags user-genres user-ratings user-tags various-artists works",
        "artist-rels url-rels",
    ),
    (
        "release",
        "rels aliases annotation artist-credits collections discids genres isrcs labels media ratings recording-level-rels recordings release-group-level-rels release-groups tags user-collections user-genres user-ratings user-tags work-level-rels",
        "artist-credits genres isrcs labels media recordings release-groups",
    ),
];

/// Switches that need one of a list of other values, except on the
/// entities that hold the data themselves: (switch, those entities, list).
const NEEDS: [(&str, &str, &str); 5] = [
    ("discids", "release", "releases"),
    ("media", "release", "releases"),
    ("isrcs", "recording", "recordings"),
    ("various-artists", "", "releases"),
    (
        "artist-credits",
        "recording release release-group",
        "release-groups, releases, release-group-rels, release-rels, recordings, works, recording-rels",
    ),
];

/// Values of `type=` and `status=`, from the API documentation.
const TYPES: [&str; 17] = [
    "album",
    "single",
    "ep",
    "broadcast",
    "other",
    "audio drama",
    "audiobook",
    "compilation",
    "demo",
    "dj-mix",
    "field recording",
    "interview",
    "live",
    "mixtape/street",
    "remix",
    "soundtrack",
    "spokenword",
];
const STATUSES: [&str; 6] = [
    "official",
    "promotion",
    "bootleg",
    "pseudo-release",
    "withdrawn",
    "cancelled",
];

pub fn is_entity(entity: &str) -> bool {
    ENTITIES.contains(&entity)
}

type Refusal = (StatusCode, String);

fn bad(message: String) -> Refusal {
    (StatusCode::BAD_REQUEST, message)
}

/// The `inc=` values of a request, checked in MusicBrainz's order: each
/// value, then the switches' needs, credentials, then `type=` and `status=`;
/// then whether Reprise serves them. `entity` is an artist or a release.
pub fn parse(entity: &str, params: &[(String, String)]) -> Result<BTreeSet<String>, Refusal> {
    let (accepted, served) = INCS
        .iter()
        .find(|(e, _, _)| *e == entity)
        .map(|(_, a, s)| (*a, *s))
        .unwrap_or_default();
    let mut incs = Vec::new();
    for (_, value) in params.iter().filter(|(k, _)| k == "inc") {
        // `+` separates values; the query decoder has already turned it into a space.
        for inc in value.split([' ', '+']).filter(|i| !i.is_empty()) {
            if !accepted
                .split(' ')
                .any(|i| i == inc || (i == "rels" && RELS.contains(&inc)))
            {
                return Err(bad(format!(
                    "{inc} is not a valid inc parameter for the {entity} resource."
                )));
            }
            incs.push(inc);
        }
    }
    let has = |i: &str| incs.contains(&i);
    for inc in &incs {
        if let Some((_, _, list)) = NEEDS
            .iter()
            .find(|(s, alone, _)| s == inc && !alone.split(' ').any(|e| e == entity))
            && !list.split(", ").any(has)
        {
            return Err(bad(format!(
                "{inc} is not a valid option for the inc parameter for the {entity} resource unless you specify one of the following other inc parameters: {list}"
            )));
        }
    }
    if incs.iter().any(|i| i.starts_with("user-")) {
        return Err((
            StatusCode::UNAUTHORIZED,
            "You are not authorized to access this resource.".to_owned(),
        ));
    }
    for (key, value) in params {
        let (allowed, unless, values, what) = match key.as_str() {
            "type" => (
                has("releases") || has("release-groups"),
                "releases or release-groups are",
                &TYPES[..],
                "release-group type",
            ),
            "status" => (
                has("releases"),
                "releases are",
                &STATUSES[..],
                "release status",
            ),
            _ => continue,
        };
        if !allowed {
            return Err(bad(format!(
                "{key} is not a valid parameter unless {unless} requested."
            )));
        }
        // Several values are separated by `|`.
        if let Some(v) = value.split('|').find(|v| !values.contains(v)) {
            return Err(bad(format!("{v} is not a recognized {what}.")));
        }
    }
    if let Some(inc) = incs.iter().find(|i| !served.split(' ').any(|s| s == **i)) {
        return Err((
            StatusCode::NOT_IMPLEMENTED,
            format!("inc={inc} is not available on Reprise."),
        ));
    }
    Ok(incs.into_iter().map(str::to_owned).collect())
}

/// Whether the request asks for an artist's relationships.
pub fn wants_rels(incs: &BTreeSet<String>) -> bool {
    incs.iter().any(|i| RELS.contains(&i.as_str()))
}

/// The response body: the stored document with its `id`, without the keys of
/// the `inc=` values the request did not ask for, and with the genres and the
/// relationships it asked for.
pub fn render(
    entity: &str,
    found: &Found,
    incs: &BTreeSet<String>,
    snapshot: &Snapshot,
) -> Result<Vec<u8>> {
    let id = format_mbid(&found.id);
    let doc = &found.doc[..];
    if entity == "artist" && !wants_rels(incs) {
        // Documents are JSON objects: put the id first without parsing them.
        let Some(rest) = doc.strip_prefix(b"{") else {
            return Ok(doc.to_vec());
        };
        let comma = if rest.starts_with(b"}") { "" } else { "," };
        let mut out = format!("{{\"id\":\"{id}\"{comma}").into_bytes();
        out.extend_from_slice(rest);
        return Ok(out);
    }
    let Ok(Value::Object(mut doc)) = serde_json::from_slice::<Value>(doc) else {
        return Ok(doc.to_vec());
    };
    if entity == "release" {
        trim(&mut doc, incs);
        if incs.contains("genres") {
            add_genres(&id, &mut doc, snapshot)?;
        }
    }
    if wants_rels(incs) {
        let rels = match found.rels.as_deref().map(serde_json::from_slice::<Value>) {
            Some(Ok(Value::Array(rels))) => rels,
            // An entity without relationships has no document.
            _ => Vec::new(),
        };
        doc.insert("relations".to_owned(), Value::Array(relations(rels, incs)));
    }
    doc.insert("id".to_owned(), Value::String(id));
    Ok(serde_json::to_vec(&doc)?)
}

/// The relationships whose target type the request asks for.
fn relations(rels: Vec<Value>, incs: &BTreeSet<String>) -> Vec<Value> {
    rels.into_iter()
        .filter(|rel| {
            rel.get("target-type")
                .and_then(Value::as_str)
                .is_some_and(|t| incs.contains(&format!("{t}-rels")))
        })
        .collect()
}

/// The MBIDs of the artists a credit names.
fn credited(credit: Option<&Value>) -> Vec<String> {
    credit
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|c| c.pointer("/artist/id")?.as_str().map(str::to_owned))
        .collect()
}

/// Adds `genres` to release `id` and to the entities its document shows, as
/// MusicBrainz does: its artist credit's artists, release group, labels,
/// tracks' and recordings' credits and recordings. An artist of a nested
/// credit gets none when the release's credit (or, for a recording, its
/// track's) already names it.
fn add_genres(id: &str, doc: &mut Map<String, Value>, snapshot: &Snapshot) -> Result<()> {
    let mut genres = Genres {
        snapshot,
        cache: HashMap::new(),
    };
    doc.insert("genres".to_owned(), genres.of("release", id)?);
    let release = credited(doc.get("artist-credit"));
    genres.add_to_credit(doc.get_mut("artist-credit"), &[])?;
    if let Some(Value::Object(group)) = doc.get_mut("release-group") {
        genres.add("release-group", group)?;
        genres.add_to_credit(group.get_mut("artist-credit"), &release)?;
    }
    for info in doc
        .get_mut("label-info")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        if let Some(Value::Object(label)) = info.get_mut("label") {
            genres.add("label", label)?;
        }
    }
    let media = doc.get_mut("media").and_then(Value::as_array_mut);
    for medium in media.into_iter().flatten() {
        let tracks = medium.get_mut("tracks").and_then(Value::as_array_mut);
        for track in tracks.into_iter().flatten() {
            let mut hidden = release.clone();
            hidden.extend(credited(track.get("artist-credit")));
            genres.add_to_credit(track.get_mut("artist-credit"), &release)?;
            if let Some(Value::Object(recording)) = track.get_mut("recording") {
                genres.add("recording", recording)?;
                genres.add_to_credit(recording.get_mut("artist-credit"), &hidden)?;
            }
        }
    }
    Ok(())
}

/// Genres read from the snapshot, each entity once.
struct Genres<'a> {
    snapshot: &'a Snapshot,
    cache: HashMap<(&'static str, String), Value>,
}

impl Genres<'_> {
    fn of(&mut self, entity: &'static str, id: &str) -> Result<Value> {
        let key = (entity, id.to_owned());
        if let Some(genres) = self.cache.get(&key) {
            return Ok(genres.clone());
        }
        let genres = match self.snapshot.genres(entity, &parse_mbid(id)?)? {
            Some(bytes) => serde_json::from_slice::<Value>(&bytes)?["genres"].take(),
            // An entity without genres has no document.
            None => json!([]),
        };
        self.cache.insert(key, genres.clone());
        Ok(genres)
    }

    fn add(&mut self, entity: &'static str, object: &mut Map<String, Value>) -> Result<()> {
        if let Some(id) = object.get("id").and_then(Value::as_str) {
            let genres = self.of(entity, id)?;
            object.insert("genres".to_owned(), genres);
        }
        Ok(())
    }

    /// Adds genres to the artists of `credit`, except those in `hidden`.
    fn add_to_credit(&mut self, credit: Option<&mut Value>, hidden: &[String]) -> Result<()> {
        for name in credit.and_then(Value::as_array_mut).into_iter().flatten() {
            if let Some(Value::Object(artist)) = name.get_mut("artist")
                && artist
                    .get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| !hidden.iter().any(|h| h == id))
            {
                self.add("artist", artist)?;
            }
        }
        Ok(())
    }
}

/// Removes from a release document the keys of the `inc=` values the
/// request did not ask for.
fn trim(doc: &mut Map<String, Value>, incs: &BTreeSet<String>) {
    let has = |i: &str| incs.contains(i);
    if !has("artist-credits") {
        doc.remove("artist-credit");
        if let Some(Value::Object(group)) = doc.get_mut("release-group") {
            group.remove("artist-credit");
        }
    }
    if !has("labels") {
        doc.remove("label-info");
    }
    if !has("release-groups") {
        doc.remove("release-group");
    }
    if !has("recordings") && !has("media") {
        doc.remove("media");
    }
    if let Some(Value::Array(media)) = doc.get_mut("media") {
        for medium in media {
            let Some(medium) = medium.as_object_mut() else {
                continue;
            };
            if !has("recordings") {
                medium.remove("tracks");
                medium.remove("track-offset");
                continue;
            }
            for track in medium["tracks"].as_array_mut().into_iter().flatten() {
                if !has("artist-credits") {
                    track.as_object_mut().map(|t| t.remove("artist-credit"));
                }
                if let Some(recording) = track["recording"].as_object_mut() {
                    if !has("artist-credits") {
                        recording.remove("artist-credit");
                    }
                    if !has("isrcs") {
                        recording.remove("isrcs");
                    }
                }
            }
        }
    }
}
