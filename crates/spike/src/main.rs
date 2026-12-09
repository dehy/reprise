// SPDX-License-Identifier: AGPL-3.0-or-later

//! M0 spike, thrown away after M0. Measures how big a document store and a
//! search index built from a MusicBrainz dump are, and how fast they answer.
//!
//! reprise-spike store <docs.ndjson> <out.sqlite> [dict]   one {"id","doc"} per line, sorted by id
//! reprise-spike bench <store.sqlite> <lookups>
//! reprise-spike index <recordings.ndjson> <dir>          one {"id","name","artist","releases","isrcs","length"} per line
//! reprise-spike search <dir> <queries>

use std::io::{BufRead, BufReader};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use rand::seq::SliceRandom;
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::value::RawValue;
use tantivy::collector::TopDocs;
use tantivy::query::QueryParser;
use tantivy::schema::{INDEXED, STORED, STRING, Schema, TEXT, Value};
use tantivy::{Index, TantivyDocument, doc};

const DICT_SAMPLES: usize = 100_000;
const DICT_SIZE: usize = 112 * 1024;
const LEVEL: i32 = 3;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| {
        args.get(i)
            .map(String::as_str)
            .context("missing argument, see the module doc")
    };
    match arg(0)? {
        "store" => store(arg(1)?, arg(2)?, arg(3).is_ok_and(|a| a == "dict")),
        "bench" => bench(arg(1)?, arg(2)?.parse()?),
        "index" => index(arg(1)?, arg(2)?),
        "search" => search(arg(1)?, arg(2)?.parse()?),
        other => bail!("unknown command {other}"),
    }
}

#[derive(Deserialize)]
struct Line<'a> {
    id: &'a str,
    #[serde(borrow)]
    doc: &'a RawValue,
}

/// 16-byte MBID from its 36-character text form.
fn mbid(text: &str) -> Result<[u8; 16]> {
    let hex: Vec<u8> = text.bytes().filter(|b| *b != b'-').collect();
    if hex.len() != 32 {
        bail!("not an MBID: {text}");
    }
    let mut out = [0u8; 16];
    for (i, pair) in hex.chunks(2).enumerate() {
        out[i] = u8::from_str_radix(std::str::from_utf8(pair)?, 16)?;
    }
    Ok(out)
}

fn store(input: &str, output: &str, with_dict: bool) -> Result<()> {
    let start = Instant::now();
    let lines = || -> Result<_> {
        Ok(BufReader::with_capacity(1 << 20, std::fs::File::open(input)?).lines())
    };

    let dict = if with_dict {
        let samples: Vec<Vec<u8>> = lines()?
            .take(DICT_SAMPLES)
            .map(|l| -> Result<Vec<u8>> {
                let l = l?;
                Ok(serde_json::from_str::<Line>(&l)?
                    .doc
                    .get()
                    .as_bytes()
                    .to_vec())
            })
            .collect::<Result<_>>()?;
        Some(zstd::dict::from_samples(&samples, DICT_SIZE)?)
    } else {
        None
    };
    let mut compressor = match &dict {
        Some(d) => zstd::bulk::Compressor::with_dictionary(LEVEL, d)?,
        None => zstd::bulk::Compressor::new(LEVEL)?,
    };

    let mut db = Connection::open(output)?;
    db.execute_batch(
        "PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF;
         CREATE TABLE meta (key TEXT PRIMARY KEY, value BLOB) WITHOUT ROWID;
         CREATE TABLE docs (id BLOB PRIMARY KEY, z BLOB NOT NULL) WITHOUT ROWID;",
    )?;
    let tx = db.transaction()?;
    if let Some(d) = &dict {
        tx.execute("INSERT INTO meta VALUES ('dict', ?1)", params![d])?;
    }
    let (mut count, mut raw, mut packed) = (0u64, 0u64, 0u64);
    {
        let mut insert = tx.prepare("INSERT INTO docs VALUES (?1, ?2)")?;
        for l in lines()? {
            let l = l?;
            let line: Line = serde_json::from_str(&l)?;
            let z = compressor.compress(line.doc.get().as_bytes())?;
            insert.execute(params![mbid(line.id)?, z])?;
            count += 1;
            raw += line.doc.get().len() as u64;
            packed += z.len() as u64;
        }
    }
    tx.commit()?;
    db.execute_batch("VACUUM")?;
    let file = std::fs::metadata(output)?.len();
    println!(
        "store {output}: {count} docs, json {} MB, zstd {} MB, sqlite {} MB, {:.1}s",
        raw >> 20,
        packed >> 20,
        file >> 20,
        start.elapsed().as_secs_f64()
    );
    Ok(())
}

