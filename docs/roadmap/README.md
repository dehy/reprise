# Roadmap

One milestone at a time, in order. A milestone gets its own file here, with scope and acceptance criteria, **before** any code (see [Conventions](../conventions.md#milestones)). M0 to M4 have one. Since 2026-12-10 the scope is the queries [Heron Broadcaster](https://github.com/dehy/heron-broadcaster) makes ([decisions](../decisions.md)).

| # | Milestone | Outcome | Status |
|---|---|---|---|
| M0 | [Foundations and spike](m0-spike.md) | Cargo workspace and CI. Measured answers: snapshot size, store, build engine, build time | Done |
| M1 | [Snapshot builder](m1-builder.md) | `reprise-build` turns a real dump into a verified snapshot and uploads it | Done |
| M2 | [Heron's lookups, JSON](m2-lookups.md) | Release and artist lookups with the `inc=` values Heron sends, redirects, errors; the rest removed | In 0.1.0 |
| M3 | [Heron's searches](m3-search.md) | Release and recording search on the fields and query forms Heron uses, ranked so Heron makes the same choices as with MusicBrainz | In 0.1.0 |
| M4 | [First deployment](m4-deploy.md) | Container image (with `MALLOC_ARENA_MAX=2`, see [M2](m2-lookups.md#herons-scope)), server pulls and swaps snapshots, builder runs after each dump, Reprise next to Heron on its machine | In progress |
| M5 | 1.0 | Heron's lookups diffed against the oracle and its searches against musicbrainz.org, known differences documented, benchmarks published | |

After 1.0, candidates only: hourly replication, a cold mode reading object storage directly. See [open questions](../open-questions.md).
