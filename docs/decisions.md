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
| Snapshot | A snapshot is **immutable and versioned by dump date**. It is published to object storage, and a server switches to a new one atomically, keeping the old one until the switch succeeds. |
| Serving storage | The server reads its snapshot **from local disk** (memory-mapped). Object storage is where snapshots are kept and distributed, not where requests are served from. See [Hosting](hosting.md). |
| Search | **Built into the server** with an embedded full-text index. No Solr, no Elasticsearch, no second service. |
| Hosting | Reference deployment on **Scaleway** (Paris region). Nothing in the code is Scaleway-specific: object storage is used through the S3 API. |
| Deployment | One **container image** per release (amd64 and arm64), published to GHCR. |
| License | Code **AGPL-3.0-or-later**. Data keeps the MusicBrainz licenses (CC0 / CC BY-NC-SA 3.0). |
| Independence | Not affiliated with MetaBrainz. The name never contains "MusicBrainz"; docs say "compatible with the MusicBrainz API". |
