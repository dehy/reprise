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
   5. **Write the manifest**, then **upload** the snapshot to `<destination>/<dump-id>/`, where the destination is a URL (`s3://<bucket>/snapshots` or `file:///<dir>`), manifest last.
4. **Fixtures**: hand-made excerpts of the needed tables in `tests/fixtures/`, enough for CI to build a tiny snapshot and read every document back.
5. **Remove `crates/spike`** once the experiment and the builder replace it. Done after the real run, whose lookup benchmark was its last use; it stays in the history at commit `978dd91`.

## Acceptance criteria

- [x] Store experiment results in this file (dump id, machine, every figure above) and the store decision in [decisions.md](../decisions.md).
- [x] CI builds a snapshot from the fixtures and checks every fixture entity, every redirect and the manifest (`builds_the_fixture_dump_the_same_way_twice`: the fixture tables are packed like a real dump and go through unpacking, loading and building).
- [x] Building twice from the same dump gives byte-identical files: in CI on the fixtures, and on the real dump ([results](#real-run-results)).
- [x] A snapshot with a missing manifest, a wrong checksum or an unknown major version is refused, each covered by a test.
- [x] A corrupt download or a bad signature stops the build before anything is loaded, each covered by a test.
- [x] One run on a real dump, on an 8 vCPU / 32 GB / 150 GB machine, from download to uploaded snapshot, with time, peak RAM, peak disk and size per part recorded here. Target: under 1 hour, under 30 GB without search indexes. **33 minutes, 12.6 GB** ([results](#real-run-results)).
- [x] The reader's anonymous memory for lookups on the real snapshot is measured and the README's RAM target confirmed or corrected: **2–27 MB**, the 2 GB target holds for lookups ([results](#lookups-on-the-real-snapshot)).
- [x] `docs/architecture.md` describes the snapshot format as built.

## Store experiment results

Dump `20261205-002220` (the M0 dump), measured on 2026-12-09 on a temporary Scaleway POP2-8C-32G (8 vCPU, 32 GB RAM), 250 GB block volume (15K IOPS), Ubuntu 24.04, DuckDB 2.0.1, Rust 1.100.1. Instance deleted afterwards. Both stores hold the same documents (JSON shaped like the API output, zstd level 3, a 112 KB dictionary per entity type), written in MBID order.

### Build

| Step | Time | Peak RAM |
|---|---|---|
| Download `mbdump` and `mbdump-derived` | about 3 min | — |
| Unpack, load 32 tables into DuckDB | 3 min + 1 min | 9.8 GB |
| Artist documents, sorted | 16 s | 9.9 GB |
| Media and tracks, 16 chunks | 16 × 35 s | 19.3 GB |
| Release documents, 16 chunks each sorted by MBID, then `sort -m` | 16 × 26 s + 90 s | 16.9 GB |

Sorting each chunk in DuckDB and merging the chunk files costs 90 s for 49 GB of JSON. Peak disk: 113 GB, during the merge, with every intermediate file kept.

### Size and write time

| | Documents | SQLite (rowid table, 64 KB pages) | Minimal format (`.docs` + `.idx` + `.dict`) |
|---|---|---|---|
| Releases | 5,986,825; 6.9 GB compressed | 7.37 GB, 331 s | **7.05 GB**, **301 s** |
| Artists | 3,061,239; 0.44 GB compressed | 0.59 GB, 20 s | **0.51 GB**, **18 s** |

Writing in MBID order made SQLite 8 times faster and half the size compared with M0 (15.0 GB, 44 min). Both writers are now bound by JSON parsing and compression on one core; the minimal format has no other overhead than its 24-byte index record.

### Lookups (random MBIDs, read + decompress + parse JSON)

| Store | Run | Threads | Lookups/s | p50 | p99 |
|---|---|---|---|---|---|
| Releases, SQLite | cold (after `drop_caches`) | 1 | 703 | 0.80 ms | 12.1 ms |
| Releases, minimal | cold | 1 | 775 | **0.08 ms** | 12.7 ms |
| Releases, SQLite | first read of 100,000 ids | 1 | 1,686 | 0.14 ms | 1.5 ms |
| Releases, minimal | first read of 100,000 ids | 1 | **12,380** | **0.06 ms** | **0.35 ms** |
| Releases, SQLite | warm | 2 | 18,583 | 0.09 ms | 0.37 ms |
| Releases, minimal | warm | 2 | **24,249** | **0.07 ms** | **0.34 ms** |
| Releases, SQLite | warm | 8 | 48,419 | 0.13 ms | 0.62 ms |
| Releases, minimal | warm | 8 | **65,489** | **0.10 ms** | **0.55 ms** |
| Artists, SQLite | warm | 8 | 251,057 | 0.022 ms | 0.068 ms |
| Artists, minimal | warm | 8 | **831,478** | **0.006 ms** | **0.043 ms** |

- **Cold and first reads favour the minimal format**: a lookup touches one 4 KB index page and the document's own pages, where SQLite reads 64 KB pages from two B-trees (the MBID index, then the table).
- **Warm**, the minimal format is 1.3 times faster on releases and 3.3 times on artists, where decompression is cheap and the store's own overhead shows.
- The 1-thread "first read" row is the first pass over 100,000 ids after a cold run of 10,000: mostly uncached, which is what a server sees after a snapshot swap.

### Memory

The minimal format's process holds **8 MB of anonymous memory with 1 thread and 26 MB with 8**, with the store open; everything else is memory-mapped file pages, which the kernel can drop. The SQLite figures (2–36 MB) were read after its connections closed and understate it. The README's 2 GB target holds for lookups with a wide margin; the server's own memory (HTTP, search) is measured with the server.

These lookups were measured before the reader allocated each document's exact size (it reserved the 256 MB maximum each time); both stores' benchmark paths had that overhead.

### Decision

**The minimal format**, recorded in [decisions.md](../decisions.md),, as implemented in `crates/snapshot`: smaller, ten times faster at the median on cold reads, seven times the throughput on first reads, faster warm, and a few hundred lines with no dependency beyond `zstd` and `memmap2`. SQLite's advantage, inspecting a store with standard tools, can come from a small `reprise-snapshot` dump command if ever needed.

## Real run results

Dump `20261205-002220`, built on 2026-12-09 with `reprise-build` at commit `a862e6f` on a temporary Scaleway POP2-8C-32G (8 vCPU, 32 GB RAM), 250 GB SBS block volume (15K IOPS), Ubuntu 24.04, DuckDB 2.0.1 (bundled), `--memory 24GB`. Instance deleted afterwards; the snapshot was uploaded to a temporary bucket.

### Time, memory, disk

| Step | Time | Peak RSS |
|---|---|---|
| `fetch`: download 4 archives (8.5 GB), `gpgv`, SHA-256 | 8 min 2 s | 15 MB |
| `build`: unpack 67 tables, load into DuckDB, 13 entity types, redirects, manifest | 23 min 5 s | 24 GB (the DuckDB limit) |
| `upload` to Object Storage, same region | 2 min 19 s (90 MB/s) | 288 MB |
| **From download to uploaded snapshot** | **33 min 26 s** | |

Peak disk: **43 GB** used on the volume, against 113 GB for the store experiment: one chunk of documents on disk at a time, and the unpacked tables deleted once loaded. Not counted: compiling the builder (10 min, once per machine).

A second build of the same dump on the same machine (23 min 22 s) gave a **byte-identical** snapshot: every file's SHA-256 matches, the trained dictionaries included. A second `upload` of the same dump was refused, and every object in the bucket has the size the manifest lists.

The first attempt stopped at the recording redirects: DuckDB streams an `ORDER BY` result in sorted runs, not as one sorted list, when `preserve_insertion_order` is off. The redirect writer refused the disorder, and the builder now sorts redirects itself. The documents, written by `COPY … ORDER BY`, were in order.

### Size

| Entity type | Documents | Store (docs + index + dictionary) | Bytes per document | Redirects |
|---|---|---|---|---|
| release | 5,986,825 | 7.12 GB | 1,166 | 193,589 |
| recording | 41,250,494 | 2.91 GB | 47 | 5,161,234 |
| url | 23,866,105 | 1.47 GB | 37 | 39,370 |
| release-group | 4,689,479 | 0.33 GB | 45 | 236,147 |
| artist | 3,061,239 | 0.28 GB | 68 | 91,691 |
| work | 2,923,296 | 0.23 GB | 54 | 160,924 |
| label | 358,241 | 0.03 GB | 53 | 9,278 |
| event | 131,358 | 0.02 GB | 108 | 917 |
| area | 120,175 | 0.01 GB | 36 | 191 |
| place | 85,285 | 0.01 GB | 84 | 1,534 |
| series | 38,878 | < 0.01 GB | 43 | 233 |
| genre | 2,228 | < 0.01 GB | 51 | 0 |
| instrument | 1,064 | < 0.01 GB | 201 | 25 |
| **Total, with redirects and manifest** | 82.5 million | **12.59 GB** | | 5.9 million |

Bytes per document are the compressed `.docs` file divided by the count. Documents without `inc=` data are small; M2 adds what the `inc=` values need.

### Lookups on the real snapshot

`reprise-spike bench flat` (the spike's last use before its removal), random MBIDs read from each store's index: read, decompress, parse the JSON. "Cold" runs follow `echo 3 > /proc/sys/vm/drop_caches`.

| Store | Cold, 1 thread (10,000) | Warm, 1 thread (100,000) | Warm, 8 threads (100,000) |
|---|---|---|---|
| release | p50 0.09 ms, p99 12.7 ms, 827/s | p50 75 µs, p99 0.42 ms, 10,531/s | 56,301/s, p99 0.66 ms |
| recording | p50 13 µs, p99 11.6 ms, 2,322/s | p50 2.9 µs, p99 25 µs, 193,302/s | 1,164,191/s, p99 33 µs |
| url | p50 7 µs, p99 8.2 ms, 4,512/s | p50 2.0 µs, p99 19 µs, 312,043/s | 1,917,831/s, p99 25 µs |
| artist | p50 4.9 µs, p99 35 µs, 16,693/s | p50 4.2 µs, p99 15 µs, 212,627/s | 1,176,015/s, p99 21 µs |

The process's **anonymous memory stays between 1.5 and 7.8 MB with one thread and reaches 27 MB with eight** (releases, the largest documents). Everything else it touches is memory-mapped file pages (`RssFile`, up to 4.3 GB here), which belong to the page cache: shared, and dropped by the kernel when memory is short. The README's 2 GB target holds for lookups with a wide margin; the server's own memory (HTTP, `inc=` handling) is measured in M2.

## Not in M1

- `inc=` contents beyond releases' media and tracks (M2), browse indexes and secondary keys (M5), search indexes (M6).
- `reprise-server` and the snapshot swap (M2, M3).
- Scheduling the build twice a week (M3).

## Choices made in review

- **DuckDB through the `duckdb` crate**, with its bundled engine: one self-contained builder binary, at the cost of slower CI builds.
- **Uploads through the `object_store` crate**: S3 API in the reference deployment, a local directory in tests and for installs without object storage. Object storage is optional.
- **The real run is paid** (one temporary instance, about €1, and a bucket): it waits for the product owner's approval.
- **Signature check through `gpgv`** with the MusicBrainz dump signing key committed in the repository (fingerprint `D5E6 3B4B DCCE 1956 4294 8684 B8FC 2375 C777 580F`, the key the [MusicBrainz download docs](https://musicbrainz.readthedocs.io/en/latest/musicbrainz_database/download.html) name). `gpgv` is installed by default on Debian and Ubuntu; no cryptography crate.
- **Our own list of tables and columns**, written in Reprise's SQL from the published dump format, checked against the dump's `SCHEMA_SEQUENCE`: the build stops on a schema it does not know. Nothing is fetched from `musicbrainz-server` at build time.
