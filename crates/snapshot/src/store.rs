// SPDX-License-Identifier: AGPL-3.0-or-later

//! Document store: an immutable map from MBID to a document compressed with
//! zstd and a dictionary.
//!
//! Three files per store, named after it:
//! - `<name>.dict`: the zstd dictionary;
//! - `<name>.docs`: the compressed documents, one zstd frame after the other,
//!   in MBID order;
//! - `<name>.idx`: one 24-byte record per document, sorted by MBID: the MBID,
//!   then the end offset of the document in `.docs` (u64, little endian). A
//!   document starts where the previous one ends.
//!
//! A lookup is a binary search in the memory-mapped index and one
//! decompression from the memory-mapped documents.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use memmap2::Mmap;
use zstd::bulk::{Compressor, Decompressor};
use zstd::dict::DecoderDictionary;

use crate::{Error, Mbid, Result};

const RECORD: usize = 24;

/// Largest document a reader will decompress: far above any real one.
const MAX_DOC: usize = 256 << 20;

fn path(dir: &Path, name: &str, ext: &str) -> PathBuf {
    dir.join(format!("{name}.{ext}"))
}

fn io<T>(path: &Path, r: std::io::Result<T>) -> Result<T> {
    r.map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })
}

/// Trains a zstd dictionary on sample documents.
pub fn train_dictionary(samples: &[Vec<u8>], max_size: usize) -> Result<Vec<u8>> {
    io(
        Path::new("<dictionary>"),
        zstd::dict::from_samples(samples, max_size),
    )
}

/// What a finished store holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreStats {
    pub documents: u64,
    pub raw_bytes: u64,
    pub compressed_bytes: u64,
}

pub struct StoreWriter {
    dir: PathBuf,
    name: String,
    compressor: Compressor<'static>,
    docs: BufWriter<File>,
    idx: BufWriter<File>,
    last: Option<Mbid>,
    stats: StoreStats,
}

impl StoreWriter {
    /// Creates the store's files in `dir`, replacing any existing ones.
    pub fn create(dir: &Path, name: &str, dict: &[u8], level: i32) -> Result<Self> {
        let create = |ext| {
            let p = path(dir, name, ext);
            Ok(BufWriter::with_capacity(1 << 20, io(&p, File::create(&p))?))
        };
        let dict_path = path(dir, name, "dict");
        io(&dict_path, std::fs::write(&dict_path, dict))?;
        Ok(Self {
            dir: dir.to_owned(),
            name: name.to_owned(),
            compressor: io(&dict_path, Compressor::with_dictionary(level, dict))?,
            docs: create("docs")?,
            idx: create("idx")?,
            last: None,
            stats: StoreStats {
                documents: 0,
                raw_bytes: 0,
                compressed_bytes: 0,
            },
        })
    }

    /// Adds a document. MBIDs must come in strictly increasing order.
    pub fn add(&mut self, id: Mbid, doc: &[u8]) -> Result<()> {
        if self.last.is_some_and(|last| id <= last) {
            return Err(Error::Unsorted);
        }
        let docs_path = path(&self.dir, &self.name, "docs");
        let z = io(&docs_path, self.compressor.compress(doc))?;
        io(&docs_path, self.docs.write_all(&z))?;
        self.stats.documents += 1;
        self.stats.raw_bytes += doc.len() as u64;
        self.stats.compressed_bytes += z.len() as u64;
        let idx_path = path(&self.dir, &self.name, "idx");
        io(&idx_path, self.idx.write_all(&id))?;
        io(
            &idx_path,
            self.idx
                .write_all(&self.stats.compressed_bytes.to_le_bytes()),
        )?;
        self.last = Some(id);
        Ok(())
    }

    /// Flushes and syncs the files.
    pub fn finish(self) -> Result<StoreStats> {
        for (w, ext) in [(self.docs, "docs"), (self.idx, "idx")] {
            let p = path(&self.dir, &self.name, ext);
            let file = io(&p, w.into_inner().map_err(|e| e.into_error()))?;
            io(&p, file.sync_all())?;
        }
        Ok(self.stats)
    }
}

