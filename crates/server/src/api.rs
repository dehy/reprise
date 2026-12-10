// SPDX-License-Identifier: AGPL-3.0-or-later

//! The `/ws/2` routes: format negotiation, errors and headers.

use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use reprise_snapshot::parse_mbid;
use tokio::sync::{Semaphore, SemaphorePermit};

use crate::inc;
use crate::snapshot::Snapshot;

const HELP: &str = "For usage, please see: https://musicbrainz.org/development/mmd";
/// MusicBrainz's answer to an unknown `fmt=`, word for word.
const BAD_FORMAT: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<error><text>Invalid format. Either set an Accept header (recognized mime types are application/json and application/xml), or include a fmt= argument in the query string (valid values for fmt are json and xml).</text><text>For usage, please see: https://musicbrainz.org/development/mmd</text></error>\n";
const JSON: &str = "application/json; charset=utf-8";
const CACHE_CONTROL: &str = "public, max-age=3600";

/// Memory, in MiB, that answers being built may use together. Parsing and
/// writing a document back takes about 10 times its size (measured on a
/// 62 MB relationship document: 609 MB), and the largest is 39 MB.
const RENDER_BUDGET_MIB: u32 = 1024;
static RENDER_BUDGET: Semaphore = Semaphore::const_new(RENDER_BUDGET_MIB as usize);

/// Waits until the answer to `bytes` of stored documents fits in the budget;
/// one larger than the whole budget waits for it all.
async fn reserve(bytes: usize) -> SemaphorePermit<'static> {
    let mib = (bytes.saturating_mul(10) >> 20).clamp(1, RENDER_BUDGET_MIB as usize) as u32;
    // The semaphore is never closed.
    #[allow(clippy::expect_used)]
    RENDER_BUDGET
        .acquire_many(mib)
        .await
        .expect("open semaphore")
}

type Params = Query<Vec<(String, String)>>;

pub fn router(snapshot: Arc<Snapshot>) -> Router {
    Router::new()
        .route("/ws/2/genre/all", get(genre_all))
        .route("/ws/2/{entity}/{id}", get(lookup))
        .fallback(not_found)
        .with_state(snapshot)
}

struct Reply {
    status: StatusCode,
    content_type: &'static str,
    body: Vec<u8>,
}

impl Reply {
    fn ok(content_type: &'static str, body: Vec<u8>) -> Self {
        Self {
            status: StatusCode::OK,
            content_type,
            body,
        }
    }

    fn error(status: StatusCode, message: &str) -> Self {
        let body = serde_json::json!({ "error": message, "help": HELP });
        Self {
            status,
            content_type: JSON,
            body: body.to_string().into_bytes(),
        }
    }

    fn into_response(self, snapshot: &Snapshot) -> Response {
        let mut response = (self.status, self.body).into_response();
        let h = response.headers_mut();
        h.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static(self.content_type),
        );
        h.insert(
            header::ACCESS_CONTROL_ALLOW_ORIGIN,
            HeaderValue::from_static("*"),
        );
        if let Ok(dump) = HeaderValue::from_str(&snapshot.dump) {
            h.insert("x-reprise-dump", dump);
        }
        if self.status == StatusCode::OK {
            if let Ok(etag) = HeaderValue::from_str(&format!("\"{}\"", snapshot.dump)) {
                h.insert(header::ETAG, etag);
            }
            h.insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static(CACHE_CONTROL),
            );
        }
        response
    }
}

#[derive(PartialEq)]
enum Format {
    Json,
    Xml,
    Txt,
}

fn param<'a>(params: &'a [(String, String)], key: &str) -> Option<&'a str> {
    params
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

