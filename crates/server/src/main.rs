// SPDX-License-Identifier: AGPL-3.0-or-later

//! `reprise-server`: serves a snapshot over the MusicBrainz `/ws/2` API.

mod api;
mod inc;
mod query;
mod search;
mod snapshot;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use clap::Parser;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// A snapshot directory, as `reprise-build build` wrote it.
    #[arg(long)]
    snapshot: PathBuf,
    #[arg(long, default_value = "127.0.0.1:8080")]
    listen: SocketAddr,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let snapshot = Arc::new(snapshot::Snapshot::open(&cli.snapshot)?);
    let listener = tokio::net::TcpListener::bind(cli.listen).await?;
    eprintln!(
        "serving dump {} on {}",
        snapshot.dump,
        listener.local_addr()?
    );
    axum::serve(listener, api::router(snapshot)).await?;
    Ok(())
}
