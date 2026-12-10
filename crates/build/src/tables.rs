// SPDX-License-Identifier: AGPL-3.0-or-later

//! The dump tables a snapshot is built from, and loading them into DuckDB.
//!
//! The dump's table files are PostgreSQL `COPY` text without a header, so the
//! columns are listed here, in the dump's order, from the published dump
//! format. A file whose column count differs, or a dump with another
//! `SCHEMA_SEQUENCE`, stops the build.

use std::io::BufRead;
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail, ensure};

/// The dump schema these column lists describe.
pub const SCHEMA_SEQUENCE: u32 = 31;

/// `archive table columns…`, one table per line. A column is `name` (text) or
/// `name:type` with `i` integer, `s` smallint, `l` bigint, `b` boolean, `u` uuid.
const TABLES: &str = "
core area id:i gid:u name type:i edits_pending:i last_updated begin_date_year:s begin_date_month:s begin_date_day:s end_date_year:s end_date_month:s end_date_day:s ended:b comment
core area_type id:i name parent:i child_order:i description gid:u
core area_gid_redirect gid:u new_id:i created
core iso_3166_1 area:i code
core iso_3166_2 area:i code
core iso_3166_3 area:i code
core artist id:i gid:u name sort_name begin_date_year:s begin_date_month:s begin_date_day:s end_date_year:s end_date_month:s end_date_day:s type:i area:i gender:i comment edits_pending:i last_updated ended:b begin_area:i end_area:i
core artist_type id:i name parent:i child_order:i description gid:u
core artist_ipi artist:i ipi edits_pending:i created
core artist_isni artist:i isni edits_pending:i created
core artist_gid_redirect gid:u new_id:i created
core gender id:i name parent:i child_order:i description gid:u
core artist_credit id:i name artist_count:s ref_count:i created edits_pending:i gid:u
core artist_credit_name artist_credit:i position:s artist:i name join_phrase
core event id:i gid:u name begin_date_year:s begin_date_month:s begin_date_day:s end_date_year:s end_date_month:s end_date_day:s time type:i cancelled:b setlist comment edits_pending:i last_updated ended:b
core event_type id:i name parent:i child_order:i description gid:u
core event_gid_redirect gid:u new_id:i created
core genre id:i gid:u name comment edits_pending:i last_updated
core instrument id:i gid:u name type:i edits_pending:i last_updated comment description
core instrument_type id:i name parent:i child_order:i description gid:u
core instrument_gid_redirect gid:u new_id:i created
core label id:i gid:u name begin_date_year:s begin_date_month:s begin_date_day:s end_date_year:s end_date_month:s end_date_day:s label_code:i type:i area:i comment edits_pending:i last_updated ended:b
core label_type id:i name parent:i child_order:i description gid:u
core label_ipi label:i ipi edits_pending:i created
core label_isni label:i isni edits_pending:i created
core label_gid_redirect gid:u new_id:i created
core place id:i gid:u name type:i address area:i coordinates comment edits_pending:i last_updated begin_date_year:s begin_date_month:s begin_date_day:s end_date_year:s end_date_month:s end_date_day:s ended:b
core place_type id:i name parent:i child_order:i description gid:u
core place_gid_redirect gid:u new_id:i created
core recording id:i gid:u name artist_credit:i length:i comment edits_pending:i last_updated video:b
core recording_gid_redirect gid:u new_id:i created
core release id:i gid:u name artist_credit:i release_group:i status:i packaging:i language:i script:i barcode comment edits_pending:i quality:s last_updated
core release_status id:i name parent:i child_order:i description gid:u
core release_packaging id:i name parent:i child_order:i description gid:u
core release_country release:i country:i date_year:s date_month:s date_day:s
core release_unknown_country release:i date_year:s date_month:s date_day:s
core release_label id:i release:i label:i catalog_number last_updated
core release_gid_redirect gid:u new_id:i created
core language id:i iso_code_2t iso_code_2b iso_code_1 name frequency:s iso_code_3
core script id:i iso_code iso_number name frequency:s
core medium id:i release:i position:i format:i name edits_pending:i last_updated track_count:i gid:u
core medium_format id:i name parent:i child_order:i year:s has_discids:b description gid:u
core track id:i gid:u recording:i medium:i position:i number name artist_credit:i length:i edits_pending:i last_updated is_data_track:b
core release_group id:i gid:u name artist_credit:i type:i comment edits_pending:i last_updated
core release_group_primary_type id:i name parent:i child_order:i description gid:u
core release_group_secondary_type id:i name parent:i child_order:i description gid:u
core release_group_secondary_type_join release_group:i secondary_type:i created
core release_group_gid_redirect gid:u new_id:i created
core series id:i gid:u name comment type:i ordering_type:i edits_pending:i last_updated
core series_type id:i name entity_type parent:i child_order:i description gid:u
core series_gid_redirect gid:u new_id:i created
core work id:i gid:u name type:i comment edits_pending:i last_updated
core work_type id:i name parent:i child_order:i description gid:u
core work_language work:i language:i edits_pending:i created
core iswc id:i work:i iswc edits_pending:i created
core work_attribute id:i work:i work_attribute_type:i work_attribute_type_allowed_value:i work_attribute_text
core work_attribute_type id:i name comment free_text:b parent:i child_order:i description gid:u
core work_attribute_type_allowed_value id:i work_attribute_type:i value parent:i child_order:i description gid:u
core work_gid_redirect gid:u new_id:i created
core url id:i gid:u url edits_pending:i last_updated
core url_gid_redirect gid:u new_id:i created
derived release_meta id:i date_added info_url amazon_asin cover_art_presence
derived release_group_meta id:i release_count:i first_release_date_year:s first_release_date_month:s first_release_date_day:s rating:s rating_count:i
caa cover_art_archive.cover_art id:l release:i comment edit:i ordering:i date_uploaded edits_pending:i mime_type filesize:i thumb_250_filesize:i thumb_500_filesize:i thumb_1200_filesize:i
caa cover_art_archive.cover_art_type id:l type_id:i
caa cover_art_archive.art_type id:i name parent:i child_order:i description gid:u
";

