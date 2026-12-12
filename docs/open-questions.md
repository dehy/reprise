# Open questions

Raise each one when it becomes relevant, instead of guessing.

| Question | Needed by | Notes |
|---|---|---|
| Public snapshots for other mirrors? | After 1.0 | The bucket is private (2026-12-12). Anyone could run a mirror by downloading them, but internet egress beyond 75 GB/month is billed. Maybe a public bucket with a download quota, or torrents. |
| Public instance: rate limit, caching CDN in front? | After 1.0 | MusicBrainz asks heavy users to run their own mirror; a public Reprise instance may attract that traffic. |
| Hourly replication | After 1.0 | Needs a MetaBrainz access token and a mutable store, which the design avoids. Alternative: daily rebuilds from replication-applied state. |
| Cold mode: serve from object storage with a local cache | After 1.0 | Only if someone needs a deployment with almost no disk. |