fn bench(path: &str, lookups: usize) -> Result<()> {
    let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.execute_batch("PRAGMA mmap_size = 274877906944")?;
    let dict: Option<Vec<u8>> = db
        .query_row("SELECT value FROM meta WHERE key = 'dict'", [], |r| {
            r.get(0)
        })
        .optional()?;
    let mut decompressor = match &dict {
        Some(d) => zstd::bulk::Decompressor::with_dictionary(d)?,
        None => zstd::bulk::Decompressor::new()?,
    };

    // Sample ids with SQLite's own random order, so loading every id is not needed.
    let mut ids: Vec<Vec<u8>> = db
        .prepare("SELECT id FROM docs ORDER BY random() LIMIT ?1")?
        .query_map([lookups as i64], |r| r.get(0))?
        .collect::<Result<_, _>>()?;
    ids.shuffle(&mut rand::rng());

    let mut get = db.prepare("SELECT z FROM docs WHERE id = ?1")?;
    let mut times = Vec::with_capacity(ids.len());
    for id in &ids {
        let start = Instant::now();
        let z: Vec<u8> = get.query_row([id], |r| r.get(0))?;
        let json = decompressor.decompress(&z, 64 << 20)?;
        // Parsing stands in for the work of filtering includes and serialising.
        let _: serde_json::Value = serde_json::from_slice(&json)?;
        times.push(start.elapsed());
    }
    report("lookup", &mut times);
    Ok(())
}

#[derive(Deserialize)]
struct Recording {
    id: String,
    name: String,
    artist: Option<String>,
    releases: Option<Vec<String>>,
    isrcs: Option<Vec<String>>,
    length: Option<u64>,
}

fn index(input: &str, dir: &str) -> Result<()> {
    let start = Instant::now();
    let mut builder = Schema::builder();
    let f_id = builder.add_text_field("rid", STRING | STORED);
    let f_name = builder.add_text_field("recording", TEXT);
    let f_artist = builder.add_text_field("artist", TEXT);
    let f_release = builder.add_text_field("release", TEXT);
    let f_isrc = builder.add_text_field("isrc", STRING);
    let f_dur = builder.add_u64_field("dur", INDEXED);
    std::fs::create_dir_all(dir)?;
    let index = Index::create_in_dir(dir, builder.build())?;
    let mut writer = index.writer(4 << 30)?;
    let mut count = 0u64;
    for l in BufReader::with_capacity(1 << 20, std::fs::File::open(input)?).lines() {
        let r: Recording = serde_json::from_str(&l?)?;
        let mut d = doc!(f_id => r.id, f_name => r.name);
        if let Some(a) = r.artist {
            d.add_text(f_artist, a);
        }
        for rel in r.releases.unwrap_or_default() {
            d.add_text(f_release, rel);
        }
        for isrc in r.isrcs.unwrap_or_default() {
            d.add_text(f_isrc, isrc);
        }
        if let Some(len) = r.length {
            d.add_u64(f_dur, len);
        }
        writer.add_document(d)?;
        count += 1;
    }
    writer.commit()?;
    writer.wait_merging_threads()?;
    println!(
        "index {dir}: {count} recordings, {:.1}s",
        start.elapsed().as_secs_f64()
    );
    Ok(())
}

fn search(dir: &str, queries: usize) -> Result<()> {
    let index = Index::open_in_dir(dir)?;
    let schema = index.schema();
    let field = |n: &str| schema.get_field(n);
    let searcher = index.reader()?.searcher();
    let parser = QueryParser::for_index(
        &index,
        vec![field("recording")?, field("artist")?, field("release")?],
    );

    // Latency only: random combinations of common words, not relevance.
    let words = [
        "love", "night", "remix", "live", "blue", "dance", "heart", "time", "rain", "home",
    ];
    let mut times = Vec::with_capacity(queries);
    let mut rng = rand::rng();
    for _ in 0..queries {
        let mut pick: Vec<&str> = words.to_vec();
        pick.shuffle(&mut rng);
        let q = format!("recording:({} {}) AND artist:{}", pick[0], pick[1], pick[2]);
        let start = Instant::now();
        let query = parser.parse_query(&q)?;
        let top = searcher.search(&query, &TopDocs::with_limit(25).order_by_score())?;
        for (_, addr) in top {
            let d: TantivyDocument = searcher.doc(addr)?;
            let _ = d.get_first(field("rid")?).and_then(|v| v.as_str());
        }
        times.push(start.elapsed());
    }
    report("search", &mut times);
    Ok(())
}

fn report(what: &str, times: &mut [Duration]) {
    times.sort();
    let at = |p: f64| times[((times.len() as f64 * p) as usize).min(times.len() - 1)];
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let mem: Vec<&str> = status
        .lines()
        .filter(|l| l.starts_with("VmHWM") || l.starts_with("VmRSS"))
        .collect();
    println!(
        "{what}: n={} p50={:?} p99={:?} max={:?} {}",
        times.len(),
        at(0.5),
        at(0.99),
        at(1.0),
        mem.join(" ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    );
}

#[cfg(test)]
mod tests {
    use super::mbid;

    #[test]
    fn parses_an_mbid() {
        let id = mbid("89ad4ac3-39f7-470e-963a-56509c546377").unwrap();
        assert_eq!(id[0], 0x89);
        assert_eq!(id[15], 0x77);
        assert!(mbid("not-an-mbid").is_err());
    }
}
