# Architecture

```
 MusicBrainz dumps            temporary machine                 object storage            small server
 (twice a week)               (destroyed after the build)       (S3 API)                  (always on)
┌──────────────────┐        ┌──────────────────────────┐      ┌──────────────────┐      ┌──────────────────────┐
│ mbdump.tar.bz2   │──────▶ │ reprise-build            │────▶ │ snapshots/       │────▶ │ reprise-server       │
│ mbdump-derived   │ verify │  load → join → write     │upload│  20261205-002220/│ pull │  local disk, mmap    │──▶ /ws/2
│ mbdump-cover-art │        │  documents + search index│      │  20261209-…/     │ swap │  lookups/browse/search│
└──────────────────┘        └──────────────────────────┘      └──────────────────┘      └──────────────────────┘
```

Two binaries, one snapshot format in between.

## Why it can be small

The MusicBrainz mirror is big because it is a full copy of a database built for **editing**: every table and index PostgreSQL needs for edits, the edit history (`mbdump-edit` alone is 16 GB compressed), Solr indexes, and enough RAM to keep all of it warm.

The API only **reads**, and reads a few fixed shapes: an entity by MBID with some includes, a page of entities linked to another one, a search. So we compute those shapes once per dump and store them compressed, in the order they are read.

Inputs, as published on 2026-12-05:

| File | Size (bzip2) | Needed for |
|---|---|---|
| `mbdump.tar.bz2` | 7 GB | All core entities and relationships |
| `mbdump-derived.tar.bz2` | 510 MB | Tags, genres, ratings, annotations |
| `mbdump-cover-art-archive.tar.bz2` | 165 MB | The `cover-art-archive` block of releases |
| `mbdump-event-art-archive.tar.bz2` | 635 KB | The `event-art-archive` block of events |
| `mbdump-edit.tar.bz2`, `mbdump-editor`, `mbdump-stats`, `mbdump-cdstubs`… | 16+ GB | **Not needed** (CD stubs: see [open questions](open-questions.md)) |

Target: the snapshot (documents + browse indexes + search index) fits in **under 60 GB**, and the server answers from it with **under 2 GB of RAM** (page cache excluded). [M0](roadmap/m0-spike.md#results) built the largest parts on the 2026-12-05 dump and estimates 25–40 GB in all; the server's RAM is measured in M1.

## `reprise-build`

Runs on a temporary machine, twice a week, after each dump is published.

1. **Fetch and verify** the dump files listed above against `SHA256SUMS` and its signature.
2. **Load** the PostgreSQL `COPY` files (tab-separated) of the tables the API uses into **DuckDB**, embedded and spilling to disk. Aggregations over the largest tables run in chunks of entity ids ([M0](roadmap/m0-spike.md#build)).
3. **Join** them into the shapes the API reads (below), and write them in MBID order.
4. **Write** the snapshot to a local directory, then a `manifest.json` (dump date, schema version, file list with SHA-256, entity counts).
5. **Upload** the directory to object storage under `snapshots/<dump-id>/`, the manifest last. A snapshot without a manifest is incomplete and ignored.

The builder is deterministic: the same dump gives the same snapshot.

## Snapshot

A directory, immutable, named by dump id (`20261205-002220`):

| Part | Contents | Read by |
|---|---|---|
| **Documents** | One record per entity, keyed by MBID: its own fields, aliases, artist credits, tags, ratings, relationships, and the small summaries of the entities it links to. Compressed (zstd). Releases carry their media and tracks. | Lookups |
| **Redirects** | Old MBID → current MBID, for merged entities | Lookups, browse |
| **Browse indexes** | (linked entity, entity type, sort key) → MBID, in the order MusicBrainz pages them | Browse |
| **Secondary keys** | Disc ID, ISRC, ISWC, URL → MBIDs | `discid`, `isrc`, `iswc`, `url` |
| **Search index** | One full-text index per searchable entity type, with the same field names as MusicBrainz search | Search |
| **Manifest** | Dump id, schema version, checksums, counts | Server start, health |

Documents are the JSON of the API's own output, compressed with zstd and a dictionary trained per entity type (M0: 6.9 GB for all releases). **Tantivy** holds the search indexes. The key-value store for documents, redirects, browse indexes and secondary keys is chosen in M1: SQLite as tested in M0 doubled the size of release documents, so a SQLite rowid table with large pages is compared with a minimal immutable format (compressed documents in one file, a sorted MBID → offset index). See [open questions](open-questions.md).

The minimal format, implemented in `crates/snapshot` (`store` module) and under test against SQLite:

| File | Contents |
|---|---|
| `<name>.dict` | The zstd dictionary of this entity type |
| `<name>.docs` | Compressed documents, one zstd frame after the other, in MBID order |
| `<name>.idx` | One 24-byte record per document, sorted by MBID: the 16-byte MBID, then the document's end offset in `.docs` (u64, little endian). A document starts where the previous one ends |

A lookup is a binary search in the memory-mapped index and one decompression from the memory-mapped documents. The writer refuses MBIDs out of order or repeated; the reader refuses an index that is not a whole number of records or does not end where the documents end. The same input gives byte-identical files.
