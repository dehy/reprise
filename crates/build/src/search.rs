// SPDX-License-Identifier: AGPL-3.0-or-later

//! The search indexes: one Tantivy index per searched entity type, with the
//! fields Heron's queries use and each hit's JSON.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::Path;

use anyhow::{Context, Result};
use reprise_snapshot::search::{self, SEARCHED};
use std::collections::BTreeMap;

use serde_json::Value;
use serde_json::value::RawValue;
use tantivy::indexer::NoMergePolicy;
use tantivy::store::{Compressor, ZstdCompressor};
use tantivy::{Index, IndexSettings, TantivyDocument};

const PRELUDE: &str = include_str!("../sql/search-prelude.sql");

fn query(entity: &str) -> &'static str {
    match entity {
        "release" => include_str!("../sql/search-release.sql"),
        _ => include_str!("../sql/search-recording.sql"),
    }
}

/// Indexing memory, split between Tantivy's threads.
const WRITER_MEMORY: usize = 1 << 30;

/// Builds `out/search/<entity>/` for each searched entity type; returns the
/// number of documents of each.
pub fn build(db: &duckdb::Connection, work: &Path, out: &Path) -> Result<Vec<(String, u64)>> {
    db.execute_batch(PRELUDE).context("search prelude")?;
    let mut counts = Vec::new();
    for entity in SEARCHED {
        eprintln!("indexing {entity}");
        let dir = out.join("search").join(entity);
        std::fs::create_dir_all(&dir)?;
        // zstd in 64 KB blocks: half the size of Tantivy's default (LZ4,
        // 16 KB) on recording hits, measured on 1,619 of them.
        let settings = IndexSettings {
            docstore_compression: Compressor::Zstd(ZstdCompressor {
                compression_level: Some(3),
            }),
            docstore_blocksize: 64 * 1024,
            ..IndexSettings::default()
        };
        let index = Index::builder()
            .schema(search::schema(entity))
            .settings(settings)
            .create_in_dir(&dir)?;
        search::register(&index);
        let schema = index.schema();
        let mut writer = index.writer::<TantivyDocument>(WRITER_MEMORY)?;
        // One merge at the end, of every segment: none in the background.
        writer.set_merge_policy(Box::new(NoMergePolicy));
        let mut n = 0;
        for k in "0123456789abcdef".chars() {
            let path = work.join(format!("search-{entity}-{k}.ndjson"));
            let file = path.to_string_lossy().replace('\'', "''");
            db.execute_batch(&format!(
                "COPY (WITH c AS (SELECT * FROM {entity} WHERE starts_with(gid::VARCHAR, '{k}'))\n{q}\n)\n\
                 TO '{file}' (FORMAT json);",
                q = query(entity)
            ))
            .with_context(|| format!("{entity} search rows, chunk {k}"))?;
            for line in BufReader::with_capacity(1 << 20, File::open(&path)?).lines() {
                let line = line?;
                let row: BTreeMap<&str, &RawValue> = serde_json::from_str(&line)?;
                let mut doc = TantivyDocument::new();
                for (name, raw) in row {
                    let field = schema.get_field(if name == "id" { "mbid" } else { name })?;
                    if name == "hit" {
                        // As written, in MusicBrainz's key order; see search-recording.sql.
                        doc.add_text(
                            field,
                            raw.get()
                                .replace(r#""video":"reprise:null""#, r#""video":null"#),
                        );
                        continue;
                    }
                    match serde_json::from_str(raw.get())? {
                        Value::String(s) => doc.add_text(field, &s),
                        Value::Array(values) => values
                            .iter()
                            .filter_map(Value::as_str)
                            .for_each(|s| doc.add_text(field, s)),
                        _ => {}
                    }
                }
                writer.add_document(doc)?;
                n += 1;
            }
            std::fs::remove_file(&path)?;
        }
        writer.commit()?;
        // One segment: a search reads one set of files.
        let segments = index.searchable_segment_ids()?;
        if segments.len() > 1 {
            writer.merge(&segments).wait()?;
        }
        writer.wait_merging_threads()?;
        counts.push((format!("search/{entity}"), n));
    }
    Ok(counts)
}
