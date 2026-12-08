# Open questions

Raise each one when it becomes relevant, instead of guessing.

| Question | Needed by | Notes |
|---|---|---|
| Build engine: DuckDB or a throwaway PostgreSQL? | M0 | DuckDB is embedded and spills to disk; PostgreSQL can reuse the official schema scripts. Measure both if DuckDB struggles. |
| Document store: SQLite, or a custom file format? | M0 | Default SQLite. A custom format only if M0 shows a clear size or speed gain. |
| Document encoding: MessagePack, bincode, rkyv, or the JSON response itself? | M0 | Storing ready-made JSON makes JSON lookups trivial but XML and `inc=` filtering harder. |
| How is the builder started twice a week? | M3 | A scheduled GitHub Actions workflow creating and deleting a Scaleway instance with the `scw` CLI, or Scaleway Serverless Jobs if their disk and RAM limits allow a build. |
| Are snapshots public? | M3 | Anyone could run a mirror by downloading them, but internet egress beyond 75 GB/month is billed. Maybe a public bucket with a download quota, or torrents. |
| Public instance: rate limit, caching CDN in front? | M3 | MusicBrainz asks heavy users to run their own mirror; a public Reprise instance may attract that traffic. |
| Search on `annotation`, `cdstub`, `tag`? | M6 | CD stubs need `mbdump-cdstubs` (61 MB). Low usage; decide when M6 starts. |
| Search ranking: how close to Solr's? | M6 | Same query syntax and fields are required; same ranking is not. Agree on an overlap metric for the oracle diff. |
| Hourly replication | After 1.0 | Needs a MetaBrainz access token and a mutable store, which the design avoids. Alternative: daily rebuilds from replication-applied state. |
| Cold mode: serve from object storage with a local cache | After 1.0 | Only if someone needs a deployment with almost no disk. |