pub struct Store {
    idx: Mmap,
    docs: Mmap,
    dict: DecoderDictionary<'static>,
}

fn map(p: &Path) -> Result<Mmap> {
    let file = io(p, File::open(p))?;
    // SAFETY: snapshot files are immutable once written; nothing modifies
    // them while a server has them mapped (a new snapshot is a new directory).
    io(p, unsafe { Mmap::map(&file) })
}

impl Store {
    /// Opens a store and checks that its index and documents agree.
    pub fn open(dir: &Path, name: &str) -> Result<Self> {
        let idx_path = path(dir, name, "idx");
        let dict_path = path(dir, name, "dict");
        let store = Self {
            idx: map(&idx_path)?,
            docs: map(&path(dir, name, "docs"))?,
            dict: DecoderDictionary::copy(&io(&dict_path, std::fs::read(&dict_path))?),
        };
        let corrupt = |reason| Error::Corrupt {
            path: idx_path.clone(),
            reason,
        };
        if !store.idx.len().is_multiple_of(RECORD) {
            return Err(corrupt("index size is not a whole number of records"));
        }
        let end = if store.is_empty() {
            0
        } else {
            store.end(store.len() - 1)
        };
        if end != store.docs.len() as u64 {
            return Err(corrupt("index does not end where the documents end"));
        }
        Ok(store)
    }

    pub fn len(&self) -> usize {
        self.idx.len() / RECORD
    }

    pub fn is_empty(&self) -> bool {
        self.idx.is_empty()
    }

    /// The MBID of the `i`-th document, in MBID order.
    pub fn id_at(&self, i: usize) -> Mbid {
        let mut id = [0u8; 16];
        id.copy_from_slice(&self.idx[i * RECORD..i * RECORD + 16]);
        id
    }

    fn end(&self, i: usize) -> u64 {
        let mut b = [0u8; 8];
        b.copy_from_slice(&self.idx[i * RECORD + 16..(i + 1) * RECORD]);
        u64::from_le_bytes(b)
    }

    fn find(&self, id: &Mbid) -> Option<usize> {
        let (mut lo, mut hi) = (0, self.len());
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            match self.idx[mid * RECORD..mid * RECORD + 16].cmp(id) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => return Some(mid),
            }
        }
        None
    }

    /// A reader for one thread: it owns a decompression context.
    pub fn reader(&self) -> Result<Reader<'_>> {
        Ok(Reader {
            store: self,
            decompressor: io(
                Path::new("<decompressor>"),
                Decompressor::with_prepared_dictionary(&self.dict),
            )?,
        })
    }
}

pub struct Reader<'a> {
    store: &'a Store,
    decompressor: Decompressor<'a>,
}

