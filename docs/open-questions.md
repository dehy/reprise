# Open questions

Raise each one when it becomes relevant, instead of guessing.

| Question | Needed by | Notes |
|---|---|---|
| How is the builder started twice a week? | M4 | A scheduled GitHub Actions workflow creating and deleting a Scaleway instance with the `scw` CLI, or Scaleway Serverless Jobs if their disk and RAM limits allow a build. |
| Are snapshots public? | M4 | Anyone could run a mirror by downloading them, but internet egress beyond 75 GB/month is billed. Maybe a public bucket with a download quota, or torrents. |
| Public instance: rate limit, caching CDN in front? | M4 | MusicBrainz asks heavy users to run their own mirror; a public Reprise instance may attract that traffic. |
| Search ranking: how close to Solr's? | M3 | Heron ranks and filters on MusicBrainz's scores, so they matter more than for a general mirror. Agree on an overlap metric for the oracle diff. |
| Hourly replication | After 1.0 | Needs a MetaBrainz access token and a mutable store, which the design avoids. Alternative: daily rebuilds from replication-applied state. |
| Cold mode: serve from object storage with a local cache | After 1.0 | Only if someone needs a deployment with almost no disk. |
