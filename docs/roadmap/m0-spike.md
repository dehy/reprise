# M0: Foundations and spike

The whole design rests on one bet: a read-only snapshot of a MusicBrainz dump is small and fast enough to serve from a small machine. M0 measures it before anything else is built. Spike code may be thrown away; the numbers and the decisions stay.

## Scope

1. **Foundations**: Cargo workspace (`crates/`), `rust-toolchain.toml`, `clippy.toml`, CI running fmt, clippy and tests, Dependabot for Cargo.
2. **Spike**, on the latest full dump, on one machine whose specs are written down:
   - Load the needed tables of `mbdump`, `mbdump-derived` and `mbdump-cover-art-archive` into **DuckDB**, and if it struggles, into a throwaway PostgreSQL. Record load time, peak RAM, peak disk.
   - Build **release** documents (the largest: media, tracks, recordings, artist credits, labels, relationships) and **artist** documents, write them to SQLite with zstd. Record size per entity type and build time.
   - Build the **recording** search index with Tantivy. Record its size and build time.
   - Benchmark lookups on the result: p50/p99 latency for random MBIDs, cold and warm cache, and RSS of the process.
   - Extrapolate to all entity types and browse indexes.

## Acceptance criteria

- [ ] `cargo fmt --check`, `cargo clippy -D warnings` and `cargo test` run in CI on every push and pull request.
- [x] A results section below, with the dump id, the machine, and every figure above.
- [x] Decisions recorded in [decisions.md](../decisions.md): build engine, document store, document encoding, whether summaries of linked entities are embedded or read at request time.
- [x] The size and RAM targets in the README are confirmed or corrected. Size: confirmed as an estimate (25–40 GB). RAM: not measurable from the spike, moved to M1.
- [x] The builder machine shape for M1 is known (RAM, disk, expected duration).

## Hypotheses to confirm or refute

| Hypothesis | Measured |
|---|---|
| All documents + browse indexes: under 30 GB | **Likely.** Releases, the largest, take 15.0 GB as tested and 6.9 GB of compressed payload; estimate for everything: 22–30 GB as tested, 15–20 GB without SQLite's overhead. Not every entity was built. |
| All search indexes: under 30 GB | **Likely.** Recordings, the largest, take 4.9 GB; estimate for everything: 8–12 GB. |
| Lookup p99 under 5 ms on a warm cache, 2 vCPU | **Yes for one client**: releases p99 2.5 ms, artists p99 0.04 ms, on one thread. Concurrency on 2 vCPU not measured. |
| Server RSS under 2 GB (page cache excluded) | **Not measured properly.** The spike's figures (0.3–2.1 GB) include memory-mapped file pages. M1 must measure anonymous memory only. |
| Full build under 3 hours on an 8 vCPU / 32 GB machine | **Yes**: about 2 hours from download to the last store with the spike's mistakes, under 1 hour expected once inserts are sorted (see below). |

## Results

Dump `20261205-002220`, measured on 2026-12-08 on a temporary Scaleway POP2-8C-32G (8 vCPU, 32 GB RAM), 300 GB block volume (15K IOPS), Ubuntu 24.04, DuckDB 2.0.1, Rust 1.100.1. Instance deleted afterwards; cost about €1.

### Data

| | |
|---|---|
| Download (`mbdump`, `-derived`, `-cover-art-archive`) | 8.5 GB, about 14 min from data.metabrainz.org |
| Unpacked `mbdump` + `mbdump-derived` | 28 GB, 110 s (lbzip2) |
| Tables used (32) | 20 GB; `track` 7.5 GB, `recording` 4.4 GB, `url` 2.8 GB |
| Rows | 6.0M releases, 59.4M tracks, 41.3M recordings, 3.1M artists |

### Build

| Step | Time | Peak RAM | Output |
|---|---|---|---|
| Load 32 tables into DuckDB | about 1 min | — | 8.9 GB database |
| Release media and tracks, **in 16 chunks** | 16 × 35 s | 19 GB | DuckDB table (database grows to 22 GB) |
| Release documents, **in 16 chunks** | about 6 min | — | 49.3 GB of JSON |
| Artist documents, recording search rows | about 2 min | — | 1.8 GB and 7.0 GB of JSON |
| Recording search index (Tantivy, 41.3M recordings) | 280 s | 7.3 GB | 4.9 GB |

