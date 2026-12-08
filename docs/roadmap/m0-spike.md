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
- [ ] A results section below, with the dump id, the machine, and every figure above.
- [ ] Decisions recorded in [decisions.md](../decisions.md): build engine, document store, document encoding, whether summaries of linked entities are embedded or read at request time.
- [ ] The size and RAM targets in the README are confirmed or corrected.
- [ ] The builder machine shape for M1 is known (RAM, disk, expected duration).

## Hypotheses to confirm or refute

| Hypothesis | Measured |
|---|---|
| All documents + browse indexes: under 30 GB | |
| All search indexes: under 30 GB | |
| Lookup p99 under 5 ms on a warm cache, 2 vCPU | |
| Server RSS under 2 GB (page cache excluded) | |
| Full build under 3 hours on an 8 vCPU / 32 GB machine | |

## Results

*Not started.*
