# M2: Lookups, JSON

`reprise-server` answers `/ws/2/<entity>/<mbid>` in JSON, with every `inc=` MusicBrainz allows, from a snapshot built by M1. A client that sends `fmt=json` or `Accept: application/json` to musicbrainz.org gets the same answer from Reprise, for the same dump. The rules are those of the [MusicBrainz API](https://musicbrainz.org/doc/MusicBrainz_API#Lookups); [compatibility](../compatibility.md) is the contract.

## Scope

1. **`reprise-server`** (binary crate): opens one snapshot directory, checks its manifest (sizes, format version), and serves it read-only. Swapping snapshots is M3.
2. **Lookups** of the 13 entity types by MBID:
   - a merged MBID answers with the current entity, through the redirects;
   - `fmt=json` and `Accept: application/json` select JSON. A request that would get XML (the default) answers `406` until M4.
3. **Every `inc=` of a lookup**, as the API documents them:
   - **subqueries**: `artist` → `recordings`, `releases`, `release-groups`, `works`; `label` → `releases`; `recording` → `releases`, `release-groups`; `release` → `labels`, `recordings`, `release-groups`; `release-group` → `releases`. At most 25 linked entities, in MusicBrainz's order for each list, filtered first by `type=` and `status=` where the API allows them;
   - **switches on subqueries**: `artist-credits`, `media`, `discids`, `isrcs`, `various-artists`;
   - **misc**: `aliases`, `annotation`, `tags`, `ratings`, `genres`;
   - **relationships**: the 13 `<entity>-rels`, and `recording-level-rels`, `release-group-level-rels`, `work-level-rels`.
4. **`/ws/2/genre/all`**, with `limit` and `offset`, and its `fmt=txt` form.
5. **Errors** as MusicBrainz sends them, status and body: malformed MBID, unknown MBID, an `inc=` the entity does not allow, an authenticated `inc=` (`user-tags`, `user-ratings`, `user-genres`, `user-collections`).
6. **Headers**: `X-Reprise-Dump`, `ETag` from the dump id, `Cache-Control`.
7. **Builder**: the data the `inc=` values need (aliases, annotations, tags, genres, ratings, relationships, linked entities), in the snapshot format, documented in [snapshot format](../snapshot-format.md).
8. **Oracle and corpus** (see [How we test it](../compatibility.md#how-we-test-it)): a MusicBrainz mirror loaded with the same dump as the snapshot under test, and a corpus of lookups. For each entity type: random MBIDs, every allowed `inc=` alone and the common combinations, and the edge cases (merged MBIDs, Various Artists, a release with hundreds of tracks, entities without any optional field, non-Latin scripts).

## Acceptance criteria

- [ ] The corpus answers the same on Reprise and on the oracle, after normalising what may legitimately differ (key order, lists MusicBrainz calls unordered, like aliases). Every other difference is fixed or recorded in [known differences](../compatibility.md#known-differences).
- [ ] The derived values listed in [compatibility](../compatibility.md#documents) are confirmed against the oracle, or corrected.
- [ ] Every error case of the scope has a test that checks status and body against a recorded oracle response.
- [ ] CI starts the server on the fixture snapshot and checks a lookup of each entity type, a merged MBID and each error case.
- [ ] Measured on the real snapshot, on the machine shape of the reference deployment: lookup latency p50 and p99 with and without `inc=`, throughput, and the server's anonymous memory under load. The README's targets are confirmed or corrected.
- [ ] `docs/architecture.md` describes the server as built.

## Progress

1. **Server and `inc=` checks** (done): `reprise-server` serves the 13 lookups, merged MBIDs, `genre/all`, the errors and the headers. It accepts and refuses `inc=` values exactly as musicbrainz.org did on 2026-12-10 ([lookups](../compatibility.md#lookups)): about 80 throttled requests with an unknown MBID, since MusicBrainz checks `inc=` before the lookup. Releases answer `artist-credits`, `labels`, `media`, `recordings` and `release-groups`; recordings and release groups answer `artist-credits`. The other values answer 501 for now. The builder now adds a medium's `id`, a track's recording `first-release-date`, an artist credit's `country`, and the `artist-credit` of recordings and release groups: snapshots built by M1 lack them and must be rebuilt.
2. **Misc `inc=` values** (done): `aliases`, `annotation`, `tags`, `genres` and `ratings`, from the alias, annotation, tag and rating tables (52 more tables, of the same layout per entity type), in one misc store per entity type ([snapshot format](../snapshot-format.md#misc-stores)). Their shapes come from real lookups of every entity type on 2026-12-10; tags and genres voted down to zero or below are left out, as musicbrainz.org does (measured on Various Artists and on an artist with a tag at zero). Snapshot format 1.1.
3. **Random-access reads** (done): the store maps its files with `MADV_RANDOM`. The first load test showed the kernel reading 345 KB around each lookup; see [measurements](#measurements).
4. **Relationships** (done): the 13 `<entity>-rels` from one relationship store per entity type ([snapshot format](../snapshot-format.md#relationship-stores)), targets embedded, in MusicBrainz's order and collation. Shapes and order from real lookups on 2026-12-10 and from reading `musicbrainz-server` ([lookups](../compatibility.md#lookups)). Snapshot format 1.2; the server refuses older snapshots with a message to rebuild them. `artist-credits` is now accepted on every entity type: it adds their artist credits to recording, release and release-group targets. Measured on the real dump ([build](#build), [lookups](#relationship-lookups)): 12.4 GB more and 37 more minutes of build. MusicBrainz's dump leaves empty tables out (20 link tables), which the builder now loads as empty. `recording-level-rels`, `release-group-level-rels` and `work-level-rels` are assembled at request time from the same stores, as MusicBrainz loads them (500 recordings at most, works only with the relationships they have few of); snapshot format 1.3 adds the relationship types' cardinalities for them. Built and tested on fixtures; their cost on the real snapshot is measured with the rest.

5. **Linked entities** (in progress): the linked lists of `inc=` from one store per list ([snapshot format](../snapshot-format.md#linked-lists)), in MusicBrainz's order for each list, read from `musicbrainz-server` and checked against real lookups on 2026-12-10 ([lookups](../compatibility.md#lookups)). The 25 shown are read from their own documents, as the product owner chose on 2026-12-10 ([decisions](../decisions.md)). Snapshot format 1.4; the builder computes the names' sort keys in MusicBrainz's collation for the lists that sort on them. Built and tested on fixtures; their cost on the real snapshot is measured with the rest. Then the switches `discids` and `isrcs`. To check against the oracle: MusicBrainz serializes relationship targets with the request's `inc=`, so a release target may get a `release-group` with `inc=release-groups`, and a release-group target `"releases": []` with `inc=releases`; Reprise does not add them.

## Measurements

Dump `20261205-002220`, measured on 2026-12-10 on a temporary Scaleway POP2-8C-32G (8 vCPU, 32 GB RAM), 250 GB SBS block volume (15K IOPS), Ubuntu 24.04, `reprise-build` and `reprise-server` at commit `bb8f480` (item 1), plus `MADV_RANDOM` for the second load test, then at `dc10c0f` for the misc stores, on another instance of the same type at `7da720a` for the relationships. Instances deleted afterwards.

### Build

| Step | Time |
|---|---|
| `fetch` (the mirror was slower than for M1) | 21 min 15 s |
| `build`, all 13 entity types, at `bb8f480` | **27 min 19 s** (M1: 23 min 5 s) |
| of which releases | 17 min 7 s |
| `build` with the misc stores, at `dc10c0f` | **29 min 49 s** |
| `build` with the relationship stores, at `7da720a` | **66 min 50 s**, 26 GB peak memory, 72 GB peak disk |

The release documents now look up each track recording's first release date: that is most of the 4 extra minutes. The snapshot grew from 12.6 GB to **16.4 GB**, mostly in recordings (2.91 GB to 5.03 GB), which now hold their artist credit. The misc stores add 2 min 30 s and **0.73 GB** (8.0 million documents, 0.28 GB of them for recordings): **17.1 GB** in all, snapshot format 1.1. Both costs are candidates for later work: one subquery shared by recordings and releases, and artist credits stored once and referenced.

The relationship stores add 37 minutes and **12.4 GB** (46.5 million documents): **28 GB** in all, snapshot format 1.2. The largest are urls (3.7 GB of documents and a 0.57 GB index for 23.9 million urls, nearly all with one relationship), recordings (3.1 GB) and artists (2.0 GB).

| Relationships by source type | Relationships | Entities with any | p50 | p99 | Max |
|---|---|---|---|---|---|
| recording | 38.9 M | 10.7 M | 2 | 20 | 700 |
| artist | 34.9 M | 2.5 M | 3 | 188 | 81,396 |
| url | 27.1 M | 23.9 M | 1 | 2 | 17,325 |
| work | 15.1 M | 2.9 M | 3 | 38 | 3,482 |
| release | 14.1 M | 5.0 M | 2 | 15 | 363 |
| place, label, release group, event, area, series, instrument | 9.9 M | 1.5 M | 1–8 | 10–507 | 24,133 |

**Targets embedded or MBIDs only.** Same documents, written both ways for the sixteenth of each entity type whose MBID starts with `0`: with MBIDs only instead of the targets' short forms, they are **44 % of the size** compressed with zstd -3 (291 MB against 669 MB; 47 % uncompressed), so about 5.4 GB instead of 12.4 GB for the full store. But every target then costs one more lookup at request time, and a cold lookup is the expensive part (below): an artist at p99 has 188 targets, the largest 81,396. The targets stay embedded.

### Lookups

`reprise-server` limited to 2 CPUs and 4 GB of memory, page cache included (a cgroup), like the [reference deployment](../hosting.md#reference-deployment); `wrk` on the other 6 CPUs, random MBIDs from 100,000 per entity type, after dropping the page cache. Every answer was a 200.

| Entity, test | Before `MADV_RANDOM` | After |
|---|---|---|
| release, 1 connection, first 20 s | p50 6.5 ms, p99 92 ms, 182/s | p50 1.5 ms, 607/s |
| release, 1 connection, next 30 s | p50 4.6 ms, p99 141 ms, 252/s | p50 0.73 ms, 1,006/s |
| release, 64 connections | p50 104 ms, p99 819 ms, **661/s** | p50 5.7 ms, p99 46 ms, **10,887/s** |
| release with `inc=artist-credits+labels+recordings+release-groups`, 64 connections | p50 103 ms, p99 797 ms, 653/s | p50 6.1 ms, p99 99 ms, 10,293/s |
| recording, 64 connections | p50 99 ms, p99 707 ms, 651/s | p50 1.9 ms, p99 42 ms, **29,805/s** |
| artist, 1 connection, first 20 s | p50 65 µs, p99 0.17 ms, 13,703/s | p50 0.59 ms, p99 77 ms, 1,528/s |
| artist, 1 connection, next 30 s | p50 65 µs, p99 0.11 ms, 13,716/s | p50 79 µs, p99 37 ms, 7,189/s |
| artist, 64 connections | p50 1.5 ms, p99 2.8 ms, 43,447/s | p50 1.4 ms, p99 3.2 ms, **44,274/s** |
| url, 1 connection, next 30 s | p50 66 µs, p99 0.21 ms, 13,469/s | p50 1.3 ms, p99 106 ms, 826/s |
| url, 64 connections | p50 1.5 ms, p99 2.8 ms, 43,221/s | p50 1.5 ms, p99 15 ms, **39,904/s** |
| work, label, 64 connections (not rerun) | 44,641–44,832/s, p99 2.6 ms | |
| artist with `inc=aliases+annotation+tags+genres+ratings`, 64 connections | | p50 2.0 ms, p99 3.7 ms, **31,732/s** |
| release, the same `inc=`, 64 connections | | p50 6.6 ms, p99 70 ms, 9,454/s |
| recording, the same `inc=`, 64 connections | | p50 2.5 ms, p99 122 ms, 22,812/s |

The misc values cost a second read and parsing the document: a quarter of the throughput on artists and recordings, an eighth on releases. Before the fix, the disk read 600 MB/s for a few hundred lookups a second: 345 KB per read. After, 4 KB per read. The fix has a cost on stores that fit in memory: read-ahead used to load them in a few large reads, so their first minute of lookups is now slower (urls: 826 a second with one connection instead of 13,469, until their pages are in memory). Under load they keep their throughput, and the stores that do not fit gain 16 to 45 times: the fix stays. Warming the indexes at start (`MADV_WILLNEED`) could recover the first minute; to measure with snapshot swaps in M3. With one connection, p99 still reaches 0.4–1 s on releases and recordings after the fix, probably reclaim stalls when the cgroup is full; to look at with the server's own memory. The server holds **40 to 83 MB** of anonymous memory after these runs.

### Relationship lookups

Same setup: 2 CPUs and 4 GB of memory for the server, random MBIDs from 100,000 entities of each type with at least one relationship (fewer for artists, releases and recordings: 82,477, 83,896 and 25,902 drawn by the sampling), all 13 `-rels` asked for, after dropping the page cache. Every answer was a 200.

| `inc=` | Answer, mean (max) | 1 connection, after 20 s | 64 connections |
|---|---|---|---|
| artist, all `-rels` | 6.2 KB (530 KB) | p50 1.1 ms, p99 668 ms, 818/s | p50 6.5 ms, p99 56 ms, **9,104/s** |
| recording, all `-rels` | 2.3 KB (53 KB) | p50 3.2 ms, p99 335 ms, 345/s | p50 3.8 ms, p99 112 ms, **12,591/s** |
| recording, all `-rels` and `artist-credits` | 2.8 KB (29 KB) | p50 1.3 ms, p99 701 ms, 858/s | p50 3.5 ms, p99 28 ms, **18,039/s** |
| release, all `-rels` | 2.2 KB (44 KB) | p50 2.4 ms, p99 825 ms, 359/s | p50 8.6 ms, p99 116 ms, **5,696/s** |
| work, all `-rels` | 2.6 KB (104 KB) | p50 1.2 ms, p99 699 ms, 802/s | p50 4.1 ms, p99 42 ms, **14,410/s** |
| url, all `-rels` | 1.1 KB (41 KB) | p50 4.5 ms, p99 695 ms, 218/s | p50 50 ms, p99 158 ms, **1,451/s** |
| url, all `-rels`, the two url indexes read first | | | p50 2.7 ms, p99 10 ms, **23,616/s** (6,412/s in the first 30 s) |

With 8 GB instead of 4, artists, urls and recordings did not change (8,753/s, 1,441/s and 10,716/s at 64 connections), so memory is not what limits them. The disk is: url lookups at 1,441 a second made about 15,000 reads a second, the volume's limit, so about ten 4 KB reads per answer. Most of them are the binary search in the two indexes (the url's and its relationships', 0.57 GB each), whose lower levels are on different pages for every lookup. Read first (0.85 s), the same lookups answer 16 times as many requests a second. All indexes together are 3.3 GB, too much to keep in a 4 GB server; finding a record in one or two reads instead (interpolation search, since MBIDs are random, or a small in-memory sample of the index) would keep the format and is the next thing to try.

### Size of the `inc=` data

Measured in DuckDB on the dump's tables: per entity, the number of items and an approximate JSON size (relationship targets as `id`, `name` and `disambiguation`, so their bytes are a lower bound).

| Data | JSON in all | Entities with any | Largest for one entity |
|---|---|---|---|
| aliases | 0.39 GB | 1.4 million | 359 aliases (an artist) |
| annotation | 0.36 GB | 1.3 million | 236 KB (a release group) |
| tags (before leaving out non-positive ones) | 0.51 GB | 5.2 million | 2,405 tags (a label) |
| genres | 1.22 GB | 4.7 million | 115 genres (an artist) |
| ratings | | 1.3 million with votes | |
| relationships, from both ends | **53 GB** | 46 million | an artist with 81,396 (39 MB) |
| `recording-level-rels` of a release, if stored per release | 53 GB | 2.6 million | 44,806 (17.8 MB) |
| `work-level-rels` of a release, if stored per release | 500 GB | 2.0 million | 199,010 (82 MB) |
| linked entities, as MBIDs (16 bytes each) | 3.2 GB | | a label with 554,768 releases; an artist with 228,418 recordings |

So each group has its own store, read only when asked for, and the entity documents stay as they are: relationships alone are 53 GB of JSON, against 16.4 GB for the whole snapshot compressed, and the misc data, small per entity, would make every lookup read and parse more for values most requests do not ask for. Recording- and work-level relationships are assembled when asked for, from the recording and work relationships, never stored per release. Linked entities need the full lists, since `type=` and `status=` filter them before the 25 are taken.

## Not in M2

- XML (M4), browse and the other lookups (`discid`, `isrc`, `iswc`, `url?resource=`: M5), search (M6).
- Pulling and swapping snapshots, the container image, the public instance (M3).
- `inc=collections` on a release: collections belong to editors and are not in the dumps the snapshot uses. To decide with the oracle's answer: empty list, or a recorded difference.

## Choices

- **HTTP stack**: `axum` on `tokio`, settled in review (see [decisions](../decisions.md)). `tokio` is already used by the builder; `hyper` alone would mean writing routing, query parsing and content negotiation by hand.
- **Where `inc=` data lives**: in separate stores per group (misc data, relationships, linked entities), read only when asked for, settled by the [measurements](#measurements).
- **Sort order**: MusicBrainz sorts relationship targets and `genre/all` with an ICU collation (numbers by value, lowercase first). Reprise computes the same sort keys with `icu_collator` (ICU4X, from the Unicode Consortium; its data is compiled in), approved by the product owner on 2026-12-10. Byte order would put `Series 21` before `Series 9`.
- **Relationship targets are embedded**, as the [linked-entity decision](../decisions.md) asks: a lookup with `-rels` reads one document. Storing target MBIDs only would make the relationship stores 44 % of their size (about 7 GB less, [measured](#build)) but costs one lookup per target at request time (188 for an artist at p99, 81,396 for the largest), and cold lookups are what limits the server. The decision stands.
- **The oracle is paid**: a temporary machine running [musicbrainz-docker](https://github.com/metabrainz/musicbrainz-docker) with the dump loaded into PostgreSQL, for as long as the corpus runs. The server and the `inc=` data are built on fixtures first; the machine is created only once the corpus is ready, after the product owner's approval, like the M1 run.
