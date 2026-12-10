// SPDX-License-Identifier: AGPL-3.0-or-later

//! Release and recording searches over the snapshot's Tantivy indexes, with
//! MusicBrainz's answer shape and its scores: `trunc(100 × score / best)`.

use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Result, anyhow};
use reprise_snapshot::search::{self, KEYWORD};
use tantivy::collector::{Count, TopDocs};
use tantivy::query::{BooleanQuery, EmptyQuery, Occur, PhraseQuery, Query as TQuery, TermQuery};
use tantivy::schema::{IndexRecordOption, Value as _};
use tantivy::{Index, IndexReader, TantivyDocument, Term};

use crate::query::{Query, Value};

pub struct Searcher {
    entity: &'static str,
    index: Index,
    reader: IndexReader,
}

impl Searcher {
    pub fn open(dir: &std::path::Path, entity: &'static str) -> Result<Self> {
        let index = search::open(dir, entity)?;
        let reader = index.reader()?;
        Ok(Self {
            entity,
            index,
            reader,
        })
    }

    /// The answer to `query`, or `None` when it uses a field the index does
    /// not have.
    pub fn search(
        &self,
        entity: &str,
        query: &Query,
        limit: usize,
        offset: usize,
    ) -> Result<Option<Vec<u8>>> {
        let Some(q) = self.build(query)? else {
            return Ok(None);
        };
        let searcher = self.reader.searcher();
        // From the first hit, whose score is the best one.
        let (top, count) = searcher.search(
            &q,
            &(TopDocs::with_limit(offset + limit).order_by_score(), Count),
        )?;
        let best = top.first().map_or(0.0, |(s, _)| *s);
        let (hit, mbid) = (
            search::field(&self.index, "hit")?,
            search::field(&self.index, "mbid")?,
        );
        let mut out = format!(
            "{{\"created\":\"{}\",\"count\":{count},\"offset\":{offset},\"{entity}s\":[",
            created()
        )
        .into_bytes();
        for (i, (score, address)) in top.into_iter().skip(offset).enumerate() {
            let doc: TantivyDocument = searcher.doc::<TantivyDocument>(address)?;
            let text = doc
                .get_first(hit)
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow!("{entity} {address:?}: no hit"))?;
            let id = doc
                .get_first(mbid)
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            // Hits start with their id; the score follows it, as on MusicBrainz.
            let prefix = format!("{{\"id\":\"{id}\"");
            let rest = text
                .strip_prefix(&prefix)
                .ok_or_else(|| anyhow!("{entity} {id}: hit without its id first"))?;
            if i > 0 {
                out.push(b',');
            }
            let score = if best > 0.0 {
                (score / best * 100.0) as u32
            } else {
                0
            };
            out.extend_from_slice(format!("{prefix},\"score\":{score}").as_bytes());
            out.extend_from_slice(rest.as_bytes());
        }
        out.extend_from_slice(b"]}");
        Ok(Some(out))
    }

    fn build(&self, query: &Query) -> Result<Option<Box<dyn TQuery>>> {
        Ok(match query {
            Query::Field(name, value) => {
                // Only the fields Heron queries: the others are not indexed.
                if !search::fields(self.entity).iter().any(|(n, _)| n == name) {
                    return Ok(None);
                }
                let field = search::field(&self.index, name)?;
                Some(self.value(field, value)?)
            }
            Query::And(clauses) => {
                let mut parts = Vec::new();
                for (not, q) in clauses {
                    let Some(q) = self.build(q)? else {
                        return Ok(None);
                    };
                    parts.push((if *not { Occur::MustNot } else { Occur::Must }, q));
                }
                Some(Box::new(BooleanQuery::new(parts)))
            }
            Query::Or(clauses) => {
                let mut parts = Vec::new();
                for q in clauses {
                    let Some(q) = self.build(q)? else {
                        return Ok(None);
                    };
                    parts.push((Occur::Should, q));
                }
                Some(Box::new(BooleanQuery::new(parts)))
            }
        })
    }

    /// A field matching a word, a phrase or any of several words, analysed
    /// like the field's values were.
    fn value(&self, field: tantivy::schema::Field, value: &Value) -> Result<Box<dyn TQuery>> {
        let text = match value {
            Value::Any(values) => {
                let mut parts = Vec::new();
                for v in values {
                    parts.push((Occur::Should, self.value(field, v)?));
                }
                return Ok(Box::new(BooleanQuery::new(parts)));
            }
            Value::Word(t) | Value::Phrase(t) => t,
        };
        let entry = self.index.schema().get_field_entry(field).clone();
        let analyzer = match entry.field_type().get_index_record_option() {
            Some(IndexRecordOption::WithFreqsAndPositions) => {
                self.index.tokenizer_for_field(field)?
            }
            // MBIDs: the whole value, lowercased like the stored ones.
            _ => self
                .index
                .tokenizers()
                .get(KEYWORD)
                .ok_or_else(|| anyhow!("no {KEYWORD}"))?,
        };
        let mut analyzer = analyzer;
        let mut stream = analyzer.token_stream(text);
        let mut terms = Vec::new();
        while let Some(token) = stream.next() {
            terms.push(Term::from_field_text(field, &token.text));
        }
        Ok(match (terms.len(), value) {
            // Nothing to search for, as when a phrase holds punctuation only.
            (0, _) => Box::new(EmptyQuery),
            (1, _) => Box::new(TermQuery::new(
                terms.remove(0),
                IndexRecordOption::WithFreqs,
            )),
            (_, Value::Phrase(_)) => Box::new(PhraseQuery::new(terms)),
            // A word the analyser splits: any of its parts, as Lucene does.
            _ => Box::new(BooleanQuery::new(
                terms
                    .into_iter()
                    .map(|t| {
                        (
                            Occur::Should,
                            Box::new(TermQuery::new(t, IndexRecordOption::WithFreqs))
                                as Box<dyn TQuery>,
                        )
                    })
                    .collect(),
            )),
        })
    }
}

/// The current time as MusicBrainz prints `created`: `2026-12-10T22:52:13.717Z`.
fn created() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let (secs, ms) = (now.as_secs(), now.subsec_millis());
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{ms:03}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}
