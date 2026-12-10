// SPDX-License-Identifier: AGPL-3.0-or-later

//! From loaded tables to a finished snapshot: documents, redirects, manifest.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;

use anyhow::{Context, Result, bail, ensure};
use reprise_snapshot::manifest::Manifest;
use reprise_snapshot::redirects::RedirectWriter;
use reprise_snapshot::store::{StoreWriter, train_dictionary};
use reprise_snapshot::{collation, parse_mbid};

use crate::tables;
use serde::Deserialize;
use serde_json::value::RawValue;

const PRELUDE: &str = include_str!("../sql/prelude.sql");
const MISC: &str = include_str!("../sql/misc.sql");
const RELATIONS: &str = include_str!("../sql/relations.sql");
const RELS: &str = include_str!("../sql/rels.sql");

/// The entity types looked up, with their query. Each query selects `id` and
/// `doc` from `c`, the chunk of the entity's table being built.
pub const ENTITIES: [(&str, &str); 2] = [
    ("artist", include_str!("../sql/artist.sql")),
    ("release", include_str!("../sql/release.sql")),
];

/// The dictionary is trained on the first documents of the first chunk.
const DICT_SAMPLES: usize = 100_000;
const MIN_SAMPLES: usize = 1_000;
const DICT_SIZE: usize = 112 * 1024;
const LEVEL: i32 = 3;

#[derive(Deserialize)]
struct Line<'a> {
    id: &'a str,
    #[serde(borrow)]
    doc: &'a RawValue,
}

/// Builds the snapshot of dump `id` into `out`, which must be empty, from the
/// tables in `db`, using `work` for intermediate files.
pub fn build(db: &duckdb::Connection, id: &str, work: &Path, out: &Path) -> Result<()> {
    std::fs::create_dir_all(work)?;
    std::fs::create_dir_all(out)?;
    // The manifest lists every file in `out`: leftovers would be published.
    ensure!(
        std::fs::read_dir(out)?.next().is_none(),
        "{} is not empty",
        out.display()
    );
    db.execute_batch(PRELUDE).context("prelude")?;
    eprintln!("preparing relationships");
    relations(db, work)?;
    let mut counts = BTreeMap::new();
    for (entity, query) in ENTITIES {
        eprintln!("building {entity}");
        counts.insert(
            entity.to_owned(),
            documents(db, entity, entity, query, work, out)?,
        );
        counts.insert(format!("{entity}.redirects"), redirects(db, entity, out)?);
    }
    for t in tables::GENRED {
        let entity = t.replace('_', "-");
        let name = format!("{entity}.misc");
        eprintln!("building {name}");
        let query = MISC.replace("{t}", t);
        counts.insert(
            name.clone(),
            documents(db, &entity, &name, &query, work, out)?,
        );
    }
    eprintln!("building artist.rels");
    let query = RELS.replace("{t}", "artist");
    counts.insert(
        "artist.rels".to_owned(),
        documents(db, "artist", "artist.rels", &query, work, out)?,
    );
    counts.extend(crate::search::build(db, work, out)?);
    Manifest::write(out, id, counts)?;
    Ok(())
}

/// Prepares what the relationship documents are built from: `rel`, an
/// artist's relationships to artists (seen from both ends) and to urls; the
/// targets' short forms (`relations.sql`); and `target_key`, their
/// MusicBrainz sort keys.
fn relations(db: &duckdb::Connection, work: &Path) -> Result<()> {
    // `ord` is the entity whose name orders a relationship: between two
    // artists, the first end's, from both ends.
    db.execute_batch(
        "CREATE OR REPLACE TABLE rel AS
         SELECT 'artist' AS st, entity0 AS src, 'artist' AS tt, entity1 AS tgt, entity0 AS ord, link,
           'forward' AS dir, link_order, entity0_credit AS sc, entity1_credit AS tc, id FROM l_artist_artist
         UNION ALL SELECT 'artist', entity1, 'artist', entity0, entity0, link, 'backward', link_order,
           entity1_credit, entity0_credit, id FROM l_artist_artist
         UNION ALL SELECT 'artist', entity0, 'url', entity1, entity1, link, 'forward', link_order,
           entity0_credit, entity1_credit, id FROM l_artist_url;",
    )
    .context("relationships")?;
    db.execute_batch(RELATIONS)
        .context("relationship targets")?;
    // Sort keys as hex text, which sorts like the bytes. A url sorts by its
    // address, in byte order.
    let path = work.join("target_key.csv");
    {
        let mut file = std::io::BufWriter::new(File::create(&path)?);
        let mut stmt = db.prepare("SELECT tt, id, name FROM target WHERE tt <> 'url'")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let (tt, id, name): (String, i32, String) = (row.get(0)?, row.get(1)?, row.get(2)?);
            let key: String = collation::sort_key(&name)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            writeln!(file, "{tt},{id},{key}")?;
        }
        file.flush()?;
    }
    let file = path.to_string_lossy().replace('\'', "''");
    db.execute_batch(&format!(
        "CREATE OR REPLACE TABLE target_key AS SELECT * FROM read_csv('{file}', header = false, \
         columns = {{'tt': 'VARCHAR', 'id': 'INTEGER', 'k': 'VARCHAR'}});"
    ))
    .context("relationship sort keys")?;
    std::fs::remove_file(&path)?;
    Ok(())
}

