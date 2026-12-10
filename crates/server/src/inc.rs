// SPDX-License-Identifier: AGPL-3.0-or-later

//! `inc=`: which values each lookup allows, and how a stored document is cut
//! down to the ones a request asked for.

use std::collections::{BTreeSet, HashMap};

use axum::http::StatusCode;
use reprise_snapshot::format_mbid;
use serde_json::{Map, Value, json};

use crate::linked::{self, Filter};
use crate::snapshot::Found;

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

/// Every entity type, with the `inc=` values its lookup accepts (`rels`
/// stands for the 13 `<entity>-rels`), as musicbrainz.org answered on
/// 2026-12-10. A genre lookup ignores `inc=`.
pub const ENTITIES: [(&str, &str); 13] = [
    (
        "area",
        "rels aliases annotation artist-credits discids genres isrcs media ratings tags user-genres user-ratings user-tags",
    ),
    (
        "artist",
        "rels aliases annotation artist-credits discids genres isrcs media ratings recordings release-groups releases tags user-genres user-ratings user-tags various-artists works",
    ),
    (
        "event",
        "rels aliases annotation artist-credits discids genres isrcs media ratings tags user-genres user-ratings user-tags",
    ),
    ("genre", ""),
    (
        "instrument",
        "rels aliases annotation artist-credits discids genres isrcs media tags user-genres user-tags",
    ),
    (
        "label",
        "rels aliases annotation artist-credits discids genres isrcs media ratings releases tags user-genres user-ratings user-tags",
    ),
    (
        "place",
        "rels aliases annotation artist-credits discids genres isrcs media ratings tags user-genres user-ratings user-tags",
    ),
    (
        "recording",
        "rels aliases annotation artist-credits discids genres isrcs media ratings release-groups releases tags user-genres user-ratings user-tags work-level-rels",
    ),
    (
        "release",
        "rels aliases annotation artist-credits collections discids genres isrcs labels media ratings recording-level-rels recordings release-group-level-rels release-groups tags user-collections user-genres user-ratings user-tags work-level-rels",
    ),
    (
        "release-group",
        "rels aliases annotation artist-credits discids genres isrcs media ratings releases tags user-genres user-ratings user-tags",
    ),
    (
        "series",
        "rels aliases annotation artist-credits discids genres isrcs media tags user-genres user-tags",
    ),
    ("url", "rels artist-credits discids isrcs media"),
    (
        "work",
        "rels aliases annotation artist-credits discids genres isrcs media ratings tags user-genres user-ratings user-tags",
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

/// `inc=` values read from an entity's misc store, with their key.
const MISC: [(&str, &str); 5] = [
    ("aliases", "aliases"),
    ("annotation", "annotation"),
    ("genres", "genres"),
    ("ratings", "rating"),
    ("tags", "tags"),
];

/// Entity types that can be rated: `inc=ratings` adds `rating` to them only.
const RATED: [&str; 7] = [
    "artist",
    "event",
    "label",
    "place",
    "recording",
    "release-group",
    "work",
];

/// The `inc=` values whose data the snapshot holds today, besides `MISC`,
/// the 13 `-rels`, the 3 `-level-rels` and `artist-credits` (whose data
/// comes with what it applies to). The others are valid but answer 501 until the builder makes
/// their data.
const SUPPORTED: [(&str, &str); 5] = [
    (
        "artist",
        "recordings releases release-groups works various-artists media",
    ),
    ("label", "releases media"),
    ("recording", "releases release-groups media"),
    ("release", "labels media recordings release-groups"),
    ("release-group", "releases media"),
];

fn listed(table: &[(&str, &str)], entity: &str, inc: &str) -> bool {
    table.iter().any(|(e, list)| {
        *e == entity
            && list
                .split(' ')
                .any(|i| i == inc || (i == "rels" && RELS.contains(&inc)))
    })
}

pub fn is_entity(entity: &str) -> bool {
    ENTITIES.iter().any(|(e, _)| *e == entity)
}

type Refusal = (StatusCode, String);

fn bad(message: String) -> Refusal {
    (StatusCode::BAD_REQUEST, message)
}

/// The `inc=` values of a request, checked in MusicBrainz's order: each
/// value, then the switches' needs, credentials, then `type=` and `status=`.
pub fn parse(entity: &str, params: &[(String, String)]) -> Result<BTreeSet<String>, Refusal> {
    if entity == "genre" {
        return Ok(BTreeSet::new());
    }
    let mut incs = Vec::new();
    for (_, value) in params.iter().filter(|(k, _)| k == "inc") {
        // `+` separates values; the query decoder has already turned it into a space.
        for inc in value.split([' ', '+']).filter(|i| !i.is_empty()) {
            if !listed(&ENTITIES, entity, inc) {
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
    if let Some(inc) = incs.iter().find(|i| {
        !MISC.iter().any(|(m, _)| m == *i)
            && !RELS.contains(i)
            && **i != "artist-credits"
            && !i.ends_with("-level-rels")
            && !listed(&SUPPORTED, entity, i)
    }) {
        return Err((
            StatusCode::NOT_IMPLEMENTED,
            format!("inc={inc} is not available on Reprise yet."),
        ));
    }
    Ok(incs.into_iter().map(str::to_owned).collect())
}

/// Whether the request asks for data in the entity's misc store.
pub fn wants_misc(incs: &BTreeSet<String>) -> bool {
    MISC.iter().any(|(inc, _)| incs.contains(*inc))
}

/// Whether the request asks for relationships.
pub fn wants_rels(incs: &BTreeSet<String>) -> bool {
    incs.iter().any(|i| RELS.contains(&i.as_str()))
}

/// What an answer reads beyond the lookup's own documents: relationship
/// levels and linked lists.
pub trait Fetch {
    /// The document of `id` (an MBID as text) in `store` (`release`,
    /// `work.rels`, `artist.releases`…): none if it has none.
    fn get(&mut self, store: &str, id: &str) -> anyhow::Result<Option<Vec<u8>>>;
    /// Whether end `end` (0 or 1) of relationship type `type_id` has few
    /// of them (cardinality 0).
    fn few(&self, type_id: &str, end: usize) -> bool;
}

/// The response body: the stored document with its `id`, without the keys of
/// the `inc=` values the request did not ask for, and with those of the misc
/// document and the relationships it asked for, at every level asked for.
pub fn render(
    entity: &str,
    found: &Found,
    incs: &BTreeSet<String>,
    filter: &Filter,
    fetch: &mut dyn Fetch,
) -> anyhow::Result<Vec<u8>> {
    let id = format_mbid(&found.id);
    let doc = &found.doc[..];
    let trimmed = matches!(entity, "recording" | "release" | "release-group");
    if !trimmed && !wants_misc(incs) && !wants_rels(incs) && !linked::wanted(entity, incs) {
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
    trim(entity, &mut doc, incs);
    let mut misc = match found.misc.as_deref().map(serde_json::from_slice::<Value>) {
        Some(Ok(Value::Object(misc))) => misc,
        _ => Map::new(),
    };
    for (inc, key) in MISC {
        if !incs.contains(inc) || (key == "rating" && !RATED.contains(&entity)) {
            continue;
        }
        // An entity without any misc data has no misc document.
        let empty = match key {
            "annotation" => Value::Null,
            "rating" => json!({"votes-count": 0, "value": null}),
            _ => json!([]),
        };
        doc.insert(key.to_owned(), misc.remove(key).unwrap_or(empty));
    }
    if wants_rels(incs) {
        let rels = match found.rels.as_deref().map(serde_json::from_slice::<Value>) {
            Some(Ok(Value::Array(rels))) => rels,
            // An entity without relationships has no document.
            _ => Vec::new(),
        };
        doc.insert("relations".to_owned(), Value::Array(relations(rels, incs)));
        add_levels(entity, &mut doc, incs, fetch)?;
    }
    linked::add(entity, &id, &mut doc, incs, filter, fetch)?;
    doc.insert("id".to_owned(), Value::String(id));
    Ok(serde_json::to_vec(&doc)?)
}

/// Adds to a nested entity the `aliases`, `tags` and `genres` asked for, from
/// its misc document: MusicBrainz shows them at every level, but `rating` and
/// `annotation` only on the entity looked up.
pub fn nested_misc(doc: &mut Map<String, Value>, misc: Option<Value>, incs: &BTreeSet<String>) {
    let mut misc = match misc {
        Some(Value::Object(misc)) => misc,
        _ => Map::new(),
    };
    for key in ["aliases", "tags", "genres"] {
        if incs.contains(key) {
            doc.insert(
                key.to_owned(),
                misc.remove(key).unwrap_or_else(|| json!([])),
            );
        }
    }
}

/// Adds the `-level-rels` asked for, as MusicBrainz loads them: the
/// relationships of a release's release group and of its recordings, then
/// those of the works that these and the entity's own relationships point to.
fn add_levels(
    entity: &str,
    doc: &mut Map<String, Value>,
    incs: &BTreeSet<String>,
    fetch: &mut dyn Fetch,
) -> anyhow::Result<()> {
    let has = |i: &str| incs.contains(i);
    if entity == "release"
        && has("release-groups")
        && has("release-group-level-rels")
        && let Some(Value::Object(group)) = doc.get_mut("release-group")
    {
        let rels = rels_of(fetch, "release-group", group, incs)?;
        group.insert("relations".to_owned(), Value::Array(rels));
    }
    if entity == "release" && has("recordings") && has("recording-level-rels") {
        let recordings: Vec<&mut Map<String, Value>> = doc
            .get_mut("media")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
            .filter_map(|m| m.get_mut("tracks")?.as_array_mut())
            .flatten()
            .filter_map(|t| t.get_mut("recording")?.as_object_mut())
            .collect();
        let distinct = recordings
            .iter()
            .filter_map(|r| r.get("id")?.as_str())
            .collect::<BTreeSet<_>>()
            .len();
        // MusicBrainz loads them for releases of at most 500 recordings.
        if distinct <= 500 {
            let mut seen: HashMap<String, Vec<Value>> = HashMap::new();
            for recording in recordings {
                let id = recording
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                if !seen.contains_key(&id) {
                    let rels = rels_of(fetch, "recording", recording, incs)?;
                    seen.insert(id.clone(), rels);
                }
                recording.insert("relations".to_owned(), Value::Array(seen[&id].clone()));
            }
        }
    }
    if has("work-level-rels") {
        let mut seen = HashMap::new();
        for value in doc.values_mut() {
            add_work_rels(value, incs, fetch, &mut seen)?;
        }
    }
    Ok(())
}

/// Gives every work target found in `value` its own relationships, but only
/// those its end has few of: a work does not list all its recordings.
fn add_work_rels(
    value: &mut Value,
    incs: &BTreeSet<String>,
    fetch: &mut dyn Fetch,
    seen: &mut HashMap<String, Vec<Value>>,
) -> anyhow::Result<()> {
    match value {
        Value::Array(items) => {
            for item in items {
                add_work_rels(item, incs, fetch, seen)?;
            }
        }
        Value::Object(object) if object.get("target-type") == Some(&json!("work")) => {
            // The work's own relationships are not expanded further.
            let Some(Value::Object(work)) = object.get_mut("work") else {
                return Ok(());
            };
            let id = work
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_owned();
            if !seen.contains_key(&id) {
                let rels = rels_of(fetch, "work", work, incs)?
                    .into_iter()
                    .filter(|rel| {
                        let end = usize::from(rel.get("direction") != Some(&json!("forward")));
                        let type_id = rel.get("type-id").and_then(Value::as_str).unwrap_or("");
                        fetch.few(type_id, end)
                    })
                    .collect();
                seen.insert(id.clone(), rels);
            }
            work.insert("relations".to_owned(), Value::Array(seen[&id].clone()));
        }
        Value::Object(object) => {
            for item in object.values_mut() {
                add_work_rels(item, incs, fetch, seen)?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// The relationships of the `entity` that `object` is, of the target types
/// asked for.
fn rels_of(
    fetch: &mut dyn Fetch,
    entity: &str,
    object: &Map<String, Value>,
    incs: &BTreeSet<String>,
) -> anyhow::Result<Vec<Value>> {
    let Some(id) = object.get("id").and_then(Value::as_str) else {
        return Ok(Vec::new());
    };
    match fetch.get(&format!("{entity}.rels"), id)? {
        Some(bytes) => match serde_json::from_slice(&bytes)? {
            Value::Array(rels) => Ok(relations(rels, incs)),
            _ => Ok(Vec::new()),
        },
        None => Ok(Vec::new()),
    }
}

/// The relationships whose target type the request asks for. Their
/// targets keep their `artist-credit` only if `inc=artist-credits` is asked.
fn relations(rels: Vec<Value>, incs: &BTreeSet<String>) -> Vec<Value> {
    let credits = incs.contains("artist-credits");
    rels.into_iter()
        .filter_map(|mut rel| {
            // `release_group` names its inc= value `release-group-rels`.
            let target = rel.get("target-type")?.as_str()?.to_owned();
            if !incs.contains(&format!("{}-rels", target.replace('_', "-"))) {
                return None;
            }
            if !credits && let Some(t) = rel.get_mut(&target).and_then(Value::as_object_mut) {
                t.remove("artist-credit");
            }
            Some(rel)
        })
        .collect()
}

/// Removes from a recording, release or release-group document the keys of
/// the `inc=` values the request did not ask for.
fn trim(entity: &str, doc: &mut Map<String, Value>, incs: &BTreeSet<String>) {
    let has = |i: &str| incs.contains(i);
    if !has("artist-credits") {
        doc.remove("artist-credit");
        if let Some(Value::Object(group)) = doc.get_mut("release-group") {
            group.remove("artist-credit");
        }
    }
    if entity != "release" {
        return;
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
            } else if !has("artist-credits") {
                for track in medium["tracks"].as_array_mut().into_iter().flatten() {
                    track.as_object_mut().map(|t| t.remove("artist-credit"));
                    track["recording"]
                        .as_object_mut()
                        .map(|r| r.remove("artist-credit"));
                }
            }
        }
    }
}
