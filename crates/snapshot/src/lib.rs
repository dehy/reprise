// SPDX-License-Identifier: AGPL-3.0-or-later

//! The snapshot format shared by `reprise-build` and `reprise-server`.

pub mod collation;
pub mod manifest;
pub mod redirects;
pub mod store;

use std::path::{Path, PathBuf};

use sha2::Digest;

/// The file of the relationship types whose ends are not both "few"
/// (cardinality 0): type MBID → `[first end, second end]`.
pub const CARDINALITY: &str = "cardinality.json";

/// An MBID in its 16-byte binary form. Byte order sorts like the text form.
pub type Mbid = [u8; 16];

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("not an MBID: {0}")]
    BadMbid(String),
    #[error("documents must be added in strictly increasing MBID order")]
    Unsorted,
    #[error("{path}: corrupt: {reason}")]
    Corrupt { path: PathBuf, reason: &'static str },
    #[error("{0}: no manifest, the snapshot is incomplete")]
    Incomplete(PathBuf),
    #[error("snapshot format {0} is not supported by this version of Reprise")]
    UnsupportedFormat(String),
}

pub type Result<T> = std::result::Result<T, Error>;

/// Attaches the file's path to an I/O error.
pub(crate) fn io<T>(path: &Path, r: std::io::Result<T>) -> Result<T> {
    r.map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })
}

/// SHA-256 of a file's content, in lowercase hex.
pub fn sha256_file(path: &Path) -> Result<String> {
    let mut file = io(path, std::fs::File::open(path))?;
    let mut hasher = sha2::Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = io(path, std::io::Read::read(&mut file, &mut buf))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Index of the `N`-byte record whose first 16 bytes are `key`, in records
/// sorted by those bytes.
pub(crate) fn search<const N: usize>(records: &[u8], key: &Mbid) -> Option<usize> {
    let (records, _) = records.as_chunks::<N>();
    records.binary_search_by(|r| r[..16].cmp(key)).ok()
}

/// Parses the 36-character text form of an MBID.
pub fn parse_mbid(text: &str) -> Result<Mbid> {
    let bad = || Error::BadMbid(text.to_owned());
    let bytes = text.as_bytes();
    if bytes.len() != 36 || [8, 13, 18, 23].iter().any(|&i| bytes[i] != b'-') {
        return Err(bad());
    }
    let mut hex = bytes.iter().filter(|&&b| b != b'-');
    let mut out = [0u8; 16];
    for byte in &mut out {
        let mut nibble = || {
            hex.next()
                .and_then(|&b| (b as char).to_digit(16))
                .ok_or_else(bad)
        };
        *byte = (nibble()? << 4 | nibble()?) as u8;
    }
    Ok(out)
}

/// The 36-character text form of an MBID, lowercase as MusicBrainz prints it.
pub fn format_mbid(id: &Mbid) -> String {
    let mut out = String::with_capacity(36);
    for (i, byte) in id.iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            out.push('-');
        }
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{format_mbid, parse_mbid};

    #[test]
    fn parses_an_mbid() {
        let id = parse_mbid("89ad4ac3-39f7-470e-963a-56509c546377").unwrap();
        assert_eq!(id[0], 0x89);
        assert_eq!(id[15], 0x77);
        assert_eq!(
            parse_mbid("89AD4AC3-39F7-470E-963A-56509C546377").unwrap(),
            id
        );
        assert_eq!(format_mbid(&id), "89ad4ac3-39f7-470e-963a-56509c546377");
    }

    #[test]
    fn rejects_malformed_mbids() {
        for bad in [
            "",
            "not-an-mbid",
            "89ad4ac339f7470e963a56509c546377",
            "89ad4ac3-39f7-470e-963a-56509c54637g",
            "89ad4ac3-39f7-470e-963a-56509c5463777",
            "89ad4ac3039f7-470e-963a-56509c54637",
        ] {
            assert!(parse_mbid(bad).is_err(), "{bad}");
        }
    }
}