fn table(entity: &str) -> String {
    entity.replace('-', "_")
}

/// Builds the store `name` from the entity's table in 16 chunks by the first
/// hex digit of the MBID, each sorted, so they follow each other in MBID
/// order. One chunk is on disk at a time; the dictionary is trained on the
/// first, a random sixteenth.
fn documents(
    db: &duckdb::Connection,
    entity: &str,
    name: &str,
    query: &str,
    work: &Path,
    out: &Path,
) -> Result<u64> {
    let mut writer: Option<StoreWriter> = None;
    for k in "0123456789abcdef".chars() {
        let path = work.join(format!("{name}-{k}.ndjson"));
        let file = path.to_string_lossy().replace('\'', "''");
        db.execute_batch(&format!(
            "COPY (WITH c AS (SELECT * FROM {t} WHERE starts_with(gid::VARCHAR, '{k}'))\n{query}\nORDER BY id)\n\
             TO '{file}' (FORMAT json);",
            t = table(entity)
        ))
        .with_context(|| format!("{name} documents, chunk {k}"))?;
        let w = match &mut writer {
            Some(w) => w,
            None => writer.insert(StoreWriter::create(out, name, &dictionary(&path)?, LEVEL)?),
        };
        for line in BufReader::with_capacity(1 << 20, File::open(&path)?).lines() {
            let line = line?;
            let doc: Line = serde_json::from_str(&line)?;
            w.add(parse_mbid(doc.id)?, doc.doc.get().as_bytes())?;
        }
        std::fs::remove_file(&path)?;
    }
    match writer {
        Some(w) => Ok(w.finish()?.documents),
        None => bail!("{name}: no chunk written"),
    }
}

fn dictionary(chunk: &Path) -> Result<Vec<u8>> {
    let mut samples = Vec::new();
    for line in BufReader::with_capacity(1 << 20, File::open(chunk)?)
        .lines()
        .take(DICT_SAMPLES)
    {
        let line = line?;
        samples.push(
            serde_json::from_str::<Line>(&line)?
                .doc
                .get()
                .as_bytes()
                .to_vec(),
        );
    }
    // zstd cannot train on a handful of documents; so few compress fine without.
    if samples.len() < MIN_SAMPLES {
        return Ok(Vec::new());
    }
    Ok(train_dictionary(&samples, DICT_SIZE)?)
}