/// Entity types with aliases, annotations and tags: all but genre (a genre
/// lookup ignores `inc=`) and url.
pub const ANNOTATED: [&str; 11] = [
    "area",
    "artist",
    "event",
    "instrument",
    "label",
    "place",
    "recording",
    "release",
    "release_group",
    "series",
    "work",
];

/// Entity types relationships can link, as their tables are named: a pair of
/// them `a` ≤ `b` has its relationships in `l_a_b`.
pub const RELATABLE: [&str; 13] = [
    "area",
    "artist",
    "event",
    "genre",
    "instrument",
    "label",
    "place",
    "recording",
    "release",
    "release_group",
    "series",
    "url",
    "work",
];

/// Entity types with ratings, besides release groups (`release_group_meta`).
pub const RATED: [&str; 6] = ["artist", "event", "label", "place", "recording", "work"];

/// The tables that have the same layout for each entity type, and the
/// relationship tables, in the format of `TABLES`.
fn per_entity() -> String {
    let mut spec = String::from(
        "derived annotation id:i editor:i text changelog created\nderived tag id:i name ref_count:i\n",
    );
    for e in ANNOTATED {
        spec += &format!(
            "core {e}_alias id:i {e}:i name locale edits_pending:i last_updated type:i sort_name \
             begin_date_year:s begin_date_month:s begin_date_day:s end_date_year:s end_date_month:s \
             end_date_day:s primary_for_locale:b ended:b\n\
             core {e}_alias_type id:i name parent:i child_order:i description gid:u\n\
             derived {e}_annotation {e}:i annotation:i\n\
             derived {e}_tag {e}:i tag:i count:i last_updated\n"
        );
    }
    for e in RATED {
        let extra = if e == "event" {
            " event_art_presence"
        } else {
            ""
        };
        spec += &format!("derived {e}_meta id:i rating:s rating_count:i{extra}\n");
    }
    spec += "core link id:i link_type:i begin_date_year:s begin_date_month:s begin_date_day:s \
             end_date_year:s end_date_month:s end_date_day:s attribute_count:i created ended:b\n\
             core link_type id:i parent:i child_order:i gid:u entity_type0 entity_type1 name description \
             link_phrase reverse_link_phrase long_link_phrase last_updated is_deprecated:b has_dates:b \
             entity0_cardinality:s entity1_cardinality:s\n\
             core link_attribute_type id:i parent:i root:i child_order:i gid:u name description last_updated\n\
             core link_attribute link:i attribute_type:i created\n\
             core link_attribute_credit link:i attribute_type:i credited_as\n\
             core link_creditable_attribute_type attribute_type:i\n\
             core link_attribute_text_value link:i attribute_type:i text_value\n";
    for (i, a) in RELATABLE.iter().enumerate() {
        for b in &RELATABLE[i..] {
            spec += &format!(
                "core l_{a}_{b} id:i link:i entity0:i entity1:i edits_pending:i last_updated \
                 link_order:i entity0_credit entity1_credit\n"
            );
        }
    }
    spec
}

