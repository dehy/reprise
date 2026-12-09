# M1: Snapshot builder

`reprise-build` turns a real MusicBrainz dump into a verified, complete snapshot and uploads it to object storage. M1 builds the whole pipeline and the snapshot format. The full contents of the documents come later: M2 completes them for every `inc=`, M5 adds browse indexes, M6 adds search.

## Scope

1. **Store experiment first**, on the M0 machine shape, before writing the real store: on sorted input, SQLite with a rowid table and 64 KB pages against a minimal immutable format (compressed documents in one file, a sorted MBID → offset index read by binary search over a memory map). Measure size, build time, lookup p50/p99 (truly cold and warm) and the reader's **anonymous** memory. Record the decision in [decisions.md](../decisions.md).
2. **`reprise-snapshot`** (library crate): the snapshot format, shared by builder and server.
   - Writer and reader for the chosen store, with a per-entity zstd dictionary.
   - `manifest.json`: format version, dump id, file list with size and SHA-256, entity counts. The reader refuses a snapshot without a manifest, with a checksum mismatch, or with a major format version it does not know.
3. **`reprise-build`** (binary crate), one command from dump to uploaded snapshot:
   1. **Fetch** `mbdump`, `mbdump-derived`, `mbdump-cover-art-archive` and `mbdump-event-art-archive` for a given dump id, or the latest, and **verify** them against `SHA256SUMS` and its GPG signature (`SHA256SUMS.asc`).
   2. **Load** the needed tables into DuckDB, streaming them out of the archives.
   3. **Build documents** for every entity type a lookup can return: area, artist, event, genre, instrument, label, place, recording, release, release-group, series, work, url. M1 covers each entity's own fields (what a lookup without `inc=` returns) plus what M0 built for releases (media, tracks, artist credits, labels). Aggregations over large tables run in chunks; documents are written in MBID order.
   4. **Build redirects**: merged MBID → current MBID, for every entity type.
   5. **Write the manifest**, then **upload** the snapshot to `snapshots/<dump-id>/` through the S3 API, manifest last.
4. **Fixtures**: hand-made excerpts of the needed tables in `tests/fixtures/`, enough for CI to build a tiny snapshot and read every document back.
5. **Remove `crates/spike`** once the experiment and the builder replace it.

## Acceptance criteria

- [ ] Store experiment results in this file (dump id, machine, every figure above) and the store decision in [decisions.md](../decisions.md).
- [ ] CI builds a snapshot from the fixtures and checks every fixture entity, every redirect and the manifest.
- [ ] Building twice from the same dump gives byte-identical files.
- [ ] A snapshot with a missing manifest, a wrong checksum or an unknown major version is refused, each covered by a test.
- [ ] A corrupt download or a bad signature stops the build before anything is loaded, each covered by a test.
- [ ] One run on a real dump, on an 8 vCPU / 32 GB / 150 GB machine, from download to uploaded snapshot, with time, peak RAM, peak disk and size per part recorded here. Target: under 1 hour, under 30 GB without search indexes.
- [ ] The reader's anonymous memory for lookups on the real snapshot is measured and the README's RAM target confirmed or corrected.
- [ ] `docs/architecture.md` describes the snapshot format as built.

## Not in M1

- `inc=` contents beyond releases' media and tracks (M2), browse indexes and secondary keys (M5), search indexes (M6).
- `reprise-server` and the snapshot swap (M2, M3).
- Scheduling the build twice a week (M3).

## Questions for review

- **DuckDB from Rust**: the `duckdb` crate with its bundled C++ engine (one self-contained binary, slower CI builds), or the `duckdb` CLI driven by the builder (fast builds, one more thing to install). Lean: the crate.
- **S3 client**: `object_store` (Apache Arrow project, small API, also reads local directories, so tests need no S3 server) or the official AWS SDK (larger). Lean: `object_store`.
- **The real run is paid**: one temporary instance (about €1) and a bucket (cents a month). It needs the product owner's approval when M1 gets there.
