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
use crate::snapshot::{LOOKED_UP, Live, Snapshot};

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

pub fn router(live: Arc<Live>) -> Router {
    Router::new()
        .route("/ws/2/genre/all", get(genre_all))
        .route("/ws/2/{entity}", get(search))
        .route("/ws/2/{entity}/{id}", get(lookup))
        .fallback(not_found)
        .with_state(live)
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

fn param<'a>(params: &'a [(String, String)], key: &str) -> Option<&'a str> {
    params
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

/// `fmt=` wins over `Accept`; XML is the default. Reprise serves no XML, so
/// a request that would get it is refused.
fn format(params: &[(String, String)], headers: &HeaderMap) -> Result<(), Reply> {
    let json = match param(params, "fmt") {
        Some("json") => true,
        Some("xml") => false,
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
            accept.contains("application/json")
        }
    };
    if !json {
        return Err(Reply {
            status: StatusCode::NOT_ACCEPTABLE,
            content_type: "text/plain; charset=utf-8",
            body: "Reprise does not serve XML: add fmt=json or Accept: application/json.\n".into(),
        });
    }
    Ok(())
}

async fn lookup(
    State(live): State<Arc<Live>>,
    Path((entity, id)): Path<(String, String)>,
    Query(params): Params,
    headers: HeaderMap,
) -> Response {
    let snapshot = live.get();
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
    format(params, headers)?;
    if !inc::is_entity(&entity) {
        return Err(Reply::error(StatusCode::NOT_FOUND, "Not Found"));
    }
    if !LOOKED_UP.contains(&entity.as_str()) {
        return Err(Reply::error(
            StatusCode::NOT_IMPLEMENTED,
            &format!("{entity} lookups are not available on Reprise."),
        ));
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
    let rels = inc::wants_rels(&incs);
    let found = tokio::task::spawn_blocking(move || s.lookup(&e, &id, rels)).await;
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
    let _permit = reserve(f.doc.len() + f.rels.as_ref().map_or(0, Vec::len)).await;
    let s = Arc::clone(snapshot);
    // Parsing a large document takes long: off the async workers too.
    match tokio::task::spawn_blocking(move || inc::render(&entity, &f, &incs, &s)).await {
        Ok(Ok(body)) => Ok(Reply::ok(JSON, body)),
        Ok(Err(e)) => {
            eprintln!("render: {e:#}");
            Err(Reply::error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Internal Server Error",
            ))
        }
        Err(e) => {
            eprintln!("render: {e}");
            Err(Reply::error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Internal Server Error",
            ))
        }
    }
}

async fn search(
    State(live): State<Arc<Live>>,
    Path(entity): Path<String>,
    Query(params): Params,
    headers: HeaderMap,
) -> Response {
    let snapshot = live.get();
    let reply = search_reply(&snapshot, entity, &params, &headers)
        .await
        .unwrap_or_else(|e| e);
    reply.into_response(&snapshot)
}

/// The query forms Heron sends, on the fields it uses ([`crate::query`]).
const QUERY_NOT_SERVED: &str =
    "This query is not available on Reprise: it answers the queries Heron Broadcaster sends.";

async fn search_reply(
    snapshot: &Arc<Snapshot>,
    entity: String,
    params: &[(String, String)],
    headers: &HeaderMap,
) -> Result<Reply, Reply> {
    format(params, headers)?;
    if !inc::is_entity(&entity) {
        return Err(Reply::error(StatusCode::NOT_FOUND, "Not Found"));
    }
    let not_served = |msg: &str| Reply::error(StatusCode::NOT_IMPLEMENTED, msg);
    let Some(text) = param(params, "query") else {
        return Err(not_served("Browse requests are not available on Reprise."));
    };
    if !snapshot.search.contains_key(entity.as_str()) {
        return Err(not_served(&format!(
            "{entity} searches are not available on Reprise."
        )));
    }
    // Each word costs a pass over its matches: 1,000 × "a" took 4.4 s on the
    // real dump. Heron's queries are at most 330 bytes and 48 words.
    let words = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .count();
    let query = (text.len() <= MAX_QUERY && words <= MAX_WORDS)
        .then(|| crate::query::parse(text))
        .flatten()
        .ok_or_else(|| not_served(QUERY_NOT_SERVED))?;
    // MusicBrainz's bounds: 1 to 100 hits, 25 by default.
    let limit = param(params, "limit")
        .and_then(|l| l.parse::<usize>().ok())
        .map_or(25, |l| l.clamp(1, 100));
    let offset = param(params, "offset")
        .and_then(|o| o.parse::<usize>().ok())
        .unwrap_or(0)
        .min(MAX_OFFSET);
    let s = Arc::clone(snapshot);
    let found = tokio::task::spawn_blocking(move || {
        s.search[entity.as_str()].search(&entity, &query, limit, offset)
    })
    .await;
    match found {
        Ok(Ok(Some(body))) => Ok(Reply::ok(JSON, body)),
        Ok(Ok(None)) => Err(not_served(QUERY_NOT_SERVED)),
        Ok(Err(e)) => {
            eprintln!("search: {e:#}");
            Err(Reply::error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Internal Server Error",
            ))
        }
        Err(e) => {
            eprintln!("search: {e}");
            Err(Reply::error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Internal Server Error",
            ))
        }
    }
}