/// `fmt=` wins over `Accept`; XML is the default. Reprise has no XML before
/// M4, so a request that would get XML is refused.
fn format(params: &[(String, String)], headers: &HeaderMap, txt: bool) -> Result<Format, Reply> {
    let format = match param(params, "fmt") {
        Some("json") => Format::Json,
        Some("xml") => Format::Xml,
        Some("txt") if txt => Format::Txt,
        Some(_) => {
            return Err(Reply {
                status: StatusCode::NOT_ACCEPTABLE,
                content_type: "application/xml; charset=utf-8",
                body: BAD_FORMAT.into(),
            });
        }
        None => {
            let accept = headers
                .get(header::ACCEPT)
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default();
            if accept.contains("application/json") {
                Format::Json
            } else if txt && accept.contains("text/plain") {
                Format::Txt
            } else {
                Format::Xml
            }
        }
    };
    if format == Format::Xml {
        return Err(Reply {
            status: StatusCode::NOT_ACCEPTABLE,
            content_type: "text/plain; charset=utf-8",
            body: "Reprise does not serve XML yet: add fmt=json or Accept: application/json.\n"
                .into(),
        });
    }
    Ok(format)
}

async fn lookup(
    State(snapshot): State<Arc<Snapshot>>,
    Path((entity, id)): Path<(String, String)>,
    Query(params): Params,
    headers: HeaderMap,
) -> Response {
    let reply = lookup_reply(&snapshot, entity, &id, &params, &headers)
        .await
        .unwrap_or_else(|e| e);
    reply.into_response(&snapshot)
}

async fn lookup_reply(
    snapshot: &Arc<Snapshot>,
    entity: String,
    id: &str,
    params: &[(String, String)],
    headers: &HeaderMap,
) -> Result<Reply, Reply> {
    format(params, headers, false)?;
    if !inc::is_entity(&entity) {
        return Err(Reply::error(StatusCode::NOT_FOUND, "Not Found"));
    }
    let incs = inc::parse(&entity, params).map_err(|(status, msg)| Reply::error(status, &msg))?;
    // MusicBrainz refuses the nil UUID like a malformed one.
    let id = parse_mbid(id)
        .ok()
        .filter(|id| *id != [0; 16])
        .ok_or_else(|| Reply::error(StatusCode::BAD_REQUEST, "Invalid mbid."))?;
    let s = Arc::clone(snapshot);
    let e = entity.clone();
    // Reads fault pages in from disk: keep them off the async workers.
    let (misc, rels) = (inc::wants_misc(&incs), inc::wants_rels(&incs));
    let found = tokio::task::spawn_blocking(move || s.lookup(&e, &id, misc, rels)).await;
    let f = match found {
        Ok(Ok(Some(f))) => f,
        Ok(Ok(None)) => return Err(Reply::error(StatusCode::NOT_FOUND, "Not Found")),
        Ok(Err(e)) => {
            eprintln!("{entity} lookup: {e:#}");
            return Err(Reply::error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Internal Server Error",
            ));
        }
        Err(e) => {
            eprintln!("{entity} lookup: {e}");
            return Err(Reply::error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Internal Server Error",
            ));
        }
    };
    let size =
        f.doc.len() + f.misc.as_ref().map_or(0, Vec::len) + f.rels.as_ref().map_or(0, Vec::len);
    let mut reader = Reader {
        snapshot: Arc::clone(snapshot),
        runtime: tokio::runtime::Handle::current(),
        permit: Some(reserve(size).await),
        bytes: size,
    };
    // Parsing a large document takes long: off the async workers too.
    let filter = crate::linked::Filter::new(params);
    let body =
        tokio::task::spawn_blocking(move || inc::render(&entity, &f, &incs, &filter, &mut reader))
            .await
            .map_err(anyhow::Error::from)
            .and_then(|body| body);
    body.map(|body| Reply::ok(JSON, body)).map_err(|e| {
        eprintln!("render: {e:#}");
        Reply::error(StatusCode::INTERNAL_SERVER_ERROR, "Internal Server Error")
    })
}

/// Reads what relationship levels and linked lists need from the snapshot, growing the
/// answer's memory reservation by each document read.
struct Reader {
    snapshot: Arc<Snapshot>,
    runtime: tokio::runtime::Handle,
    permit: Option<SemaphorePermit<'static>>,
    bytes: usize,
}

