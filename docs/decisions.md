# Locked decisions

These decisions are fixed. If one looks wrong, stop and ask instead of working around it.

| Area | Decision |
|---|---|
| Language | **Rust** for everything: builder and server. |
| Scope | **Read-only `/ws/2`**: lookups, browse, search, `discid` / `isrc` / `iswc` / `url` lookups, XML and JSON. No submissions, no collections, nothing that needs a MusicBrainz account. |
| Contract | **musicbrainz.org is the spec.** Same paths, parameters, status codes, XML (MMD 2.0 schema) and JSON shapes. Differences are bugs or are listed in [compatibility](compatibility.md#known-differences). |
| Data source | The **official full dumps** (`mbdump.tar.bz2` and `mbdump-derived.tar.bz2`), checked against their signed `SHA256SUMS`. Not the JSON dumps, not the live API. |
| Freshness | **One snapshot per dump** (twice a week). No replication packets in v1. Each response says which dump it comes from (see [compatibility](compatibility.md#headers)). |
| Build / serve split | **All the heavy work happens offline** in `reprise-build`, on a temporary machine. `reprise-server` only reads an immutable snapshot: no database server, no writes, no joins of large tables at request time. |
| Snapshot | A snapshot is **immutable and versioned by dump date**. It is published to a **destination given as a URL**: object storage through the S3 API in the reference deployment, or a plain directory on a one-machine install. A server switches to a new one atomically, keeping the old one until the switch succeeds. |
| Serving storage | The server reads its snapshot **from local disk** (memory-mapped). Object storage is where snapshots are kept and distributed, not where requests are served from. See [Hosting](hosting.md). |
| Build engine | **DuckDB**, embedded in `reprise-build` through the `duckdb` crate. Aggregations over large tables (tracks, media) run in chunks of entity ids; one query over the whole table runs out of memory. Measured in [M0](roadmap/m0-spike.md#results). |
| Document encoding | **JSON shaped like the API's JSON output, compressed with zstd and a dictionary trained per entity type.** JSON lookups need no conversion; XML is generated from the parsed document. |
| Linked entities | **Summaries of linked entities are embedded** in each document (artist credits, recordings in tracks, labels, relationship targets), so a lookup is one read. The **linked lists** of `inc=` (an artist's `releases`, a label's `releases`…) are the exception: each entity's full list of linked MBIDs is stored in MusicBrainz's order with the fields `type=` and `status=` filter on, and the 25 shown are read from their own documents. Embedding them cannot work: a label has 554,768 releases, and the filters need the whole list. Approved by the product owner on 2026-12-10; the cost of the 25 reads is measured on the real dump. |
| Document store | **A minimal immutable format** (`crates/snapshot`): compressed documents in one file, a sorted MBID → offset index searched over a memory map. Chosen over SQLite in [M1](roadmap/m1-builder.md#store-experiment-results): smaller, ten times faster at the median on cold reads. See [Snapshot format](snapshot-format.md). |
| Build order | The builder writes documents **sorted by MBID**, streaming them into the store, with no intermediate JSON files. |
| HTTP server | **`axum` on `tokio`** in `reprise-server`. Chosen for [M2](roadmap/m2-lookups.md#choices): `tokio` is already in the builder, and routing, query parsing and headers come ready-made. |
| Search | **Built into the server** with an embedded full-text index. No Solr, no Elasticsearch, no second service. |
| Hosting | Reference deployment on **Scaleway** (Paris region). Nothing in the code is Scaleway-specific: object storage is used through the S3 API. |
| Deployment | One **container image** per release (amd64 and arm64), published to GHCR. |
| License | Code **AGPL-3.0-or-later**. Data keeps the MusicBrainz licenses (CC0 / CC BY-NC-SA 3.0). |
| Independence | Not affiliated with MetaBrainz. The name never contains "MusicBrainz"; docs say "compatible with the MusicBrainz API". |
