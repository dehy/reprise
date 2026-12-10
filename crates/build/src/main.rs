// SPDX-License-Identifier: AGPL-3.0-or-later

//! `reprise-build`: MusicBrainz dump → Reprise snapshot.

mod documents;
mod dump;
mod search;
mod tables;
mod upload;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Download a full dump and verify its signature and checksums.
    Fetch {
        /// Dump id, like 20261205-002220, or "latest".
        #[arg(long, default_value = "latest")]
        dump: String,
        /// Directory for downloads; each dump goes in its own subdirectory.
        #[arg(long)]
        dir: PathBuf,
    },
    /// Build a snapshot from a fetched dump.
    Build {
        /// The verified dump, as `fetch` left it: <dir>/<dump-id>.
        #[arg(long)]
        dump: PathBuf,
        /// Scratch space: unpacked tables, the DuckDB database, documents.
        #[arg(long)]
        work: PathBuf,
        /// Where to write the snapshot.
        #[arg(long)]
        out: PathBuf,
        /// DuckDB memory limit, like 24GB.
        #[arg(long, default_value = "24GB")]
        memory: String,
    },
    /// Publish a finished snapshot to <to>/<dump-id>/, the manifest last.
    Upload {
        /// The snapshot directory.
        #[arg(long)]
        dir: PathBuf,
        /// s3://bucket/prefix (credentials from AWS_* variables) or file:///dir.
        #[arg(long)]
        to: String,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Fetch { dump, dir } => {
            let client = dump::client()?;
            let id = match dump.as_str() {
                "latest" => dump::latest(&client).await?,
                id => id.to_owned(),
            };
            let dir = dump::fetch(&client, &id, &dir).await?;
            println!("dump {id} verified in {}", dir.display());
        }
        Command::Build {
            dump,
            work,
            out,
            memory,
        } => {
            let name = dump
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            let id = dump::check_id(name)?;
            tables::extract(&dump, &work)?;
            let db = tables::open(&work, &memory)?;
            tables::load(&db, &work)?;
            // The unpacked tables are in the database now: free their disk.
            std::fs::remove_dir_all(work.join("mbdump"))?;
            documents::build(&db, id, &work, &out)?;
            println!("snapshot {id} built in {}", out.display());
        }
        Command::Upload { dir, to } => {
            println!("published {}", upload::upload(&dir, &to).await?);
        }
    }
    Ok(())
}