impl inc::Fetch for Reader {
    fn get(&mut self, store: &str, id: &str) -> anyhow::Result<Option<Vec<u8>>> {
        let doc = self.snapshot.get(store, &parse_mbid(id)?)?;
        if let Some(doc) = &doc {
            self.bytes += doc.len();
            // Give the reservation back before asking for the larger one:
            // two answers growing at once must not wait on each other.
            self.permit = None;
            self.permit = Some(self.runtime.block_on(reserve(self.bytes)));
        }
        Ok(doc)
    }

    fn few(&self, type_id: &str, end: usize) -> bool {
        self.snapshot.few(type_id, end)
    }
}

async fn genre_all(
    State(snapshot): State<Arc<Snapshot>>,
    Query(params): Params,
    headers: HeaderMap,
) -> Response {
    let reply = genre_all_reply(&snapshot, &params, &headers).unwrap_or_else(|e| e);
    reply.into_response(&snapshot)
}

fn genre_all_reply(
    snapshot: &Snapshot,
    params: &[(String, String)],
    headers: &HeaderMap,
) -> Result<Reply, Reply> {
    let genres = &snapshot.genres;
    if format(params, headers, true)? == Format::Txt {
        // `limit` and `offset` do not apply to the text form.
        let names: Vec<&str> = genres.iter().map(|g| g.name.as_str()).collect();
        return Ok(Reply::ok(
            "text/plain; charset=utf-8",
            names.join("\n").into_bytes(),
        ));
    }
    let number = |key| {
        param(params, key)
            .map_or(Ok(0), str::parse::<usize>)
            .map_err(|_| {
                Reply::error(
                    StatusCode::BAD_REQUEST,
                    "The 'limit' and 'offset' parameters must be positive integers",
                )
            })
    };
    // 0 or no limit means 25; more than 100 means 100.
    let limit = match number("limit")? {
        0 => 25,
        n => n.min(100),
    };
    let offset = number("offset")?;
    let page: Vec<_> = genres
        .iter()
        .skip(offset)
        .take(limit)
        .map(|g| serde_json::json!({ "id": g.id, "name": g.name, "disambiguation": g.disambiguation }))
        .collect();
    // musicbrainz.org reports the offset as the count of a page past the end.
    let count = if page.is_empty() {
        offset
    } else {
        genres.len()
    };
    let body = serde_json::json!({ "genres": page, "genre-count": count, "genre-offset": offset });
    Ok(Reply::ok(JSON, body.to_string().into_bytes()))
}

