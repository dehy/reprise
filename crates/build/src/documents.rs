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
use reprise_snapshot::{CARDINALITY, collation, parse_mbid};

use crate::tables;
use serde::Deserialize;
use serde_json::value::RawValue;

const PRELUDE: &str = include_str!("../sql/prelude.sql");
const MISC: &str = include_str!("../sql/misc.sql");
const RELATIONS: &str = include_str!("../sql/relations.sql");
const RELS: &str = include_str!("../sql/rels.sql");
const RATING: &str = ", 'rating': {'votes-count': coalesce(m.rating_count, 0), 'value': CASE \
    WHEN m.rating % 20 = 0 THEN to_json(m.rating // 20) ELSE to_json(m.rating / 20) END}";

/// Every entity type, with its query. Each query selects `id` and `doc` from
/// `c`, the chunk of the entity's table being built.
pub const ENTITIES: [(&str, &str); 13] = [
    ("area", include_str!("../sql/area.sql")),
    ("artist", include_str!("../sql/artist.sql")),
    ("event", include_str!("../sql/event.sql")),
    ("genre", include_str!("../sql/genre.sql")),
    ("instrument", include_str!("../sql/instrument.sql")),
    ("label", include_str!("../sql/label.sql")),
    ("place", include_str!("../sql/place.sql")),
    ("recording", include_str!("../sql/recording.sql")),
    ("release", include_str!("../sql/release.sql")),
    ("release-group", include_str!("../sql/release-group.sql")),
    ("series", include_str!("../sql/series.sql")),
    ("url", include_str!("../sql/url.sql")),
    ("work", include_str!("../sql/work.sql")),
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
        if let Some(query) = misc(entity) {
            let name = format!("{entity}.misc");
            counts.insert(
                name.clone(),
                documents(db, entity, &name, &query, work, out)?,
            );
        }
        // A genre lookup ignores `inc=`.
        if entity != "genre" {
            let name = format!("{entity}.rels");
            let query = RELS.replace("{t}", &table(entity));
            counts.insert(
                name.clone(),
                documents(db, entity, &name, &query, work, out)?,
            );
        }
    }
    cardinality(db, out)?;
    Manifest::write(out, id, counts)?;
    Ok(())
}

/// Writes the relationship types' cardinalities, which `work-level-rels`
/// needs: a work shows only the relationships its end has few of.
fn cardinality(db: &duckdb::Connection, out: &Path) -> Result<()> {
    let mut stmt = db.prepare(
        "SELECT gid::VARCHAR, entity0_cardinality, entity1_cardinality FROM link_type \
         WHERE entity0_cardinality <> 0 OR entity1_cardinality <> 0",
    )?;
    let types: BTreeMap<String, [i16; 2]> = stmt
        .query_map([], |r| Ok((r.get(0)?, [r.get(1)?, r.get(2)?])))?
        .collect::<Result<_, _>>()?;
    std::fs::write(out.join(CARDINALITY), serde_json::to_vec(&types)?)?;
    Ok(())
}

