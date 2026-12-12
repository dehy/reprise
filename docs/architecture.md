# Architecture

```
 MusicBrainz dumps            temporary machine                 object storage            small server
 (twice a week)               (destroyed after the build)       (S3 API)                  (always on)
┌──────────────────┐        ┌──────────────────────────┐      ┌──────────────────┐      ┌──────────────────────┐
│ mbdump.tar.bz2   │──────▶ │ reprise-build            │────▶ │ snapshots/       │────▶ │ reprise-server       │
│ mbdump-derived   │ verify │  load → join → write     │upload│  20261205-002220/│ pull │  local disk, mmap    │──▶ /ws/2
│ mbdump-cover-art │        │  documents + search index│      │  20261209-…/     │ swap │  lookups, search     │
└──────────────────┘        └──────────────────────────┘      └──────────────────┘      └──────────────────────┘
```

Two binaries, one snapshot format in between.

## Why it can be small

The MusicBrainz mirror is big because it is a full copy of a database built for **editing**: every table and index PostgreSQL needs for edits, the edit history (`mbdump-edit` alone is 16 GB compressed), Solr indexes, and enough RAM to keep all of it warm.

[Heron](https://github.com/dehy/heron-broadcaster) only **reads**, and reads a few fixed shapes: a release or an artist by MBID with some includes, a release search and a recording search ([scope](decisions.md)). So we compute those shapes once per dump and store them compressed, in the order they are read.

Inputs, as published on 2026-12-05:

| File | Size (bzip2) | Needed for |
|---|---|---|
| `mbdump.tar.bz2` | 7 GB | Releases, artists, recordings, labels, ISRCs, relationships |
| `mbdump-derived.tar.bz2` | 510 MB | Genres (from tags) |
| `mbdump-cover-art-archive.tar.bz2` | 165 MB | The `cover-art-archive` block of releases |
| `mbdump-event-art-archive.tar.bz2`, `mbdump-edit.tar.bz2`, `mbdump-editor`, `mbdump-stats`, `mbdump-cdstubs`… | 16+ GB | **Not needed** |

Target: the snapshot (documents + search indexes) fits in **under 60 GB**, and the server answers from it with **under 2 GB of RAM** (page cache excluded). [M0](roadmap/m0-spike.md#results) built the largest parts on the 2026-12-05 dump and estimates 25–40 GB in all; the server's RAM is measured in M1. The documents with every `inc=` store took 28 GB ([M2](roadmap/m2-lookups.md#build)); with Heron's lookups only, 8.68 GB ([M2](roadmap/m2-lookups.md#herons-scope), dump of 2026-12-10). With Heron's search indexes, 35.06 GB ([M3](roadmap/m3-search.md#measurements), same dump).

## `reprise-build`

Runs on a temporary machine, twice a week, after each dump is published. It needs `tar`, `bzip2` (or the faster `lbzip2`) and `gpgv` on the machine; DuckDB is built in.

1. **Fetch and verify** the dump files listed above (`reprise-build fetch --dump latest --dir <dir>`, into `<dir>/<dump-id>/`; an interrupted fetch resumes). `gpgv` checks `SHA256SUMS.asc` against the MusicBrainz dump signing key committed in `crates/build/keys/` (fingerprint `D5E6 3B4B DCCE 1956 4294 8684 B8FC 2375 C777 580F`), then every archive is checked against `SHA256SUMS`. Nothing is loaded from a dump that fails either check.
2. **Load** (`reprise-build build --dump <dir>/<dump-id> --work <dir> --out <snapshot>`). `tar` unpacks only the tables the documents and the `inc=` data use (and `SCHEMA_SEQUENCE`), with `lbzip2` when it is installed. The builder checks the dump's `SCHEMA_SEQUENCE` and each file's column count against its own column list (`crates/build/src/tables.rs`), then loads the PostgreSQL `COPY` files into **DuckDB**, embedded and spilling to disk, decoding PostgreSQL's backslash escapes. The unpacked files are deleted once loaded.
3. **Join** them into the artist and release documents described in [compatibility](compatibility.md#documents), one query per entity type (`crates/build/sql/`), then the genre stores of the entities a release shows, and the artists' relationships to artists and urls ([snapshot format](snapshot-format.md#relationship-stores)), with their targets' short forms and MusicBrainz sort keys (`icu_collator`). Each entity is built in 16 chunks by the first hex digit of the MBID, each chunk sorted: written one after the other, the chunks are in MBID order without a merge. Then the redirects of each entity type.
4. **Write** the snapshot to a local directory, then a [`manifest.json`](snapshot-format.md#manifest) (dump id, format version, file list with size and SHA-256, entity counts). The output directory must be empty: the manifest lists every file in it.
5. **Upload** the directory to `<destination>/<dump-id>/`, the manifest last (`reprise-build upload --dir <snapshot> --to <destination>`). A snapshot without a manifest is incomplete and ignored; a dump already published is refused. The destination is a URL: `s3://<bucket>/snapshots` for object storage (credentials from the `AWS_*` environment variables, `AWS_ENDPOINT` for a provider other than AWS), or `file:///<dir>` to skip object storage entirely when the builder and the server share a machine or a disk.

The builder is deterministic: the same dump gives the same snapshot.

## Snapshot

A directory, immutable, named by dump id (`20261205-002220`):

| Part | Contents | Read by |
|---|---|---|
| **Documents** | One record per artist and release, keyed by MBID: its own fields, artist credits, genres, relationships, and the small summaries of the entities it links to. Compressed (zstd). Releases carry their media and tracks. | Lookups |
| **Redirects** | Old MBID → current MBID, for merged entities | Lookups, browse |
| **Search index** | One full-text index for releases and one for recordings, with MusicBrainz's field names for the fields Heron uses | Search |
| **Manifest** | Dump id, schema version, checksums, counts | Server start, health |

Documents are the JSON of the API's own output, compressed with zstd and a dictionary trained per entity type (M0: 6.9 GB for all releases). **Tantivy** holds the search indexes. Documents and redirects use a minimal immutable format of sorted, memory-mapped files, chosen over SQLite in [M1](roadmap/m1-builder.md#store-experiment-results).

As built in M1: documents and redirects for the 13 entity types and the manifest, 12.6 GB for the 2026-12-05 dump ([results](roadmap/m1-builder.md#real-run-results)). Since M2, only what Heron's lookups read; since M3, one Tantivy index per searched entity type, holding each hit's JSON as MusicBrainz's search server does ([snapshot format](snapshot-format.md#search-indexes)).

Its files and why each choice makes lookups fast: [Snapshot format](snapshot-format.md).

## `reprise-server`

Serves one snapshot directory, read-only, on the [`/ws/2` API](compatibility.md) (`reprise-server --snapshot <dir> --listen 127.0.0.1:8080`). HTTP is `axum` on `tokio`.

Or it follows a destination (`reprise-server --from s3://<bucket>/snapshots --data <dir>`): at start it serves the newest snapshot already in `<dir>`, or pulls one if there is none. Then, at once and every hour, it looks for a newer dump published with its manifest. It downloads that snapshot to `<dir>/<dump-id>.partial/` in 64 MB ranges, checks every file's SHA-256 against the manifest, renames the directory and opens it. Only then does it switch to it, and it deletes the other snapshots. Requests already running finish on the old snapshot, whose deleted files stay readable while they are mapped. A failed download is retried an hour later, and the server keeps serving the snapshot it has. A snapshot that downloads and checks out but does not open (one written by a newer builder, say) is deleted, so a restart does not pick it, and is not pulled again: only a newer dump is.

1. **Start**: open the manifest and check the format version and every file's size (not the checksums: those are checked once, when a snapshot is fetched). Map the artist and release stores, their redirects, the genre stores and the artists' relationship store (with random-access advice: see [snapshot format](snapshot-format.md#why-each-choice)).
2. **Request**: choose the format (`fmt=` first, then `Accept`), check the MBID, then the `inc=` values, as MusicBrainz does, in that order. Then find the MBID, through the redirects if it was merged, and read its document, the genres of the release and of what it shows only if `inc=` asks for `genres`, and an artist's relationships only if it asks for `artist-rels` or `url-rels`. Reads run on tokio's blocking threads, since a read can wait for the disk.
3. **Answer**: the stored document with its `id`, without the keys of the `inc=` values the request did not ask for, and with the genres and the relationships (of the target types asked for) it asked for. A lookup without them is not parsed: the `id` is written in front of the stored bytes. Answers are built on the blocking threads too, within a memory budget: parsing a document and writing it back takes about 10 times its size (the largest relationship document is 39 MB), so answers wait until their share of 1 GB is free, and one larger than that waits for all of it. Errors and headers as in [compatibility](compatibility.md#errors).

As built so far in M2: lookups of the 13 entity types with most `inc=` values, built before the scope became Heron's queries; M2 now removes all but artist and release lookups with Heron's `inc=` values ([progress](roadmap/m2-lookups.md#progress)). Pulling and swapping snapshots since [M4](roadmap/m4-deploy.md).