/// Writes merged MBID → current MBID for the entity; returns their number.
fn redirects(db: &duckdb::Connection, entity: &str, out: &Path) -> Result<u64> {
    let mut writer = RedirectWriter::create(out, entity)?;
    let t = table(entity);
    // Genres have no redirect table: nothing to write.
    if entity != "genre" {
        let mut stmt = db.prepare(&format!(
            "SELECT r.gid::VARCHAR, e.gid::VARCHAR FROM {t}_gid_redirect r JOIN {t} e ON e.id = r.new_id"
        ))?;
        let mut pairs = Vec::new();
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let (from, to): (String, String) = (row.get(0)?, row.get(1)?);
            pairs.push((parse_mbid(&from)?, parse_mbid(&to)?));
        }
        // Sorted here: DuckDB streams an ORDER BY result in sorted runs, not
        // as one sorted list, when insertion order is not preserved.
        pairs.sort_unstable();
        for (from, to) in pairs {
            writer.add(from, to)?;
        }
    }
    Ok(writer.finish()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tables;
    use reprise_snapshot::redirects::Redirects;
    use reprise_snapshot::store::Store;
    use serde_json::{Value, json};
    use std::path::PathBuf;
    use std::process::Command;

    const ID: &str = "20261205-002220";

    fn fixtures() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
    }

    /// Packs the fixture tables into archives laid out like a real dump.
    fn pack(dump: &Path) {
        std::fs::create_dir_all(dump).unwrap();
        for archive in ["core", "derived", "caa"] {
            let mut members: Vec<String> = tables::tables()
                .iter()
                .filter(|t| t.archive == archive)
                .map(|t| format!("mbdump/{}", t.file))
                // Like the dump, leave out the empty link tables that have no fixture.
                .filter(|m| fixtures().join(m).exists())
                .collect();
            if archive == "core" {
                members.push("SCHEMA_SEQUENCE".into());
            }
            let ok = Command::new("tar")
                .arg("-cjf")
                .arg(dump.join(tables::archive_file(archive)))
                .arg("-C")
                .arg(fixtures())
                .args(&members)
                .status()
                .unwrap()
                .success();
            assert!(ok, "tar {archive}");
        }
    }

    fn run(dump: &Path, root: &Path) -> PathBuf {
        let (work, out) = (root.join("work"), root.join("out"));
        tables::extract(dump, &work).unwrap();
        let db = tables::open(&work, "1GB").unwrap();
        tables::load(&db, &work).unwrap();
        build(&db, ID, &work, &out).unwrap();
        out
    }

    fn doc(out: &Path, entity: &str, id: &str) -> Value {
        let store = Store::open(out, entity).unwrap();
        let bytes = store
            .reader()
            .unwrap()
            .get(&parse_mbid(id).unwrap())
            .unwrap();
        serde_json::from_slice(&bytes.unwrap_or_else(|| panic!("{entity} {id}"))).unwrap()
    }

    /// The search indexes hold every release and recording, and their hits.
    fn search_indexes(out: &Path) {
        use reprise_snapshot::search;
        use tantivy::schema::Value as _;
        let manifest = Manifest::open(out).unwrap();
        assert_eq!(manifest.counts["search/release"], 1);
        assert_eq!(manifest.counts["search/recording"], 2);
        let index = search::open(out, "recording").unwrap();
        let searcher = index.reader().unwrap().searcher();
        let field = search::field(&index, "hit").unwrap();
        let doc: tantivy::TantivyDocument = searcher.doc(tantivy::DocAddress::new(0, 0)).unwrap();
        let hit: Value =
            serde_json::from_str(doc.get_first(field).unwrap().as_str().unwrap()).unwrap();
        let release = &hit["releases"][0];
        assert_eq!(release["release-group"]["primary-type"], "Album");
        // The tracks before this one on its medium.
        let track = &release["media"][0];
        assert_eq!(
            track["track-offset"].as_u64().unwrap() + 1,
            track["track"][0]["number"]
                .as_str()
                .unwrap()
                .parse::<u64>()
                .unwrap()
        );
        assert!(hit["title"].is_string());
    }

    #[test]
    fn builds_the_fixture_dump_the_same_way_twice() {
        let root = std::env::temp_dir().join(format!("reprise-build-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dump = root.join(ID);
        pack(&dump);
        let out = run(&dump, &root.join("a"));
        let again = run(&dump, &root.join("b"));

        let manifest = Manifest::open(&out).unwrap();
        manifest.verify(&out).unwrap();
        assert_eq!(manifest.counts["artist"], 2);
        assert_eq!(manifest.counts["artist.redirects"], 1);
        // Tantivy names its files at random: the indexes are checked below.
        for f in manifest
            .files
            .iter()
            .filter(|f| !f.path.starts_with("search/"))
        {
            let (a, b) = (out.join(&f.path), again.join(&f.path));
            assert!(
                std::fs::read(a).unwrap() == std::fs::read(b).unwrap(),
                "{} differs",
                f.path
            );
        }
        assert_eq!(Manifest::open(&again).unwrap().counts, manifest.counts);
        search_indexes(&out);
        let work = root.join("a/work");
        let db = tables::open(&work, "1GB").unwrap();
        let refused = build(&db, ID, &work, &out).unwrap_err();
        assert!(refused.to_string().contains("not empty"), "{refused}");

        let band = doc(&out, "artist", "0a000000-0000-4000-8000-000000000001");
        assert_eq!(band["name"], "The Back\\Slash Band");
        assert_eq!(band["country"], "FD");
        assert_eq!(band["ipis"], json!(["00000000123"]));
        assert_eq!(band["isnis"], json!([]));
        assert_eq!(band["gender"], Value::Null);
        assert_eq!(
            band["life-span"],
            json!({"begin": "1991", "end": null, "ended": false})
        );
        assert_eq!(band["area"]["iso-3166-1-codes"], json!(["FD"]));
        assert_eq!(band["area"]["type"], Value::Null);
        assert!(band["begin-area"].get("iso-3166-1-codes").is_none());

        // Genres only: the tags with a genre's name, voted above zero.
        let polka = json!({"id": "9e000000-0000-4000-8000-000000000001", "name": "polka punk",
                           "disambiguation": "", "count": 3});
        let misc = doc(&out, "artist.misc", "0a000000-0000-4000-8000-000000000001");
        assert_eq!(misc, json!({"genres": [polka]}));
        assert_eq!(manifest.counts["artist.misc"], 1);
        let misc = doc(&out, "release.misc", "7e000000-0000-4000-8000-000000000001");
        assert_eq!(misc["genres"][0]["count"], 2);
        assert_eq!(manifest.counts["recording.misc"], 1);
        assert_eq!(manifest.counts["release-group.misc"], 0);

        // An artist's relationships to artists and urls only, by target
        // type, then relationship type name.
        let rels = doc(&out, "artist.rels", "0a000000-0000-4000-8000-000000000001");
        let rels = rels.as_array().unwrap();
        let summary: Vec<(&str, &str)> = rels
            .iter()
            .map(|r| {
                (
                    r["target-type"].as_str().unwrap(),
                    r["type"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                ("artist", "instrument"),
                ("artist", "member of band"),
                ("url", "official homepage")
            ]
        );
        assert_eq!(
            rels[1],
            json!({"type": "member of band", "type-id": "17000000-0000-4000-8000-000000000001",
                   "direction": "backward", "begin": "1991", "end": "1999", "ended": true,
                   "attributes": [], "attribute-values": {}, "attribute-ids": {},
                   "source-credit": "", "target-credit": "", "target-type": "artist",
                   "artist": {"id": "f1000000-0000-4000-8000-000000000002", "name": "Jane Doe",
                              "sort-name": "Doe, Jane", "disambiguation": "singer", "type": "Person",
                              "type-id": "a7000001-0000-4000-8000-000000000001", "country": null}})
        );
        // A creditable attribute: `attribute-credits`.
        assert_eq!(
            (&rels[0]["attributes"], &rels[0]["attribute-credits"]),
            (&json!(["banjolin"]), &json!({"banjolin": "mandolin-banjo"}))
        );
        assert_eq!(rels[0]["target-credit"], "Jane");
        assert!(rels[1].get("attribute-credits").is_none());
        assert_eq!(
            rels[2]["url"],
            json!({"id": rels[2]["url"]["id"], "resource": "https://example.org/back-slash-band"})
        );
        assert_eq!(rels[2]["target-credit"], "homepage");
        let jane = doc(&out, "artist.rels", "f1000000-0000-4000-8000-000000000002");
        assert_eq!(jane[0]["direction"], "forward");
        assert_eq!(jane[0]["artist"]["name"], "The Back\\Slash Band");

        let release = doc(&out, "release", "7e000000-0000-4000-8000-000000000001");
        assert_eq!(release["date"], "2019");
        assert_eq!(release["country"], Value::Null);
        assert_eq!(release["release-events"][1]["area"]["name"], "Freedonia");
        assert_eq!(release["quality"], "normal");
        assert_eq!(release["cover-art-archive"]["front"], true);
        assert_eq!(release["release-group"]["secondary-types"], json!(["Live"]));
        assert_eq!(release["label-info"][1]["label"], Value::Null);
        let track = &release["media"][0]["tracks"][0];
        assert_eq!(
            track["recording"]["artist-credit"][0]["joinphrase"],
            " feat. "
        );
        assert_eq!(track["recording"]["first-release-date"], "2019");
        assert!(release["media"][0]["id"].is_string());
        assert_eq!(release["artist-credit"][0]["artist"]["country"], "FD");
        assert_eq!(
            release["release-group"]["artist-credit"],
            release["artist-credit"]
        );

        assert_eq!(
            track["recording"]["isrcs"],
            json!(["GBAAA2000001", "USAAA2000002"])
        );
        assert_eq!(
            release["media"][0]["tracks"][1]["recording"]["isrcs"],
            json!([])
        );

        let merged = Redirects::open(&out, "release").unwrap();
        let to = merged.get(&parse_mbid("7f000000-0000-4000-8000-000000000009").unwrap());
        assert_eq!(
            to,
            Some(parse_mbid("7e000000-0000-4000-8000-000000000001").unwrap())
        );
        for (entity, _) in ENTITIES {
            assert_eq!(
                Store::open(&out, entity).unwrap().len() as u64,
                manifest.counts[entity],
                "{entity}"
            );
        }
    }
}
