// SPDX-License-Identifier: AGPL-3.0-or-later

//! The search indexes: one Tantivy index per searched entity type, in
//! `search/<entity>/`, holding the fields Heron's queries use and each hit's
//! JSON, as MusicBrainz's search server stores it.

use std::path::Path;

use tantivy::schema::{
    Field, IndexRecordOption, STORED, STRING, Schema, TextFieldIndexing, TextOptions,
};
use tantivy::tokenizer::{
    AsciiFoldingFilter, LowerCaser, RawTokenizer, SimpleTokenizer, TextAnalyzer,
};
use tantivy::{Index, TantivyError};

/// The searched entity types.
pub const SEARCHED: [&str; 2] = ["release", "recording"];

/// Text: words of letters and digits, lowercased, accents folded.
pub const TEXT: &str = "mb_text";
/// Keywords (`status`, `primarytype`): the whole value, lowercased.
pub const KEYWORD: &str = "mb_keyword";

/// The fields of an entity type's index and how each is analysed.
pub fn fields(entity: &str) -> &'static [(&'static str, &'static str)] {
    match entity {
        "release" => &[("release", TEXT), ("artist", TEXT)],
        _ => &[
            ("recording", TEXT),
            ("artist", TEXT),
            ("release", TEXT),
            ("comment", TEXT),
            ("status", KEYWORD),
            ("primarytype", KEYWORD),
            ("rgid", "raw"),
            ("reid", "raw"),
        ],
    }
}

/// The index's schema: `mbid` and `hit` stored, the query fields indexed.
pub fn schema(entity: &str) -> Schema {
    let mut s = Schema::builder();
    s.add_text_field("mbid", STRING | STORED);
    s.add_text_field("hit", STORED);
    for (name, analyzer) in fields(entity) {
        let options = match *analyzer {
            "raw" => STRING,
            a => TextOptions::default().set_indexing_options(
                TextFieldIndexing::default()
                    .set_tokenizer(a)
                    .set_index_option(IndexRecordOption::WithFreqsAndPositions),
            ),
        };
        s.add_text_field(name, options);
    }
    s.build()
}

/// Registers the analyzers an index of `schema` uses.
pub fn register(index: &Index) {
    let t = index.tokenizers();
    t.register(
        TEXT,
        TextAnalyzer::builder(SimpleTokenizer::default())
            .filter(LowerCaser)
            .filter(AsciiFoldingFilter)
            .build(),
    );
    t.register(
        KEYWORD,
        TextAnalyzer::builder(RawTokenizer::default())
            .filter(LowerCaser)
            .build(),
    );
}

/// Opens the index of `entity` in a snapshot directory.
pub fn open(dir: &Path, entity: &str) -> Result<Index, TantivyError> {
    let index = Index::open_in_dir(dir.join("search").join(entity))?;
    register(&index);
    Ok(index)
}

/// A field of `index`'s schema, which [`schema`] defines.
pub fn field(index: &Index, name: &str) -> Result<Field, TantivyError> {
    index.schema().get_field(name)
}
