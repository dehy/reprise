# Roadmap

One milestone at a time, in order. A milestone gets its own file here, with scope and acceptance criteria, **before** any code (see [Conventions](../conventions.md#milestones)). M0, M1 and M2 have one.

| # | Milestone | Outcome | Status |
|---|---|---|---|
| M0 | [Foundations and spike](m0-spike.md) | Cargo workspace and CI. Measured answers: snapshot size, store, build engine, build time | Done |
| M1 | [Snapshot builder](m1-builder.md) | `reprise-build` turns a real dump into a verified snapshot and uploads it | Done |
| M2 | [Lookups, JSON](m2-lookups.md) | Every entity by MBID with every `inc=`, `genre/all`, redirects, errors | |
| M3 | First deployment | Container image, server pulls and swaps snapshots, builder runs twice a week, public test instance on Scaleway | |
| M4 | XML | Default XML output, valid against the MMD 2.0 schema | |
| M5 | Browse and other lookups | Browse by every link, `discid`, `isrc`, `iswc`, `url?resource=` | |
| M6 | Search | Lucene query syntax and MusicBrainz fields for every searchable entity | |
| M7 | 1.0 | Full corpus diff against the oracle, known differences documented, benchmarks published | |

After 1.0, candidates only: hourly replication, a cold mode reading object storage directly. See [open questions](../open-questions.md).