pub struct Table {
    pub archive: String,
    /// The file name in the dump, like `cover_art_archive.cover_art`.
    pub file: String,
    pub columns: Vec<(String, &'static str)>,
}

impl Table {
    /// The DuckDB table: the file name without its PostgreSQL schema.
    pub fn name(&self) -> &str {
        self.file.rsplit('.').next().unwrap_or(&self.file)
    }
}

pub fn tables() -> Vec<Table> {
    format!("{TABLES}{}", per_entity())
        .lines()
        .filter(|l| !l.is_empty())
        .map(|line| {
            let mut words = line.split(' ');
            let archive = words.next().unwrap_or_default().to_owned();
            let file = words.next().unwrap_or_default().to_owned();
            let columns = words
                .map(|c| {
                    let (name, ty) = c.split_once(':').unwrap_or((c, ""));
                    let ty = match ty {
                        "i" => "INTEGER",
                        "s" => "SMALLINT",
                        "l" => "BIGINT",
                        "b" => "BOOLEAN",
                        "u" => "UUID",
                        _ => "VARCHAR",
                    };
                    (name.to_owned(), ty)
                })
                .collect();
            Table {
                archive,
                file,
                columns,
            }
        })
        .collect()
}

/// The archive holding each group of tables.
pub fn archive_file(archive: &str) -> &'static str {
    match archive {
        "derived" => "mbdump-derived.tar.bz2",
        "caa" => "mbdump-cover-art-archive.tar.bz2",
        _ => "mbdump.tar.bz2",
    }
}

/// Unpacks the needed tables (and `SCHEMA_SEQUENCE`) from the verified
/// archives in `dump` into `out/mbdump/`, with `lbzip2` when installed.
/// The dump leaves empty tables out: a missing link table is written empty.
pub fn extract(dump: &Path, out: &Path) -> Result<()> {
    std::fs::create_dir_all(out)?;
    let tables = tables();
    let parallel = Command::new("lbzip2").arg("--version").output().is_ok();
    // GNU tar matches patterns only with --wildcards; bsdtar always does and refuses the flag.
    let version = Command::new("tar")
        .arg("--version")
        .output()
        .context("running tar")?;
    let gnu = String::from_utf8_lossy(&version.stdout).contains("GNU tar");
    for archive in ["core", "derived", "caa"] {
        let mut members: Vec<String> = tables
            .iter()
            .filter(|t| t.archive == archive && !t.file.starts_with("l_"))
            .map(|t| format!("mbdump/{}", t.file))
            .collect();
        if archive == "core" {
            members.push("SCHEMA_SEQUENCE".into());
            members.push("mbdump/l_*".into());
        }
        let file = archive_file(archive);
        eprintln!("unpacking {} tables from {file}", members.len());
        let mut tar = Command::new("tar");
        if parallel {
            tar.args(["-I", "lbzip2"]);
        } else {
            tar.arg("-j");
        }
        if gnu {
            tar.arg("--wildcards");
        }
        let status = tar
            .arg("-xf")
            .arg(dump.join(file))
            .arg("-C")
            .arg(out)
            .args(&members)
            .status()
            .context("running tar")?;
        ensure!(status.success(), "tar could not unpack {file}");
    }
    for t in tables.iter().filter(|t| t.file.starts_with("l_")) {
        let path = out.join("mbdump").join(&t.file);
        if !path.exists() {
            std::fs::File::create(path)?;
        }
    }
    let found = std::fs::read_to_string(out.join("SCHEMA_SEQUENCE"))?;
    ensure!(
        found.trim() == SCHEMA_SEQUENCE.to_string(),
        "the dump has schema {}, this builder knows schema {SCHEMA_SEQUENCE}",
        found.trim()
    );
    Ok(())
}

