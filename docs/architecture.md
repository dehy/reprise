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

Runs on a temporary machine, twice a week, after each dump is published. It needs `tar`, `bzip2` (or the faster `lbzip2`) and `gpgv` on the machine; DuckDB is built in.

1. **Fetch and verify** the dump files listed above (`reprise-build fetch --dump latest --dir <dir>`, into `<dir>/<dump-id>/`; an interrupted fetch resumes). `gpgv` checks `SHA256SUMS.asc` against the MusicBrainz dump signing key committed in `crates/build/keys/` (fingerprint `D5E6 3B4B DCCE 1956 4294 8684 B8FC 2375 C777 580F`), then every archive is checked against `SHA256SUMS`. Nothing is loaded from a dump that fails either check.
2. **Load** (`reprise-build build --dump <dir>/<dump-id> --work <dir> --out <snapshot>`). `tar` unpacks only the 67 tables the documents use, with `lbzip2` when it is installed. The builder checks the dump's `SCHEMA_SEQUENCE` and each file's column count against its own column list (`crates/build/src/tables.rs`), then loads the PostgreSQL `COPY` files into **DuckDB**, embedded and spilling to disk, decoding PostgreSQL's backslash escapes. The unpacked files are deleted once loaded.
3. **Join** them into the documents described in [compatibility](compatibility.md#documents), one query per entity type (`crates/build/sql/`). Each entity is built in 16 chunks by the first hex digit of the MBID, each chunk sorted: written one after the other, the chunks are in MBID order without a merge. Then the redirects of each entity type.
4. **Write** the snapshot to a local directory, then a [`manifest.json`](snapshot-format.md#manifest) (dump id, format version, file list with size and SHA-256, entity counts). The output directory must be empty: the manifest lists every file in it.
5. **Upload** the directory to `<destination>/<dump-id>/`, the manifest last (`reprise-build upload --dir <snapshot> --to <destination>`). A snapshot without a manifest is incomplete and ignored; a dump already published is refused. The destination is a URL: `s3://<bucket>/snapshots` for object storage (credentials from the `AWS_*` environment variables, `AWS_ENDPOINT` for a provider other than AWS), or `file:///<dir>` to skip object storage entirely when the builder and the server share a machine or a disk.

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

Documents are the JSON of the API's own output, compressed with zstd and a dictionary trained per entity type (M0: 6.9 GB for all releases). **Tantivy** holds the search indexes. Documents, redirects, browse indexes and secondary keys use a minimal immutable format of sorted, memory-mapped files, chosen over SQLite in [M1](roadmap/m1-builder.md#store-experiment-results).

As built in M1: documents and redirects for the 13 entity types and the manifest, 12.6 GB for the 2026-12-05 dump ([results](roadmap/m1-builder.md#real-run-results)). Browse indexes, secondary keys and search indexes come with M5 and M6.

Its files and why each choice makes lookups fast: [Snapshot format](snapshot-format.md).