Building media or release documents **in one query runs out of memory** at a 24 GB limit (nested lists over 59M tracks). Chunking by release id fixes it; the builder must work in chunks.

Peak disk use was 136 GB, with every intermediate file kept (dump, unpacked tables, DuckDB, JSON, all store variants). A builder that streams documents straight into the store needs about 80 GB.

### Document stores (SQLite, `WITHOUT ROWID`, zstd level 3)

| | Docs | JSON | zstd | zstd + dictionary | SQLite file (with dictionary) | Build time |
|---|---|---|---|---|---|---|
| Releases | 5,986,825 | 49.3 GB | 9.7 GB | **6.9 GB** (−29%) | 15.0 GB | 44 min |
| Artists | 3,061,239 | 1.8 GB | 1.0 GB | **0.44 GB** (−56%) | 0.56 GB | 25 s |

- A **zstd dictionary** per entity type (trained on 100,000 documents, 112 KB) is clearly worth it.
- **SQLite more than doubles the size of release documents.** A compressed release averages 1.2 KB with the dictionary; in a `WITHOUT ROWID` table with 4 KB pages, such rows spill into overflow pages that stay mostly empty.
- **Insert order dominates build time.** Artists were exported sorted by MBID: 25 s. Releases were exported in chunk order, so every insert went to a random place in a 15–22 GB B-tree with SQLite's default 2 MB cache: 37–44 min, then a `VACUUM` to compact. The process used 60% of one core and about 5,500 small random IOPS: latency-bound, not CPU- or bandwidth-bound.

### Lookups (one thread, random MBIDs, read + decompress + parse JSON)

| Store | Cache | p50 | p99 |
|---|---|---|---|
| Releases, dictionary | after drop_caches | 0.12 ms | 3.5 ms |
| Releases, dictionary | warm | **0.10 ms** | **2.5 ms** |
| Releases, no dictionary | warm | 1.66 ms | 4.5 ms |
| Artists, dictionary | warm | **0.013 ms** | **0.036 ms** |

Two flaws of the spike's benchmark, to fix in M1: it samples ids by scanning the whole table, so the "cold" run is mostly warm and the RSS figures (0.6–2.1 GB) count memory-mapped file pages. The tenfold gap between releases with and without dictionary is not explained yet; page cache pressure (the 22 GB file next to the others on a 32 GB machine) is the likely cause, not decompression.

### Search (recordings, query `recording:(w1 w2) AND artist:w3`, top 25)

| Cache | p50 | p99 |
|---|---|---|
| after drop_caches | 4.7 ms | 97 ms |
| warm | **4.3 ms** | **9.8 ms** |

Process RSS 280 MB.

### Decisions

Decisions 1, 2, 3 and 5 are recorded in [decisions.md](../decisions.md). Decision 4 stays an [open question](../open-questions.md) for M1; 6 is an input to M1.

1. **Build engine: DuckDB**, with large aggregations chunked by entity id. It loads the dump in a minute and needs no server. PostgreSQL was not needed.
2. **Document encoding: zstd with a trained dictionary per entity type.** Documents are JSON shaped like the API's JSON output, so JSON lookups need no conversion; XML is generated from the parsed document.
3. **Linked entity summaries are embedded** in documents (artist credits, recordings in tracks, labels). Lookups stay at one read; the dictionary absorbs most of the repetition.
4. **Document store: not SQLite as tested.** Two candidates, to compare in M1 on sorted input, which now takes minutes: SQLite with a rowid table and 64 KB pages, or a minimal immutable format (one file of compressed documents, and a sorted MBID → offset index searched by binary search over a memory map). Lean: the minimal format, which does exactly what a read-only snapshot needs.
5. **The builder inserts in MBID order**, streaming documents into the store without intermediate JSON files.
6. **Builder machine for M1: 8 vCPU, 32 GB RAM, 150 GB disk.** Expected: under 1 hour from download to upload.

### What the spike did not cover

Recording, release group, label, work and other documents; browse indexes; search indexes other than recordings; cover art; relationships beyond release–URL, release–artist and artist–URL; concurrency; the server's own memory use.
