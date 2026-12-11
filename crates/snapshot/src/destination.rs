// SPDX-License-Identifier: AGPL-3.0-or-later

//! Where snapshots are published and pulled from: `s3://bucket/prefix` or
//! `file:///dir`, each snapshot under `<destination>/<dump-id>/`.

use anyhow::{Context, Result};
use object_store::ObjectStore;
use object_store::local::LocalFileSystem;
use object_store::path::Path as Key;
use url::Url;

/// The store for `s3://bucket/prefix` (credentials from the `AWS_*`
/// environment variables) or `file:///dir`, and the prefix inside it.
pub fn store(dest: &str) -> Result<(Box<dyn ObjectStore>, Key)> {
    let url = Url::parse(dest).with_context(|| format!("not a URL: {dest}"))?;
    if url.scheme() == "file" {
        // `file://data/x` would quietly mean `/x`: the host part is ignored.
        anyhow::ensure!(
            url.host().is_none(),
            "write file:///absolute/path, not {dest}"
        );
        // Synced like the builder's own writes: the manifest must not reach
        // the disk before the files it lists.
        let store = LocalFileSystem::new().with_fsync(true);
        let prefix = Key::from_url_path(url.path())?;
        return Ok((Box::new(store), prefix));
    }
    // Anything else (`memory://` above all) would report success and keep nothing.
    anyhow::ensure!(
        url.scheme() == "s3",
        "the destination is s3://… or file:///…, not {dest}"
    );
    let aws = std::env::vars().filter(|(k, _)| k.starts_with("AWS_"));
    Ok(object_store::parse_url_opts(&url, aws)?)
}

/// A dump id looks like `20261205-002220`. Anything else is refused before it
/// becomes part of a URL or a path.
pub fn is_dump_id(id: &str) -> bool {
    let b = id.as_bytes();
    b.len() == 15
        && b[8] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 8 || c.is_ascii_digit())
}