/// Paging deeper keeps every hit before the page in memory.
const MAX_OFFSET: usize = 10_000;
/// Longest search query served, in bytes.
const MAX_QUERY: usize = 2048;
/// Most words in a search query served: an upper bound on its terms, since
/// the text analyser splits on what is not a letter or a digit.
const MAX_WORDS: usize = 128;

async fn genre_all(
    State(live): State<Arc<Live>>,
    Query(params): Params,
    headers: HeaderMap,
) -> Response {
    let snapshot = live.get();
    let reply = format(&params, &headers)
        .map(|_| {
            Reply::error(
                StatusCode::NOT_IMPLEMENTED,
                "genre/all is not available on Reprise.",
            )
        })
        .unwrap_or_else(|e| e);
    reply.into_response(&snapshot)
}

async fn not_found(
    State(live): State<Arc<Live>>,
    Query(params): Params,
    headers: HeaderMap,
) -> Response {
    let snapshot = live.get();
    let reply = format(&params, &headers)
        .map(|_| Reply::error(StatusCode::NOT_FOUND, "Not Found"))
        .unwrap_or_else(|e| e);
    reply.into_response(&snapshot)
}

#[cfg(test)]
pub(crate) mod tests {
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

    const ARTIST: &str = "11111111-1111-4111-8111-111111111111";
    const MERGED: &str = "22222222-2222-4222-8222-222222222222";
    const RELEASE: &str = "33333333-3333-4333-8333-333333333333";
    const UNKNOWN: &str = "3f2c4b1e-6c4a-4b8e-9b9e-1c2d3e4f5a6b";
    const OTHER: &str = "44444444-4444-4444-8444-444444444444";
    const GROUP: &str = "55555555-5555-4555-8555-555555555555";
    const RECORDING: &str = "66666666-6666-4666-8666-666666666666";
    const LABEL: &str = "77777777-7777-4777-8777-777777777777";

    /// A snapshot with one artist (and a merged MBID pointing to it) with
    /// relationships, and one release credited to it, whose release group
    /// and recording also credit another artist; genres on most of them.
    fn snapshot() -> Arc<Snapshot> {
        static SNAPSHOT: std::sync::OnceLock<Arc<Snapshot>> = std::sync::OnceLock::new();
        Arc::clone(SNAPSHOT.get_or_init(build))
    }

    fn store(dir: &std::path::Path, name: &str, docs: &[(&str, String)]) {
        let mut docs = docs.to_vec();
        docs.sort();
        let mut w = StoreWriter::create(dir, name, &[], 3).unwrap();
        for (id, doc) in docs {
            w.add(parse_mbid(id).unwrap(), doc.as_bytes()).unwrap();
        }
        w.finish().unwrap();
    }

