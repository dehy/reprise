// SPDX-License-Identifier: AGPL-3.0-or-later

//! `reprise-build`: MusicBrainz dump → Reprise snapshot.

mod dump;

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
    }
    Ok(())
}
