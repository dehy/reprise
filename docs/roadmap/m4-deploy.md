# M4: First deployment

Heron Broadcaster points its MusicBrainz base URL at a Reprise running next to it, and that Reprise stays fresh without anyone touching it: a new snapshot is built after each dump, and the server pulls it and switches to it on its own.

Drafted on 2026-12-11; the owner's [decisions](#decisions) of 2026-12-12 replaced its questions.

## Scope

1. **Container image**: one image holding `reprise-server` and `reprise-build`, built by CI and published to `ghcr.io/dehy/reprise` for amd64 and arm64 on each `vX.Y.Z` tag ([conventions](../conventions.md#releases)). It runs as a non-root user and sets `MALLOC_ARENA_MAX=2`, which keeps the server within its memory budget on large releases ([M2](m2-lookups.md#herons-scope)).
2. **Pull and swap**: `reprise-server --from <destination> --data <dir>` finds the newest complete snapshot at the destination, the same URL the builder uploads to (`s3://…` or `file:///…`). Complete means a manifest whose format major version the server knows. The server downloads that snapshot to `<dir>/<dump-id>.partial/` and checks every file's size and hash against the manifest. It renames the directory, opens it, and only then switches requests to it. Requests already running finish on the old snapshot, which is deleted afterwards; the server keeps at most two. It checks the destination at start and then every hour. Without `--from`, the server serves `--snapshot <dir>` as today.
3. **Scheduled build**: a GitHub Actions workflow checks every day for a new dump. For each one, it starts a temporary Scaleway instance with the `scw` CLI, which compiles `reprise-build`, builds the snapshot and uploads it to a private bucket; the workflow then deletes the instance and keeps the two newest snapshots ([builder](../self-hosting.md#the-builder)). Builds take about an hour ([M3](m3-search.md#measurements)).
4. **Next to Heron**: the owner runs the image in Heron's Docker Compose project, on Heron's machine, with `--from` pointed at the bucket and no port published outside Docker ([self-hosting](../self-hosting.md)). Heron is pointed at it once the acceptance criteria below are met.

## Acceptance criteria

- [ ] A tag publishes an image for amd64 and arm64. The image starts on the fixtures and answers the smoke test (`scripts/smoke.sh` against the container).
- [ ] The server switches to a newer snapshot while under load. No request fails during the switch, and the [`X-Reprise-Dump` header](../compatibility.md#headers) and the `ETag` change with it. Tested on fixtures, then once on the real bucket.
- [ ] A truncated or corrupted download is refused, and the server keeps serving the old snapshot.
- [ ] Two scheduled builds in a row run without anyone touching them, and each leaves no instance, IP or volume behind.
- [ ] Measured on the owner's machine: time to pull a snapshot from the bucket, disk at peak, memory, and Heron's lookups and searches p50 and p99.
- [ ] Heron runs against it for a week; its errors are triaged into bugs or [known differences](../compatibility.md#known-differences).

## Progress

1. **Pull and swap** (done): `reprise-server --from <destination> --data <dir>`, as described in [architecture](../architecture.md#reprise-server). Tests on a `file:///` destination cover the newest complete snapshot, a snapshot still uploading (no manifest), a corrupt file, a dump id that is not one, the swap (other snapshots and downloads deleted, other directories kept) and a snapshot that does not open (deleted, not pulled again). On the fixtures, with requests every 5 ms, the server answered from the old dump, pulled the new one, switched and deleted the old one, and every request it received got an answer.
2. **Image and release** (2026-12-12): a `Dockerfile` with both binaries, running as uid 10001 with `MALLOC_ARENA_MAX=2`, base images pinned by digest; `.github/workflows/release.yml` builds it natively for amd64 and arm64 on each `vX.Y.Z` tag, publishes it to `ghcr.io/dehy/reprise` and creates the GitHub release from the changelog. First release: `v0.1.0`.
3. **Builder** (2026-12-12): a private bucket in its own Scaleway project; an IAM application allowed instances, block storage and object storage in that project only, its key stored as repository secrets; `.github/workflows/snapshot.yml` and `scripts/build-snapshot.sh`.
4. **Self-hosting guide**: [Running Reprise next to Heron](../self-hosting.md).

## Sizes to plan with

From [M3's measurements](m3-search.md#measurements) on the 2026-12-10 dump:

| | |
|---|---|
| Snapshot | 35.06 GB |
| Server disk: two snapshots plus one download | about 110 GB |
| Server memory | 44 MB measured after the search benchmark; answers being built share a 1 GB budget ([architecture](../architecture.md)); the rest is page cache |
| Build | 61 min on 8 vCPU and 32 GB, 118 GB of disk at peak |
| Download from the bucket | about 6.5 min at the 90 MB/s measured for uploads in [M1](m1-builder.md#real-run-results), to be measured |

## Decisions

Taken by the owner on 2026-12-12:

1. **Where it runs**: on the owner's own machine, next to Heron, instead of a Scaleway test instance. The owner deploys it.
2. **Who can reach it**: only Heron, through Docker's network; no port is published, so no rate limit is needed.
3. **The builder**: a temporary Scaleway instance started by GitHub Actions, about €5 a month.
4. **First release**: `v0.1.0`, once M2 to M4's first parts are merged.
5. **The bucket**: private. The server reads it with a read-only key the owner creates.

## Not in M4

- Several servers behind a load balancer, a CDN, or autoscaling.
- Hourly replication, and serving straight from object storage ([open questions](../open-questions.md)).