/// Prepares what the relationship documents are built from: `rel`, every
/// relationship seen from each of its ends; the targets' short forms
/// (`relations.sql`); and `target_key`, their MusicBrainz sort keys.
fn relations(db: &duckdb::Connection, work: &Path) -> Result<()> {
    let mut rel = Vec::new();
    for (i, a) in tables::RELATABLE.iter().enumerate() {
        for b in &tables::RELATABLE[i..] {
            // Between two entities of the same type, MusicBrainz orders by
            // the first end's name, from both ends.
            let (ord0, ord1) = if a == b {
                ("entity0", "entity0")
            } else {
                ("entity1", "entity0")
            };
            let from = format!("FROM l_{a}_{b}");
            if *a != "genre" {
                rel.push(format!(
                    "SELECT '{a}', entity0, '{b}', entity1, {ord0}, link, 'forward', link_order, \
                     entity0_credit, entity1_credit, id {from}"
                ));
            }
            if *b != "genre" {
                rel.push(format!(
                    "SELECT '{b}', entity1, '{a}', entity0, {ord1}, link, 'backward', link_order, \
                     entity1_credit, entity0_credit, id {from}"
                ));
            }
        }
    }
    db.execute_batch(&format!(
        "CREATE OR REPLACE TABLE rel (st VARCHAR, src INTEGER, tt VARCHAR, tgt INTEGER, ord INTEGER, \
         link INTEGER, dir VARCHAR, link_order INTEGER, sc VARCHAR, tc VARCHAR, id INTEGER);\n\
         INSERT INTO rel {};",
        rel.join("\nUNION ALL ")
    ))
    .context("relationships")?;
    db.execute_batch(RELATIONS)
        .context("relationship targets")?;
    // These targets are their lookup documents, with their id.
    for (entity, query) in ENTITIES {
        let t = table(entity);
        let name = match t.as_str() {
            "url" => "url",
            "event" | "genre" | "instrument" | "series" | "work" => "name",
            _ => continue,
        };
        db.execute_batch(&format!(
            "INSERT INTO target SELECT '{t}', e.id, e.{name}, \
               ('{{\"id\":' || to_json(q.id)::VARCHAR || ',' || substr(q.doc::VARCHAR, 2))::JSON \
             FROM (WITH c AS (SELECT * FROM {t} WHERE id IN (SELECT id FROM need WHERE tt = '{t}'))\n\
                   {query}) q \
             JOIN {t} e ON e.gid::VARCHAR = q.id;"
        ))
        .with_context(|| format!("{t} relationship targets"))?;
    }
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

/// The query of an entity type's aliases, annotation, tags, genres and
/// rating (`misc.sql`), for the types that have them.
fn misc(entity: &str) -> Option<String> {
    let t = table(entity);
    if !tables::ANNOTATED.contains(&t.as_str()) {
        return None;
    }
    let rated = t == "release_group" || tables::RATED.contains(&t.as_str());
    let (rating, join, has) = if rated {
        (
            RATING,
            format!("LEFT JOIN {t}_meta m ON m.id = x.id"),
            " OR m.rating_count > 0",
        )
    } else {
        ("", String::new(), "")
    };
    Some(
        MISC.replace("{rating_join}", &join)
            .replace("{rating}", rating)
            .replace("{has_rating}", has)
            .replace("{t}", &t),
    )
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
        for f in &manifest.files {
            let (a, b) = (out.join(&f.path), again.join(&f.path));
            assert!(
                std::fs::read(a).unwrap() == std::fs::read(b).unwrap(),
                "{} differs",
                f.path
            );
        }
        assert_eq!(Manifest::open(&again).unwrap(), manifest);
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

        let misc = doc(&out, "artist.misc", "0a000000-0000-4000-8000-000000000001");
        assert_eq!(manifest.counts["artist.misc"], 2);
        // The same name twice: the one with a locale first, as MusicBrainz loads them.
        assert_eq!(
            (
                &misc["aliases"][0]["locale"],
                &misc["aliases"][0]["primary"]
            ),
            (&json!("en"), &json!(true))
        );
        assert_eq!(misc["aliases"][1]["name"], "Backslash Band");
        assert_eq!(misc["aliases"][1]["primary"], Value::Null);
        assert_eq!(misc["aliases"][1]["type"], "Search hint");
        assert_eq!(misc["aliases"][2]["name"], "Die Back\\Slash Band");
        assert_eq!(
            (&misc["aliases"][2]["primary"], &misc["aliases"][2]["begin"]),
            (&json!(true), &json!("1995"))
        );
        assert_eq!(misc["annotation"], "Second version.\nTwo lines.");
        assert_eq!(
            misc["tags"],
            json!([{"name": "polka punk", "count": 3}, {"name": "seattle", "count": 1}])
        );
        assert_eq!(
            misc["genres"],
            json!([{"id": "9e000000-0000-4000-8000-000000000001", "name": "polka punk",
                    "disambiguation": "", "count": 3}])
        );
        assert_eq!(misc["rating"], json!({"votes-count": 48, "value": 4.55}));
        let jane = doc(&out, "artist.misc", "f1000000-0000-4000-8000-000000000002");
        assert_eq!(jane["annotation"], "");
        assert_eq!(jane["tags"], json!([{"name": "zydeco", "count": 1}]));
        assert_eq!(jane["genres"], json!([]));
        assert_eq!(jane["rating"], json!({"votes-count": 0, "value": null}));
        let song = doc(&out, "work.misc", "3a000000-0000-4000-8000-000000000001");
        assert_eq!(song["rating"]["value"].to_string(), "5");
        assert_eq!(song["annotation"], Value::Null);
        assert_eq!(manifest.counts["release.misc"], 0);

        let rels = doc(&out, "artist.rels", "0a000000-0000-4000-8000-000000000001");
        let rels = rels.as_array().unwrap();
        let summary: Vec<(&str, &str)> = rels
            .iter()
            .map(|r| {
                let tt = r["target-type"].as_str().unwrap();
                let t = &r[tt];
                (
                    tt,
                    t["name"]
                        .as_str()
                        .or(t["title"].as_str())
                        .or(t["resource"].as_str())
                        .unwrap(),
                )
            })
            .collect();
        // By target type, then dated before undated, then by name.
        assert_eq!(
            summary,
            [
                ("artist", "Jane Doe"),
                ("recording", "Song Two"),
                ("recording", "Song One"),
                ("recording", "Song Two"),
                ("url", "https://example.org/back-slash-band"),
                ("work", "Song One"),
            ]
        );
        assert_eq!(
            rels[0],
            json!({"type": "member of band", "type-id": "17000000-0000-4000-8000-000000000001",
                   "direction": "backward", "begin": "1991", "end": "1999", "ended": true,
                   "attributes": [], "attribute-values": {}, "attribute-ids": {},
                   "source-credit": "", "target-credit": "", "target-type": "artist",
                   "artist": {"id": "f1000000-0000-4000-8000-000000000002", "name": "Jane Doe",
                              "sort-name": "Doe, Jane", "disambiguation": "singer", "type": "Person",
                              "type-id": "a7000001-0000-4000-8000-000000000001", "country": null}})
        );
        // A creditable attribute: `attribute-credits`, and the recording's artist credit kept.
        assert_eq!(rels[3]["attributes"], json!(["banjolin"]));
        assert_eq!(
            rels[3]["attribute-ids"],
            json!({"banjolin": "1e000000-0000-4000-8000-000000000001"})
        );
        assert_eq!(
            rels[3]["attribute-credits"],
            json!({"banjolin": "mandolin-banjo"})
        );
        assert_eq!(rels[3]["source-credit"], "Jane");
        assert!(rels[3]["recording"]["artist-credit"].is_array());
        assert!(rels[1].get("attribute-credits").is_none());
        assert_eq!(rels[4]["target-credit"], "homepage");
        assert_eq!(
            rels[5]["work"]["id"],
            "3a000000-0000-4000-8000-000000000001"
        );
        let jane = doc(&out, "artist.rels", "f1000000-0000-4000-8000-000000000002");
        assert_eq!(jane[0]["direction"], "forward");
        assert_eq!(jane[0]["artist"]["name"], "The Back\\Slash Band");
        let rg = doc(
            &out,
            "release-group.rels",
            "6e000000-0000-4000-8000-000000000001",
        );
        assert_eq!(
            (&rg[0]["ordering-key"], &rg[0]["attribute-values"]),
            (&json!(7), &json!({"number": "7"}))
        );
        assert_eq!(rg[0]["series"]["name"], "Freedonian Hits");
        let series = doc(&out, "series.rels", "5a000000-0000-4000-8000-000000000001");
        assert_eq!(series[0]["direction"], "backward");
        assert_eq!(series[0]["release_group"]["title"], "First Album");
        assert_eq!(manifest.counts["release.rels"], 0);
        let cardinality: Value =
            serde_json::from_slice(&std::fs::read(out.join("cardinality.json")).unwrap()).unwrap();
        assert_eq!(
            cardinality,
            json!({"17000000-0000-4000-8000-000000000006": [0, 1]})
        );
        assert!(!manifest.counts.contains_key("genre.rels"));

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

        let song = doc(&out, "recording", "5e000000-0000-4000-8000-000000000001");
        assert_eq!(song["first-release-date"], "2019");
        assert_eq!(song["artist-credit"], track["recording"]["artist-credit"]);
        let demo = doc(&out, "recording", "c5000000-0000-4000-8000-000000000002");
        assert_eq!(demo["first-release-date"], Value::Null);

        let place = doc(&out, "place", "b0000000-0000-4000-8000-000000000001");
        assert_eq!(
            place["coordinates"],
            json!({"latitude": 51.53192, "longitude": -0.17835})
        );
        let event = doc(&out, "event", "e1000000-0000-4000-8000-000000000001");
        assert_eq!(
            (&event["time"], &event["setlist"]),
            (&json!("20:00"), &json!(""))
        );
        let area = doc(&out, "area", "a2000000-0000-4000-8000-000000000002");
        assert_eq!(area["iso-3166-2-codes"], json!(["FD-FV"]));
        assert!(area.get("iso-3166-1-codes").is_none());
        let work = doc(&out, "work", "3a000000-0000-4000-8000-000000000001");
        assert_eq!(work["language"], "eng");
        assert_eq!(
            work["attributes"][1]["value-id"],
            "3c000001-0000-4000-8000-000000000001"
        );
        assert!(work["attributes"][0].get("value-id").is_none());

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
