// SPDX-License-Identifier: AGPL-3.0-or-later

//! M0 spike, thrown away after M0. Measures how big a document store and a
//! search index built from a MusicBrainz dump are, and how fast they answer.
//!
//! M1 store experiment, both stores with a zstd dictionary, input sorted by id:
//! reprise-spike sample <docs.ndjson> <n> <ids.txt>        random ids, for every bench
//! reprise-spike store <docs.ndjson> <out.sqlite>          SQLite rowid table, 64 KB pages
//! reprise-spike flat <docs.ndjson> <dir> <name>           reprise-snapshot store
//! reprise-spike ids <dir> <name> <n> <ids.txt>         random ids from a built store's index
//! reprise-spike bench sqlite|flat <path> <ids.txt> <threads>   (flat path: <dir>/<name>)
//! reprise-spike index <recordings.ndjson> <dir>          one {"id","name","artist","releases","isrcs","length"} per line
//! reprise-spike search <dir> <queries>

use std::io::{BufRead, BufReader};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use rand::RngExt;
use rand::seq::SliceRandom;
use reprise_snapshot::parse_mbid as mbid;
use reprise_snapshot::store::{Store, StoreWriter, train_dictionary};
use rusqlite::{Connection, params};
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
        "sample" => sample(arg(1)?, arg(2)?.parse()?, arg(3)?),
        "store" => store(arg(1)?, arg(2)?),
        "flat" => flat(arg(1)?, arg(2)?, arg(3)?),
        "ids" => ids(arg(1)?, arg(2)?, arg(3)?.parse()?, arg(4)?),
        "bench" => bench(arg(1)?, arg(2)?, arg(3)?, arg(4)?.parse()?),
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

fn lines(input: &str) -> Result<std::io::Lines<BufReader<std::fs::File>>> {
    Ok(BufReader::with_capacity(1 << 20, std::fs::File::open(input)?).lines())
}

fn dictionary(input: &str) -> Result<Vec<u8>> {
    let samples: Vec<Vec<u8>> = lines(input)?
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
    Ok(train_dictionary(&samples, DICT_SIZE)?)
}

/// Reservoir sample of `n` ids, written one per line.
fn sample(input: &str, n: usize, output: &str) -> Result<()> {
    let mut rng = rand::rng();
    let mut picked: Vec<String> = Vec::with_capacity(n);
    for (i, l) in lines(input)?.enumerate() {
        let l = l?;
        let id = serde_json::from_str::<Line>(&l)?.id.to_owned();
        if i < n {
            picked.push(id);
        } else {
            let j = rng.random_range(0..=i);
            if j < n {
                picked[j] = id;
            }
        }
    }
    picked.shuffle(&mut rng);
    std::fs::write(output, picked.join("\n"))?;
    Ok(())
}

