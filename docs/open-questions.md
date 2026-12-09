# Open questions

Raise each one when it becomes relevant, instead of guessing.

| Question | Needed by | Notes |
|---|---|---|
| Document store: SQLite, or a custom file format? | M1 | SQLite as tested in M0 (`WITHOUT ROWID`, 4 KB pages) doubles the size of release documents. Compare a rowid table with 64 KB pages against a minimal immutable format (compressed documents + sorted MBID → offset index). Lean: the minimal format. See [M0 results](roadmap/m0-spike.md#document-stores-sqlite-without-rowid-zstd-level-3). |
| How is the builder started twice a week? | M3 | A scheduled GitHub Actions workflow creating and deleting a Scaleway instance with the `scw` CLI, or Scaleway Serverless Jobs if their disk and RAM limits allow a build. |
| Are snapshots public? | M3 | Anyone could run a mirror by downloading them, but internet egress beyond 75 GB/month is billed. Maybe a public bucket with a download quota, or torrents. |
| Public instance: rate limit, caching CDN in front? | M3 | MusicBrainz asks heavy users to run their own mirror; a public Reprise instance may attract that traffic. |
| Search on `annotation`, `cdstub`, `tag`? | M6 | CD stubs need `mbdump-cdstubs` (61 MB). Low usage; decide when M6 starts. |
| Search ranking: how close to Solr's? | M6 | Same query syntax and fields are required; same ranking is not. Agree on an overlap metric for the oracle diff. |
| Hourly replication | After 1.0 | Needs a MetaBrainz access token and a mutable store, which the design avoids. Alternative: daily rebuilds from replication-applied state. |
| Cold mode: serve from object storage with a local cache | After 1.0 | Only if someone needs a deployment with almost no disk. |
