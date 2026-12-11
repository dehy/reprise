// SPDX-License-Identifier: AGPL-3.0-or-later

//! `reprise-server`: serves a snapshot over the MusicBrainz `/ws/2` API.

mod api;
mod inc;
mod pull;
mod query;
mod search;
mod snapshot;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use clap::Parser;

#[derive(Parser)]
#[command(version, about)]
struct Cli {
    /// A snapshot directory, as `reprise-build build` wrote it.
    #[arg(long, required_unless_present = "from", conflicts_with = "from")]
    snapshot: Option<PathBuf>,
    /// Where the builder uploads snapshots (`s3://bucket/prefix` or
    /// `file:///dir`): the server pulls the newest, then checks every hour.
    #[arg(long, requires = "data")]
    from: Option<String>,
    /// The directory pulled snapshots are kept in.
    #[arg(long, requires = "from")]
    data: Option<PathBuf>,
    #[arg(long, default_value = "127.0.0.1:8080")]
    listen: SocketAddr,
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    let (dir, follow) = match (cli.snapshot, cli.from, cli.data) {
        (Some(dir), _, _) => (dir, None),
        (None, Some(from), Some(data)) => {
            std::fs::create_dir_all(&data)?;
            let source = pull::Source::new(&from)?;
            // Serve what is on disk at once; pull only when there is nothing.
            let dir = match pull::local(&data)? {
                Some(dir) => dir,
                None => {
                    let id = source
                        .newest()
                        .await?
                        .with_context(|| format!("no snapshot in {from}"))?;
                    eprintln!("pulling dump {id}");
                    source.fetch(&id, &data).await?
                }
            };
            (dir, Some((source, data)))
        }
        _ => unreachable!("clap requires --snapshot, or --from with --data"),
    };
    let live = Arc::new(snapshot::Live::new(Arc::new(snapshot::Snapshot::open(
        &dir,
    )?)));
    if let Some((source, data)) = follow {
        tokio::spawn(pull::follow(source, data, Arc::clone(&live)));
    }
    let listener = tokio::net::TcpListener::bind(cli.listen).await?;
    eprintln!(
        "serving dump {} on {}",
        live.get().dump,
        listener.local_addr()?
    );
    axum::serve(listener, api::router(live)).await?;
    Ok(())
}