fn store(input: &str, output: &str) -> Result<()> {
    let start = Instant::now();
    let dict = dictionary(input)?;
    let mut compressor = zstd::bulk::Compressor::with_dictionary(LEVEL, &dict)?;
    let mut db = Connection::open(output)?;
    db.execute_batch(
        "PRAGMA page_size = 65536; PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF;
         PRAGMA cache_size = -1048576;
         CREATE TABLE meta (key TEXT PRIMARY KEY, value BLOB) WITHOUT ROWID;
         CREATE TABLE docs (id BLOB NOT NULL, z BLOB NOT NULL);",
    )?;
    let tx = db.transaction()?;
    tx.execute("INSERT INTO meta VALUES ('dict', ?1)", params![dict])?;
    let (mut count, mut raw, mut packed) = (0u64, 0u64, 0u64);
    {
        let mut insert = tx.prepare("INSERT INTO docs (id, z) VALUES (?1, ?2)")?;
        for l in lines(input)? {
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
    db.execute_batch("CREATE UNIQUE INDEX docs_id ON docs (id)")?;
    drop(db);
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

fn flat(input: &str, dir: &str, name: &str) -> Result<()> {
    let start = Instant::now();
    let dict = dictionary(input)?;
    std::fs::create_dir_all(dir)?;
    let mut w = StoreWriter::create(std::path::Path::new(dir), name, &dict, LEVEL)?;
    for l in lines(input)? {
        let l = l?;
        let line: Line = serde_json::from_str(&l)?;
        w.add(mbid(line.id)?, line.doc.get().as_bytes())?;
    }
    let stats = w.finish()?;
    let size: u64 = ["dict", "docs", "idx"]
        .iter()
        .map(|e| std::fs::metadata(format!("{dir}/{name}.{e}")).map(|m| m.len()))
        .sum::<Result<u64, _>>()?;
    println!(
        "flat {dir}/{name}: {} docs, json {} MB, zstd {} MB, files {} MB, {:.1}s",
        stats.documents,
        stats.raw_bytes >> 20,
        stats.compressed_bytes >> 20,
        size >> 20,
        start.elapsed().as_secs_f64()
    );
    Ok(())
}

type Lookup<'a> = Box<dyn FnMut(&[u8; 16]) -> Result<Vec<u8>> + 'a>;

/// Reads one document per id from `threads` threads, and parses it.
/// `n` random ids read from a store's index, in its text form.
fn ids(dir: &str, name: &str, n: usize, output: &str) -> Result<()> {
    let store = Store::open(std::path::Path::new(dir), name)?;
    let mut rng = rand::rng();
    let lines: Vec<String> = (0..n)
        .map(|_| {
            let h: String = store
                .id_at(rng.random_range(0..store.len()))
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            format!(
                "{}-{}-{}-{}-{}",
                &h[..8],
                &h[8..12],
                &h[12..16],
                &h[16..20],
                &h[20..]
            )
        })
        .collect();
    std::fs::write(output, lines.join("\n"))?;
    Ok(())
}

fn bench(kind: &str, path: &str, ids: &str, threads: usize) -> Result<()> {
    let ids: Vec<[u8; 16]> = std::fs::read_to_string(ids)?
        .lines()
        .map(mbid)
        .collect::<Result<_, _>>()?;
    let flat = match kind {
        "flat" => {
            let (dir, name) = path.rsplit_once('/').context("flat path is <dir>/<name>")?;
            Some(Store::open(std::path::Path::new(dir), name)?)
        }
        "sqlite" => None,
        other => bail!("unknown store {other}"),
    };
    let chunk = ids.len().div_ceil(threads.max(1));
    let start = Instant::now();
    let mut times: Vec<Duration> = std::thread::scope(|s| {
        let handles: Vec<_> = ids
            .chunks(chunk)
            .map(|part| {
                let flat = flat.as_ref();
                s.spawn(move || -> Result<Vec<Duration>> {
                    let mut times = Vec::with_capacity(part.len());
                    let mut lookup: Lookup = match flat {
                        Some(store) => {
                            let mut r = store.reader()?;
                            Box::new(move |id| r.get(id)?.context("missing id"))
                        }
                        None => {
                            let db = Connection::open_with_flags(
                                path,
                                rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                                    | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX,
                            )?;
                            db.execute_batch("PRAGMA mmap_size = 274877906944")?;
                            let dict: Vec<u8> = db.query_row(
                                "SELECT value FROM meta WHERE key = 'dict'",
                                [],
                                |r| r.get(0),
                            )?;
                            let mut d = zstd::bulk::Decompressor::with_dictionary(&dict)?;
                            Box::new(move |id| {
                                let z: Vec<u8> =
                                    db.query_row("SELECT z FROM docs WHERE id = ?1", [id], |r| {
                                        r.get(0)
                                    })?;
                                Ok(d.decompress(&z, 256 << 20)?)
                            })
                        }
                    };
                    for id in part {
                        let t = Instant::now();
                        let json = lookup(id)?;
                        // Parsing stands in for filtering includes and serialising.
                        let _: serde_json::Value = serde_json::from_slice(&json)?;
                        times.push(t.elapsed());
                    }
                    Ok(times)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().map_err(|_| anyhow::anyhow!("thread panicked"))?)
            .collect::<Result<Vec<_>>>()
            .map(|v| v.concat())
    })?;
    let wall = start.elapsed();
    println!(
        "{kind} {threads} threads: {:.0} lookups/s",
        times.len() as f64 / wall.as_secs_f64()
    );
    report("lookup", &mut times);
    // Anonymous memory only: the mapped files are page cache, shared and reclaimable.
    if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
        for line in status
            .lines()
            .filter(|l| l.starts_with("RssAnon") || l.starts_with("RssFile"))
        {
            println!("{line}");
        }
    }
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
        .filter(|l| {
            ["VmHWM", "VmRSS", "RssAnon", "RssFile"]
                .iter()
                .any(|k| l.starts_with(k))
        })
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