async fn not_found(
    State(snapshot): State<Arc<Snapshot>>,
    Query(params): Params,
    headers: HeaderMap,
) -> Response {
    let reply = format(&params, &headers, false)
        .map(|_| Reply::error(StatusCode::NOT_FOUND, "Not Found"))
        .unwrap_or_else(|e| e);
    reply.into_response(&snapshot)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use axum::body::{Body, to_bytes};
    use axum::http::Request;
    use reprise_snapshot::manifest::Manifest;
    use reprise_snapshot::parse_mbid;
    use reprise_snapshot::redirects::RedirectWriter;
    use reprise_snapshot::store::StoreWriter;
    use tower::ServiceExt;

    use super::*;
    use crate::inc::ENTITIES;

    const ARTIST: &str = "11111111-1111-4111-8111-111111111111";
    const MERGED: &str = "22222222-2222-4222-8222-222222222222";
    const RELEASE: &str = "33333333-3333-4333-8333-333333333333";
    const UNKNOWN: &str = "3f2c4b1e-6c4a-4b8e-9b9e-1c2d3e4f5a6b";
    const GROUP: &str = "55555555-5555-4555-8555-555555555555";
    const RECORDING: &str = "66666666-6666-4666-8666-666666666666";
    const WORK: &str = "77777777-7777-4777-8777-777777777777";
    /// A relationship type with many on its work end, like a performance.
    const PERFORMANCE: &str = "88888888-8888-4888-8888-888888888888";

    /// A snapshot with one artist (and a merged MBID pointing to it) with
    /// misc data, one release and three genres.
    fn snapshot() -> Arc<Snapshot> {
        static SNAPSHOT: std::sync::OnceLock<Arc<Snapshot>> = std::sync::OnceLock::new();
        Arc::clone(SNAPSHOT.get_or_init(build))
    }

    fn build() -> Arc<Snapshot> {
        let dir: PathBuf =
            std::env::temp_dir().join(format!("reprise-server-api-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let release = r#"{"title":"R","artist-credit":[{"name":"A"}],"label-info":[],"release-group":{"id":"55555555-5555-4555-8555-555555555555","title":"G","artist-credit":[{"name":"A"}]},"media":[{"position":1,"track-count":1,"track-offset":0,"tracks":[{"title":"T","artist-credit":[{"name":"A"}],"recording":{"id":"66666666-6666-4666-8666-666666666666","title":"T","artist-credit":[{"name":"A"}]}}]}]}"#;
        let genres = [
            ("44444444-4444-4444-8444-444444444441", "rock 10"),
            ("44444444-4444-4444-8444-444444444442", "ambient"),
            ("44444444-4444-4444-8444-444444444443", "rock 9"),
        ];
        for (entity, _) in ENTITIES {
            let mut docs: Vec<(String, String)> = match entity {
                "artist" => vec![(ARTIST.into(), r#"{"name":"A"}"#.into())],
                "release" => vec![(RELEASE.into(), release.into())],
                "recording" => vec![(RECORDING.into(), r#"{"title":"T"}"#.into())],
                "genre" => genres
                    .iter()
                    .map(|(id, name)| {
                        (
                            (*id).into(),
                            format!(r#"{{"name":"{name}","disambiguation":""}}"#),
                        )
                    })
                    .collect(),
                _ => vec![],
            };
            docs.sort();
            let mut w = StoreWriter::create(&dir, entity, &[], 3).unwrap();
            for (id, doc) in docs {
                w.add(parse_mbid(&id).unwrap(), doc.as_bytes()).unwrap();
            }
            w.finish().unwrap();
            if !matches!(entity, "genre" | "url") {
                let mut w = StoreWriter::create(&dir, &format!("{entity}.misc"), &[], 3).unwrap();
                if entity == "artist" {
                    let misc = r#"{"aliases":[{"name":"B"}],"annotation":"Note","tags":[{"name":"rock","count":2}],"genres":[],"rating":{"votes-count":3,"value":4.5}}"#;
                    w.add(parse_mbid(ARTIST).unwrap(), misc.as_bytes()).unwrap();
                }
                w.finish().unwrap();
            }
            if entity != "genre" {
                let mut w = StoreWriter::create(&dir, &format!("{entity}.rels"), &[], 3).unwrap();
                let performance = format!(
                    r#"{{"type":"performance","type-id":"{PERFORMANCE}","direction":"forward","target-type":"work","work":{{"id":"{WORK}","title":"W"}}}}"#
                );
                let level = match entity {
                    "release-group" => Some((
                        GROUP,
                        r#"[{"type":"part of","target-type":"series","series":{"name":"S"}}]"#
                            .to_owned(),
                    )),
                    "recording" => Some((RECORDING, format!("[{performance}]"))),
                    "work" => Some((
                        WORK,
                        format!(
                            r#"[{{"type":"composer","direction":"backward","target-type":"artist","artist":{{"name":"C"}}}},
                        {{"type":"performance","type-id":"{PERFORMANCE}","direction":"backward","target-type":"recording","recording":{{"title":"T"}}}}]"#
                        ),
                    )),
                    _ => None,
                };
                if let Some((id, rels)) = level {
                    w.add(parse_mbid(id).unwrap(), rels.as_bytes()).unwrap();
                }
                if entity == "artist" {
                    let rels = r#"[{"type":"member of band","target-type":"artist","artist":{"name":"M"}},
                        {"type":"performer","target-type":"recording","recording":{"title":"T","artist-credit":[{"name":"A"}]}},
                        {"type":"part of","target-type":"release_group","release_group":{"title":"G","artist-credit":[]}},
                        {"type":"official homepage","target-type":"url","url":{"resource":"https://example.org/"}}]"#;
                    w.add(parse_mbid(ARTIST).unwrap(), rels.as_bytes()).unwrap();
                }
                w.finish().unwrap();
            }
            let mut r = RedirectWriter::create(&dir, entity).unwrap();
            if entity == "artist" {
                r.add(parse_mbid(MERGED).unwrap(), parse_mbid(ARTIST).unwrap())
                    .unwrap();
            }
            r.finish().unwrap();
        }
        // Linked lists: the artist's and the recording's release.
        let item = format!(r#"[["{RELEASE}","official","album",["live"]]]"#);
        for store in crate::linked::STORES {
            let mut w = StoreWriter::create(&dir, store, &[], 3).unwrap();
            match store {
                "artist.releases" => w.add(parse_mbid(ARTIST).unwrap(), item.as_bytes()).unwrap(),
                "recording.releases" => w
                    .add(parse_mbid(RECORDING).unwrap(), item.as_bytes())
                    .unwrap(),
                _ => {}
            }
            w.finish().unwrap();
        }
        std::fs::write(
            dir.join("cardinality.json"),
            format!(r#"{{"{PERFORMANCE}": [0, 1]}}"#),
        )
        .unwrap();
        Manifest::write(&dir, "20261205-002220", BTreeMap::new()).unwrap();
        Arc::new(Snapshot::open(&dir).unwrap())
    }

    async fn get(uri: &str, accept: Option<&str>) -> (StatusCode, HeaderMap, String) {
        let mut req = Request::get(uri);
        if let Some(a) = accept {
            req = req.header(header::ACCEPT, a);
        }
        let res = router(snapshot())
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .unwrap();
        let (parts, body) = res.into_parts();
        let body = to_bytes(body, usize::MAX).await.unwrap();
        (
            parts.status,
            parts.headers,
            String::from_utf8(body.to_vec()).unwrap(),
        )
    }

    fn json(body: &str) -> serde_json::Value {
        serde_json::from_str(body).unwrap()
    }

    #[tokio::test]
    async fn looks_up_an_entity_and_a_merged_mbid() {
        let (status, headers, body) = get(&format!("/ws/2/artist/{ARTIST}?fmt=json"), None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(json(&body), serde_json::json!({"id": ARTIST, "name": "A"}));
        assert_eq!(headers["content-type"], JSON);
        assert_eq!(headers["x-reprise-dump"], "20261205-002220");
        assert_eq!(headers["etag"], "\"20261205-002220\"");
        assert_eq!(headers["access-control-allow-origin"], "*");
        let upper = MERGED.to_uppercase();
        let (status, _, body) =
            get(&format!("/ws/2/artist/{upper}"), Some("application/json")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(json(&body)["id"], ARTIST);
    }

    #[tokio::test]
    async fn adds_the_misc_data_asked_for() {
        let (status, _, body) = get(
            &format!("/ws/2/artist/{MERGED}?fmt=json&inc=aliases+tags+ratings"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            json(&body),
            serde_json::json!({"id": ARTIST, "name": "A", "aliases": [{"name": "B"}],
                "tags": [{"name": "rock", "count": 2}], "rating": {"votes-count": 3, "value": 4.5}})
        );
        // No misc document: the empty values; a release has no rating.
        let (status, _, body) = get(
            &format!("/ws/2/release/{RELEASE}?fmt=json&inc=annotation+genres+ratings"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let release = json(&body);
        assert_eq!(release["annotation"], serde_json::Value::Null);
        assert_eq!(release["genres"], serde_json::json!([]));
        assert!(release.get("rating").is_none());
        assert!(release.get("media").is_none());
    }

    #[tokio::test]
    async fn large_answers_wait_for_memory() {
        use std::time::Duration;
        // A document larger than the budget takes all of it: the next answer waits.
        let big = super::reserve(256 << 20).await;
        let next = tokio::time::timeout(Duration::from_millis(50), super::reserve(1000));
        assert!(next.await.is_err());
        drop(big);
        let next = tokio::time::timeout(Duration::from_millis(50), super::reserve(1000));
        assert!(next.await.is_ok());
    }

    #[tokio::test]
    async fn adds_the_relationships_asked_for() {
        let rels = |inc: &str| {
            let uri = format!("/ws/2/artist/{ARTIST}?fmt=json&inc={inc}");
            async move { json(&get(&uri, None).await.2)["relations"].clone() }
        };
        let types = |rels: &serde_json::Value| -> Vec<String> {
            rels.as_array()
                .unwrap()
                .iter()
                .map(|r| r["type"].as_str().unwrap().to_owned())
                .collect()
        };
        assert_eq!(types(&rels("url-rels").await), ["official homepage"]);
        // Targets' artist credits only with artist-credits.
        let r = rels("artist-rels+recording-rels+release-group-rels").await;
        assert_eq!(types(&r), ["member of band", "performer", "part of"]);
        assert!(r[1]["recording"].get("artist-credit").is_none());
        assert!(r[2]["release_group"].get("artist-credit").is_none());
        let r = rels("recording-rels+artist-credits").await;
        assert_eq!(r[0]["recording"]["artist-credit"][0]["name"], "A");
        // An entity without relationships: an empty list.
        let (status, _, body) = get(
            &format!("/ws/2/release/{RELEASE}?fmt=json&inc=artist-rels"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(json(&body)["relations"], serde_json::json!([]));
        assert!(json(&body).get("media").is_none());
    }

    #[tokio::test]
    async fn adds_the_relationships_at_each_level() {
        let release = |inc: &str| {
            let uri = format!("/ws/2/release/{RELEASE}?fmt=json&inc={inc}");
            async move { json(&get(&uri, None).await.2) }
        };
        let all = "recordings+release-groups+series-rels+work-rels+artist-rels+recording-rels";
        let doc = release(&format!(
            "{all}+recording-level-rels+release-group-level-rels+work-level-rels"
        ))
        .await;
        assert_eq!(doc["relations"], serde_json::json!([]));
        assert_eq!(doc["release-group"]["relations"][0]["type"], "part of");
        let rels = &doc["media"][0]["tracks"][0]["recording"]["relations"];
        assert_eq!(rels[0]["type"], "performance");
        // The work keeps its composer, not its performances: it has many of them.
        let work = &rels[0]["work"]["relations"];
        assert_eq!(work.as_array().unwrap().len(), 1);
        assert_eq!(work[0]["type"], "composer");
        // Each level only when asked for, and only with the entities it applies to.
        let doc = release(all).await;
        assert!(doc["release-group"].get("relations").is_none());
        assert!(
            doc["media"][0]["tracks"][0]["recording"]
                .get("relations")
                .is_none()
        );
        let doc = release("recordings+recording-level-rels+work-rels").await;
        let rels = &doc["media"][0]["tracks"][0]["recording"]["relations"];
        assert!(rels[0]["work"].get("relations").is_none());
        let doc = release("recording-level-rels+release-group-level-rels+artist-rels").await;
        assert!(doc.get("media").is_none() && doc.get("release-group").is_none());
    }

    #[tokio::test]
    async fn adds_the_linked_entities() {
        let lookup = |path: String| async move { json(&get(&path, None).await.2) };
        let doc = lookup(format!(
            "/ws/2/artist/{ARTIST}?fmt=json&inc=releases+aliases"
        ))
        .await;
        let release = &doc["releases"][0];
        assert_eq!(doc["releases"].as_array().unwrap().len(), 1);
        assert_eq!(release["id"], RELEASE);
        assert_eq!(release["title"], "R");
        // Nested, a release shows none of what other inc= values add.
        for key in ["artist-credit", "release-group", "media", "label-info"] {
            assert!(release.get(key).is_none(), "{key}");
        }
        assert_eq!(release["aliases"], serde_json::json!([]));
        assert!(doc.get("recordings").is_none());
        // type= and status= filter the list.
        for (filter, count) in [
            ("type=album&status=official", 1),
            ("type=live", 1),
            ("type=single", 0),
            ("status=bootleg", 0),
        ] {
            let doc = lookup(format!(
                "/ws/2/artist/{ARTIST}?fmt=json&inc=releases&{filter}"
            ))
            .await;
            assert_eq!(doc["releases"].as_array().unwrap().len(), count, "{filter}");
        }
        let doc = lookup(format!("/ws/2/artist/{ARTIST}?fmt=json&inc=recordings")).await;
        assert_eq!(doc["recordings"], serde_json::json!([]));
        // A recording's releases show only its medium and track.
        let doc = lookup(format!(
            "/ws/2/recording/{RECORDING}?fmt=json&inc=releases+media"
        ))
        .await;
        let medium = &doc["releases"][0]["media"][0];
        assert_eq!(medium["track-offset"], 0);
        assert_eq!(medium["tracks"][0]["title"], "T");
        assert!(medium["tracks"][0].get("recording").is_none());
    }

    #[tokio::test]
    async fn answers_errors_like_musicbrainz() {
        let error = |msg: &str| serde_json::json!({"error": msg, "help": HELP});
        for (uri, status, msg) in [
            (format!("/ws/2/artist/{UNKNOWN}?fmt=json"), 404, "Not Found"),
            (
                "/ws/2/artist/not-an-mbid?fmt=json".into(),
                400,
                "Invalid mbid.",
            ),
            (
                "/ws/2/artist/00000000-0000-0000-0000-000000000000?fmt=json".into(),
                400,
                "Invalid mbid.",
            ),
            (format!("/ws/2/artis/{ARTIST}?fmt=json"), 404, "Not Found"),
            ("/ws/2/nothing?fmt=json".into(), 404, "Not Found"),
            (
                format!("/ws/2/artist/{UNKNOWN}?fmt=json&inc=labels"),
                400,
                "labels is not a valid inc parameter for the artist resource.",
            ),
            (
                format!("/ws/2/artist/{ARTIST}?fmt=json&inc=user-tags"),
                401,
                "You are not authorized to access this resource.",
            ),
            (
                format!("/ws/2/artist/{ARTIST}?fmt=json&type=album"),
                400,
                "type is not a valid parameter unless releases or release-groups are requested.",
            ),
            // Every inc= value is checked before the MBID, and before credentials.
            (
                "/ws/2/artist/nope?fmt=json&inc=user-tags+foo".into(),
                400,
                "foo is not a valid inc parameter for the artist resource.",
            ),
            (
                format!("/ws/2/area/{ARTIST}?fmt=json&inc=media"),
                400,
                "media is not a valid option for the inc parameter for the area resource unless you specify one of the following other inc parameters: releases",
            ),
            (
                format!("/ws/2/artist/{ARTIST}?fmt=json&inc=releases&status=official|foo"),
                400,
                "foo is not a recognized release status.",
            ),
            (
                format!("/ws/2/artist/{ARTIST}?fmt=json&inc=release-groups&status=official"),
                400,
                "status is not a valid parameter unless releases are requested.",
            ),
            (format!("/ws/2/artist/{ARTIST}/?fmt=json"), 404, "Not Found"),
            (
                "/ws/2/genre/all?fmt=json&offset=-1".into(),
                400,
                "The 'limit' and 'offset' parameters must be positive integers",
            ),
        ] {
            let (got, headers, body) = get(&uri, None).await;
            assert_eq!(got.as_u16(), status, "{uri}");
            assert_eq!(json(&body), error(msg), "{uri}");
            assert_eq!(headers["x-reprise-dump"], "20261205-002220");
        }
        let (status, _, body) = get(&format!("/ws/2/artist/{ARTIST}?fmt=foo"), None).await;
        assert_eq!(status, StatusCode::NOT_ACCEPTABLE);
        assert_eq!(body, BAD_FORMAT);
        // XML until M4.
        let (status, _, _) = get(&format!("/ws/2/artist/{ARTIST}"), None).await;
        assert_eq!(status, StatusCode::NOT_ACCEPTABLE);
    }

    #[tokio::test]
    async fn keeps_only_the_release_data_asked_for() {
        let uri = |inc: &str| format!("/ws/2/release/{RELEASE}?fmt=json&inc={inc}");
        let keys = |body: &str| -> Vec<String> {
            json(body).as_object().unwrap().keys().cloned().collect()
        };
        let (_, _, body) = get(&uri(""), None).await;
        assert_eq!(keys(&body), ["id", "title"]);
        let (_, _, body) = get(&uri("labels+release-groups"), None).await;
        assert_eq!(keys(&body), ["id", "label-info", "release-group", "title"]);
        let (_, _, body) = get(&uri("media"), None).await;
        assert_eq!(
            json(&body)["media"],
            serde_json::json!([{"position": 1, "track-count": 1}])
        );
        let (_, _, body) = get(&uri("recordings"), None).await;
        let track = &json(&body)["media"][0]["tracks"][0];
        assert!(
            track.get("artist-credit").is_none()
                && track["recording"].get("artist-credit").is_none()
        );
        let (_, _, body) = get(&uri("recordings+artist-credits"), None).await;
        let doc = json(&body);
        assert_eq!(
            doc["artist-credit"],
            doc["media"][0]["tracks"][0]["recording"]["artist-credit"]
        );
        assert_eq!(
            doc["artist-credit"],
            doc["media"][0]["tracks"][0]["recording"]["artist-credit"]
        );
        let (_, _, body) = get(&uri("release-groups"), None).await;
        assert!(json(&body)["release-group"].get("artist-credit").is_none());
        let (_, _, body) = get(&uri("release-groups+artist-credits"), None).await;
        assert_eq!(
            json(&body)["release-group"]["artist-credit"][0]["name"],
            "A"
        );
        // Valid, but its data is not built yet; and with discids, needs releases.
        let (status, _, _) = get(&uri("collections"), None).await;
        assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
        let (status, _, _) = get(
            &format!("/ws/2/artist/{ARTIST}?fmt=json&inc=releases+discids"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
        // A genre lookup ignores inc=.
        let (status, _, _) = get(
            "/ws/2/genre/44444444-4444-4444-8444-444444444441?fmt=json&inc=foo",
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
    }

    #[tokio::test]
    async fn lists_genres() {
        let (_, _, body) = get("/ws/2/genre/all?fmt=json&limit=2&offset=1", None).await;
        let doc = json(&body);
        assert_eq!(doc["genre-count"], 3);
        assert_eq!(doc["genre-offset"], 1);
        let names: Vec<&str> = doc["genres"]
            .as_array()
            .unwrap()
            .iter()
            .map(|g| g["name"].as_str().unwrap())
            .collect();
        // Numbers by value, as MusicBrainz sorts them.
        assert_eq!(names, ["rock 9", "rock 10"]);
        let (_, _, body) = get("/ws/2/genre/all?fmt=json&limit=0", None).await;
        assert_eq!(json(&body)["genres"].as_array().unwrap().len(), 3);
        let (_, _, body) = get("/ws/2/genre/all?fmt=json&offset=7", None).await;
        assert_eq!(
            json(&body),
            serde_json::json!({"genres": [], "genre-count": 7, "genre-offset": 7})
        );
        let (status, headers, body) = get("/ws/2/genre/all?limit=1", Some("text/plain")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers["content-type"], "text/plain; charset=utf-8");
        assert_eq!(body, "ambient\nrock 9\nrock 10");
    }
}