    fn build() -> Arc<Snapshot> {
        let dir: PathBuf =
            std::env::temp_dir().join(format!("reprise-server-api-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        fixture(&dir, "20261205-002220");
        Arc::new(Snapshot::open(&dir).unwrap())
    }

    /// Writes the test snapshot to `dir`, for dump `dump`.
    pub(crate) fn fixture(dir: &std::path::Path, dump: &str) {
        std::fs::create_dir_all(dir).unwrap();
        let credit = |ids: &[&str]| {
            let names: Vec<String> = ids
                .iter()
                .map(|id| format!(r#"{{"name":"A","artist":{{"id":"{id}"}}}}"#))
                .collect();
            format!("[{}]", names.join(","))
        };
        let release = format!(
            r#"{{"title":"R","artist-credit":{ac},"label-info":[{{"catalog-number":"X","label":{{"id":"{LABEL}"}}}}],
            "release-group":{{"id":"{GROUP}","title":"G","artist-credit":{both}}},
            "media":[{{"position":1,"track-count":1,"track-offset":0,"tracks":[{{"title":"T","artist-credit":{other},
            "recording":{{"id":"{RECORDING}","title":"T","artist-credit":{other},"isrcs":["GBAAA2000001"]}}}}]}}]}}"#,
            ac = credit(&[ARTIST]),
            both = credit(&[ARTIST, OTHER]),
            other = credit(&[OTHER]),
        );
        store(dir, "artist", &[(ARTIST, r#"{"name":"A"}"#.into())]);
        store(dir, "release", &[(RELEASE, release)]);
        let genre = |name: &str| format!(r#"{{"genres":[{{"name":"{name}","count":1}}]}}"#);
        store(
            dir,
            "artist.misc",
            &[(ARTIST, genre("a")), (OTHER, genre("o"))],
        );
        store(dir, "label.misc", &[(LABEL, genre("l"))]);
        store(dir, "recording.misc", &[(RECORDING, genre("rec"))]);
        store(dir, "release.misc", &[(RELEASE, genre("r"))]);
        store(dir, "release-group.misc", &[]);
        let rels = r#"[{"type":"member of band","target-type":"artist","artist":{"name":"M"}},
            {"type":"official homepage","target-type":"url","url":{"resource":"https://example.org/"}}]"#;
        store(dir, "artist.rels", &[(ARTIST, rels.into())]);
        for entity in LOOKED_UP {
            let mut r = RedirectWriter::create(dir, entity).unwrap();
            if entity == "artist" {
                r.add(parse_mbid(MERGED).unwrap(), parse_mbid(ARTIST).unwrap())
                    .unwrap();
            }
            r.finish().unwrap();
        }
        Manifest::write(dir, dump, BTreeMap::new()).unwrap();
    }

    async fn get(uri: &str, accept: Option<&str>) -> (StatusCode, HeaderMap, String) {
        let mut req = Request::get(uri);
        if let Some(a) = accept {
            req = req.header(header::ACCEPT, a);
        }
        let res = router(Arc::new(Live::new(snapshot())))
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
    async fn adds_the_genres_at_every_level() {
        let uri = |inc: &str| format!("/ws/2/release/{RELEASE}?fmt=json&inc={inc}");
        let genre = |name: &str| serde_json::json!([{"name": name, "count": 1}]);
        let (status, _, body) = get(
            &uri("genres+artist-credits+labels+recordings+release-groups"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let doc = json(&body);
        assert_eq!(doc["genres"], genre("r"));
        assert_eq!(doc["artist-credit"][0]["artist"]["genres"], genre("a"));
        assert_eq!(doc["label-info"][0]["label"]["genres"], genre("l"));
        // No genres document: an empty list.
        let group = &doc["release-group"];
        assert_eq!(group["genres"], serde_json::json!([]));
        // Not on an artist the release's credit names already.
        assert!(group["artist-credit"][0]["artist"].get("genres").is_none());
        assert_eq!(group["artist-credit"][1]["artist"]["genres"], genre("o"));
        let track = &doc["media"][0]["tracks"][0];
        assert_eq!(track["artist-credit"][0]["artist"]["genres"], genre("o"));
        assert_eq!(track["recording"]["genres"], genre("rec"));
        // Nor, on a recording, on one its track's credit names.
        let artist = &track["recording"]["artist-credit"][0]["artist"];
        assert!(artist.get("genres").is_none());
        // Only when asked for.
        let (_, _, body) = get(&uri("labels"), None).await;
        let doc = json(&body);
        assert!(
            doc.get("genres").is_none() && doc["label-info"][0]["label"].get("genres").is_none()
        );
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
            let uri = format!("/ws/2/artist/{MERGED}?fmt=json&inc={inc}");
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
        assert_eq!(types(&rels("artist-rels").await), ["member of band"]);
        assert_eq!(
            types(&rels("artist-rels+url-rels").await),
            ["member of band", "official homepage"]
        );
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
                format!("/ws/2/artist/{ARTIST}?fmt=json&inc=media"),
                400,
                "media is not a valid option for the inc parameter for the artist resource unless you specify one of the following other inc parameters: releases",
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
            // Valid, but not among Heron's queries.
            (
                format!("/ws/2/area/{ARTIST}?fmt=json&inc=media"),
                501,
                "area lookups are not available on Reprise.",
            ),
            (
                format!("/ws/2/artist/{ARTIST}?fmt=json&inc=aliases+url-rels"),
                501,
                "inc=aliases is not available on Reprise.",
            ),
            (
                format!("/ws/2/release/{RELEASE}?fmt=json&inc=recording-level-rels"),
                501,
                "inc=recording-level-rels is not available on Reprise.",
            ),
            (
                format!("/ws/2/artist/{ARTIST}?fmt=json&inc=releases+media"),
                501,
                "inc=releases is not available on Reprise.",
            ),
            (
                "/ws/2/genre/all?fmt=json".into(),
                501,
                "genre/all is not available on Reprise.",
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
        // No XML.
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
        let track = &doc["media"][0]["tracks"][0];
        assert_eq!(doc["artist-credit"][0]["artist"]["id"], ARTIST);
        assert_eq!(track["artist-credit"], track["recording"]["artist-credit"]);
        assert_eq!(
            track["recording"]["artist-credit"][0]["artist"]["id"],
            OTHER
        );
        let (_, _, body) = get(&uri("release-groups"), None).await;
        assert!(json(&body)["release-group"].get("artist-credit").is_none());
        let (_, _, body) = get(&uri("release-groups+artist-credits"), None).await;
        assert_eq!(
            json(&body)["release-group"]["artist-credit"][0]["name"],
            "A"
        );
        // ISRCs only with isrcs.
        let (_, _, body) = get(&uri("recordings+isrcs"), None).await;
        let recording = &json(&body)["media"][0]["tracks"][0]["recording"];
        assert_eq!(recording["isrcs"], serde_json::json!(["GBAAA2000001"]));
        let (_, _, body) = get(&uri("recordings"), None).await;
        assert!(
            json(&body)["media"][0]["tracks"][0]["recording"]
                .get("isrcs")
                .is_none()
        );
    }
}
