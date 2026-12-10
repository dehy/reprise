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

Target: the snapshot (documents + browse indexes + search index) fits in **under 60 GB**, and the server answers from it with **under 2 GB of RAM** (page cache excluded). [M0](roadmap/m0-spike.md#results) built the largest parts on the 2026-12-05 dump and estimates 25–40 GB in all; the server's RAM is measured in M1. The documents with every `inc=` store already take 28 GB ([M2](roadmap/m2-lookups.md#build)), so the estimate is low; browse and search indexes are still to come.

## `reprise-build`

Runs on a temporary machine, twice a week, after each dump is published. It needs `tar`, `bzip2` (or the faster `lbzip2`) and `gpgv` on the machine; DuckDB is built in.

1. **Fetch and verify** the dump files listed above (`reprise-build fetch --dump latest --dir <dir>`, into `<dir>/<dump-id>/`; an interrupted fetch resumes). `gpgv` checks `SHA256SUMS.asc` against the MusicBrainz dump signing key committed in `crates/build/keys/` (fingerprint `D5E6 3B4B DCCE 1956 4294 8684 B8FC 2375 C777 580F`), then every archive is checked against `SHA256SUMS`. Nothing is loaded from a dump that fails either check.
2. **Load** (`reprise-build build --dump <dir>/<dump-id> --work <dir> --out <snapshot>`). `tar` unpacks only the 216 tables the documents and the `inc=` data use (and `SCHEMA_SEQUENCE`), with `lbzip2` when it is installed. The dump leaves empty tables out (20 link tables in the 2026-12-05 dump): a missing link table is loaded as empty. The builder checks the dump's `SCHEMA_SEQUENCE` and each file's column count against its own column list (`crates/build/src/tables.rs`), then loads the PostgreSQL `COPY` files into **DuckDB**, embedded and spilling to disk, decoding PostgreSQL's backslash escapes. The unpacked files are deleted once loaded.
3. **Join** them into the documents described in [compatibility](compatibility.md#documents), one query per entity type (`crates/build/sql/`), then the misc and relationship stores ([snapshot format](snapshot-format.md#relationship-stores)). Relationships are first gathered from the 91 relationship tables, seen from both ends, with their targets' short forms and MusicBrainz sort keys (`icu_collator`). Each entity is built in 16 chunks by the first hex digit of the MBID, each chunk sorted: written one after the other, the chunks are in MBID order without a merge. Then the redirects of each entity type.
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

## `reprise-server`

Serves one snapshot directory, read-only, on the [`/ws/2` API](compatibility.md) (`reprise-server --snapshot <dir> --listen 127.0.0.1:8080`). HTTP is `axum` on `tokio`.

1. **Start**: open the manifest and check the format version and every file's size (not the checksums: those are checked once, when a snapshot is fetched). Map the store, the redirects, the misc store and the relationship store of each entity type (with random-access advice: see [snapshot format](snapshot-format.md#why-each-choice)), and load the genre names for `/ws/2/genre/all`.
2. **Request**: choose the format (`fmt=` first, then `Accept`), check the MBID, then the `inc=` values, as MusicBrainz does, in that order. Then find the MBID, through the redirects if it was merged, and read its document, its misc document only if `inc=` asks for aliases, annotation, tags, genres or ratings, and its relationships only if it asks for a `-rels` value; the `-level-rels` values then read the relationships of the release group, recordings and works the answer names. Reads run on tokio's blocking threads, since a read can wait for the disk.
3. **Answer**: the stored document with its `id`, without the keys of the `inc=` values the request did not ask for, and with the misc keys and the relationships (of the target types asked for) it asked for. A lookup without them is not parsed: the `id` is written in front of the stored bytes. Answers are built on the blocking threads too, within a memory budget: parsing a document and writing it back takes about 10 times its size (the largest relationship document is 39 MB), so answers wait until their share of 1 GB is free, and one larger than that waits for all of it; each document a `-level-rels` value reads adds its share. Errors and headers as in [compatibility](compatibility.md#errors).

As built so far in M2: lookups of the 13 entity types without `inc=`, with `aliases`, `annotation`, `tags`, `genres`, `ratings` and the 13 `<entity>-rels`, releases with `artist-credits`, `labels`, `media`, `recordings` and `release-groups`, `genre/all`, errors and headers. The other `inc=` values answer 501 until the builder makes their data. Swapping to a newer snapshot comes with M3.