impl Reader<'_> {
    /// The document for `id`, decompressed, or `None` if the store lacks it.
    pub fn get(&mut self, id: &Mbid) -> Result<Option<Vec<u8>>> {
        let Some(i) = self.store.find(id) else {
            return Ok(None);
        };
        let start = if i == 0 { 0 } else { self.store.end(i - 1) };
        let end = self.store.end(i);
        let corrupt = |reason| Error::Corrupt {
            path: PathBuf::from("<documents>"),
            reason,
        };
        let frame = usize::try_from(start)
            .ok()
            .zip(usize::try_from(end).ok())
            .and_then(|(s, e)| self.store.docs.get(s..e))
            .ok_or_else(|| corrupt("document offsets out of range"))?;
        // The writer records each document's size in its frame: allocate exactly that.
        let size = zstd::zstd_safe::get_frame_content_size(frame)
            .ok()
            .flatten()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n <= MAX_DOC)
            .ok_or_else(|| corrupt("document size missing or too large"))?;
        self.decompressor
            .decompress(frame, size)
            .map(Some)
            .map_err(|_| corrupt("document does not decompress"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tempdir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("reprise-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn docs() -> Vec<(Mbid, Vec<u8>)> {
        (0u16..300)
            .map(|n| {
                let mut id = [0u8; 16];
                id[..2].copy_from_slice(&(n * 7).to_be_bytes());
                let doc = format!(r#"{{"title":"Release {n}","media":[{{"tracks":{n}}}]}}"#);
                (id, doc.into_bytes())
            })
            .collect()
    }

    fn build(dir: &Path) -> StoreStats {
        let docs = docs();
        let samples: Vec<Vec<u8>> = docs.iter().map(|(_, d)| d.clone()).collect();
        let dict = train_dictionary(&samples, 4096).unwrap();
        let mut w = StoreWriter::create(dir, "release", &dict, 3).unwrap();
        for (id, doc) in &docs {
            w.add(*id, doc).unwrap();
        }
        w.finish().unwrap()
    }

    #[test]
    fn reads_back_every_document() {
        let dir = tempdir("roundtrip");
        let stats = build(&dir);
        assert_eq!(stats.documents, 300);
        let store = Store::open(&dir, "release").unwrap();
        assert_eq!(store.len(), 300);
        let mut r = store.reader().unwrap();
        for (i, (id, doc)) in docs().iter().enumerate() {
            assert_eq!(store.id_at(i), *id);
            assert_eq!(r.get(id).unwrap().as_deref(), Some(doc.as_slice()));
        }
        let mut missing = docs()[5].0;
        missing[15] = 1;
        assert_eq!(r.get(&missing).unwrap(), None);
    }

    #[test]
    fn same_input_gives_identical_files() {
        let (a, b) = (tempdir("det-a"), tempdir("det-b"));
        build(&a);
        build(&b);
        for ext in ["dict", "docs", "idx"] {
            let read = |d: &Path| std::fs::read(path(d, "release", ext)).unwrap();
            assert_eq!(read(&a), read(&b), "{ext}");
        }
    }

    #[test]
    fn rejects_unsorted_and_duplicate_ids() {
        let dir = tempdir("unsorted");
        let mut w = StoreWriter::create(&dir, "x", b"", 3).unwrap();
        w.add([2; 16], b"{}").unwrap();
        assert!(matches!(w.add([1; 16], b"{}"), Err(Error::Unsorted)));
        assert!(matches!(w.add([2; 16], b"{}"), Err(Error::Unsorted)));
    }

    #[test]
    fn reports_a_corrupt_document() {
        let dir = tempdir("corrupt");
        build(&dir);
        let file = path(&dir, "release", "docs");
        let mut bytes = std::fs::read(&file).unwrap();
        bytes[..4].copy_from_slice(b"junk");
        std::fs::write(&file, bytes).unwrap();
        let store = Store::open(&dir, "release").unwrap();
        let mut r = store.reader().unwrap();
        assert!(matches!(r.get(&docs()[0].0), Err(Error::Corrupt { .. })));
        assert!(r.get(&docs()[1].0).unwrap().is_some());
    }

    #[test]
    fn refuses_a_truncated_store() {
        let dir = tempdir("truncated");
        build(&dir);
        let docs = path(&dir, "release", "docs");
        let len = std::fs::metadata(&docs).unwrap().len();
        File::options()
            .write(true)
            .open(&docs)
            .unwrap()
            .set_len(len - 1)
            .unwrap();
        assert!(matches!(
            Store::open(&dir, "release"),
            Err(Error::Corrupt { .. })
        ));
        let idx = path(&dir, "release", "idx");
        File::options()
            .write(true)
            .open(&idx)
            .unwrap()
            .set_len(RECORD as u64 * 10 + 3)
            .unwrap();
        assert!(matches!(
            Store::open(&dir, "release"),
            Err(Error::Corrupt { .. })
        ));
    }
}
