// SPDX-License-Identifier: AGPL-3.0-or-later

//! Redirects: an MBID merged into another entity → that entity's MBID.
//!
//! `<name>.redirects`: one 32-byte record per merged MBID, sorted by it: the
//! old MBID, then the current one. MusicBrainz points every redirect at the
//! surviving entity, so there are no chains to follow.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use memmap2::Mmap;

use crate::{Error, Mbid, Result, io};

const RECORD: usize = 32;

fn path(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.redirects"))
}

pub struct RedirectWriter {
    path: PathBuf,
    file: BufWriter<File>,
    last: Option<Mbid>,
    count: u64,
}

impl RedirectWriter {
    pub fn create(dir: &Path, name: &str) -> Result<Self> {
        let path = path(dir, name);
        let file = BufWriter::new(io(&path, File::create(&path))?);
        Ok(Self {
            path,
            file,
            last: None,
            count: 0,
        })
    }

    /// Adds a redirect. Old MBIDs must come in strictly increasing order.
    pub fn add(&mut self, from: Mbid, to: Mbid) -> Result<()> {
        if self.last.is_some_and(|last| from <= last) {
            return Err(Error::Unsorted);
        }
        io(&self.path, self.file.write_all(&from))?;
        io(&self.path, self.file.write_all(&to))?;
        self.last = Some(from);
        self.count += 1;
        Ok(())
    }

    /// Flushes and syncs the file; returns the number of redirects.
    pub fn finish(self) -> Result<u64> {
        let file = io(
            &self.path,
            self.file.into_inner().map_err(|e| e.into_error()),
        )?;
        io(&self.path, file.sync_all())?;
        Ok(self.count)
    }
}

pub struct Redirects {
    map: Mmap,
}

impl Redirects {
    pub fn open(dir: &Path, name: &str) -> Result<Self> {
        let path = path(dir, name);
        let file = io(&path, File::open(&path))?;
        // SAFETY: snapshot files are immutable once written (see `store`).
        let map = io(&path, unsafe { Mmap::map(&file) })?;
        if !map.len().is_multiple_of(RECORD) {
            return Err(Error::Corrupt {
                path,
                reason: "redirects size is not a whole number of records",
            });
        }
        Ok(Self { map })
    }

    pub fn len(&self) -> usize {
        self.map.len() / RECORD
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// The current MBID for a merged one, or `None` if `from` was never merged.
    pub fn get(&self, from: &Mbid) -> Option<Mbid> {
        let i = crate::search::<RECORD>(&self.map, from)?;
        let mut to = [0u8; 16];
        to.copy_from_slice(&self.map[i * RECORD + 16..(i + 1) * RECORD]);
        Some(to)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tempdir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("reprise-redirects-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn follows_redirects() {
        let dir = tempdir("ok");
        let mut w = RedirectWriter::create(&dir, "artist").unwrap();
        for n in 1..=100u8 {
            w.add([n; 16], [n + 100; 16]).unwrap();
        }
        assert_eq!(w.finish().unwrap(), 100);
        let r = Redirects::open(&dir, "artist").unwrap();
        assert_eq!(r.len(), 100);
        assert_eq!(r.get(&[1; 16]), Some([101; 16]));
        assert_eq!(r.get(&[100; 16]), Some([200; 16]));
        assert_eq!(r.get(&[0; 16]), None);
        assert_eq!(r.get(&[101; 16]), None);
    }

    #[test]
    fn handles_an_entity_type_without_redirects() {
        let dir = tempdir("empty");
        assert_eq!(
            RedirectWriter::create(&dir, "genre")
                .unwrap()
                .finish()
                .unwrap(),
            0
        );
        let r = Redirects::open(&dir, "genre").unwrap();
        assert!(r.is_empty());
        assert_eq!(r.get(&[1; 16]), None);
    }

    #[test]
    fn rejects_unsorted_input_and_a_truncated_file() {
        let dir = tempdir("bad");
        let mut w = RedirectWriter::create(&dir, "x").unwrap();
        w.add([5; 16], [6; 16]).unwrap();
        assert!(matches!(w.add([5; 16], [7; 16]), Err(Error::Unsorted)));
        w.finish().unwrap();
        std::fs::write(path(&dir, "x"), [0u8; 33]).unwrap();
        assert!(matches!(
            Redirects::open(&dir, "x"),
            Err(Error::Corrupt { .. })
        ));
    }
}