/// Opens the build database in `work`, spilling to `work/tmp` past `memory`.
pub fn open(work: &Path, memory: &str) -> Result<duckdb::Connection> {
    let db = duckdb::Connection::open(work.join("build.duckdb"))?;
    let tmp = work.join("tmp").to_string_lossy().replace('\'', "''");
    let memory = memory.replace('\'', "''");
    db.execute_batch(&format!(
        "SET memory_limit = '{memory}'; SET temp_directory = '{tmp}'; SET preserve_insertion_order = false;"
    ))?;
    Ok(db)
}

/// Loads every table from `dir/mbdump/` into `db`, checking each file's
/// column count first.
pub fn load(db: &duckdb::Connection, dir: &Path) -> Result<()> {
    // PostgreSQL COPY text escapes backslash, newline, tab and carriage return.
    db.execute_batch(
        r"CREATE OR REPLACE MACRO pg(x) AS CASE WHEN contains(x, '\') THEN
            replace(replace(replace(replace(replace(x, '\\', chr(1)), '\n', chr(10)),
              '\t', chr(9)), '\r', chr(13)), chr(1), '\')
          ELSE x END;",
    )?;
    for t in tables() {
        let path = dir.join("mbdump").join(&t.file);
        check_columns(&path, t.columns.len())?;
        let spec: Vec<String> = t
            .columns
            .iter()
            .map(|(c, ty)| format!("'{c}': '{ty}'"))
            .collect();
        let select: Vec<String> = t
            .columns
            .iter()
            .map(|(c, ty)| match *ty {
                "VARCHAR" => format!("pg(\"{c}\") AS \"{c}\""),
                _ => format!("\"{c}\""),
            })
            .collect();
        let path_sql = path.to_string_lossy().replace('\'', "''");
        db.execute_batch(&format!(
            "CREATE OR REPLACE TABLE \"{}\" AS SELECT {} FROM read_csv('{path_sql}', delim = '\t', \
             header = false, quote = '', escape = '', nullstr = '\\N', auto_detect = false, \
             columns = {{{}}});",
            t.name(),
            select.join(", "),
            spec.join(", ")
        ))
        .with_context(|| format!("loading {}", t.file))?;
    }
    Ok(())
}

fn check_columns(path: &Path, want: usize) -> Result<()> {
    let file = std::fs::File::open(path).with_context(|| path.display().to_string())?;
    let mut first = String::new();
    std::io::BufReader::new(file).read_line(&mut first)?;
    let first = first.trim_end_matches('\n');
    if !first.is_empty() && first.split('\t').count() != want {
        bail!(
            "{}: {} columns, this builder expects {want}: the dump format changed",
            path.display(),
            first.split('\t').count()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_table_is_well_formed() {
        let tables = tables();
        assert_eq!(tables.len(), 216);
        for t in &tables {
            assert!(
                ["core", "derived", "caa"].contains(&t.archive.as_str()),
                "{}",
                t.file
            );
            assert!(!t.columns.is_empty(), "{}", t.file);
        }
    }

    #[test]
    fn checks_the_column_count() {
        let dir = std::env::temp_dir().join(format!("reprise-tables-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("t");
        std::fs::write(&file, "1\ta\\tb\t\\N\n").unwrap();
        check_columns(&file, 3).unwrap();
        assert!(check_columns(&file, 4).is_err());
    }
}
