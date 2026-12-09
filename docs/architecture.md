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

What stays out of documents: anything unbounded. An artist does not embed its releases (some have tens of thousands): `inc=releases` on a lookup and browse requests read the browse indexes instead, with MusicBrainz's own limits (25 linked entities on a lookup).

## `reprise-server`

One process, `axum` on `tokio`.

- **Start**: read the configured snapshot directory, check the manifest, open the stores, then listen. If no local snapshot is present, download the newest complete one from object storage first.
- **Lookup**: resolve redirects, read one document, keep the parts asked for by `inc=`, serialise to XML or JSON. Expected cost: a few page reads and one decompression.
- **Browse**: range scan on a browse index (`offset`, `limit` ≤ 100), then one document read per result.
- **Search**: parse the Lucene query, run it on the entity's index, read the matching documents, return them with `score`, `count` and `offset` like MusicBrainz.
- **Update**: a background task polls object storage for a newer complete snapshot, downloads it next to the current one, opens and checks it, swaps it in atomically, then deletes the old one. Requests in flight finish on the old snapshot.
- **Operations**: `/health` (snapshot loaded), `/metrics` (Prometheus: requests, latency, snapshot age), structured logs with `tracing`.

Optional, off by default: a per-IP rate limit for public deployments.

## Not in this design (yet)

- **Hourly replication.** MusicBrainz publishes hourly replication packets. Applying them needs a mutable store, which this design avoids on purpose. Revisit after 1.0 ([open questions](open-questions.md)).
- **Serving straight from object storage**, without a local copy. Possible later as a "cold" mode with a local cache; see [Hosting](hosting.md#could-the-server-read-object-storage-directly).
