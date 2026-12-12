# M4: First deployment

Heron Broadcaster points its MusicBrainz base URL at a Reprise test instance on Scaleway, and that instance stays fresh without anyone touching it: a new snapshot is built after each dump, and the server pulls it and switches to it on its own.

Draft written on 2026-12-11. The [questions for the owner](#questions-for-the-owner) block the parts that cost money or face the outside; nothing is deployed before they are answered.

## Scope

1. **Container image**: one image holding `reprise-server` and `reprise-build`, built by CI and published to `ghcr.io/dehy/reprise` for amd64 and arm64 on each `vX.Y.Z` tag ([conventions](../conventions.md#releases)). It runs as a non-root user and sets `MALLOC_ARENA_MAX=2`, which keeps the server within its memory budget on large releases ([M2](m2-lookups.md#herons-scope)).
2. **Pull and swap**: `reprise-server --from <destination> --data <dir>` finds the newest complete snapshot at the destination, the same URL the builder uploads to (`s3://…` or `file:///…`). Complete means a manifest whose format major version the server knows. The server downloads that snapshot to `<dir>/<dump-id>.partial/` and checks every file's size and hash against the manifest. It renames the directory, opens it, and only then switches requests to it. Requests already running finish on the old snapshot, which is deleted afterwards; the server keeps at most two. It checks the destination at start and then every hour. Without `--from`, the server serves `--snapshot <dir>` as today.
3. **Scheduled build**: twice a week, after each new dump, a temporary instance runs `reprise-build` from the image and uploads the snapshot, then deletes itself. How it is started is an [open question](../open-questions.md); the proposal is a scheduled GitHub Actions workflow that creates the instance with the `scw` CLI and a start-up script. Builds take about an hour ([M3](m3-search.md#measurements)).
4. **Test instance**: one small Scaleway instance runs the image with `--from` pointed at the bucket. Its disk holds two snapshots and a download in progress. Heron is pointed at it once the acceptance criteria below are met.

## Acceptance criteria

- [ ] A tag publishes an image for amd64 and arm64. The image starts on the fixtures and answers the smoke test (`scripts/smoke.sh` against the container).
- [ ] The server switches to a newer snapshot while under load. No request fails during the switch, and the [`X-Reprise-Dump` header](../compatibility.md#headers) and the `ETag` change with it. Tested on fixtures, then once on the real bucket.
- [ ] A truncated or corrupted download is refused, and the server keeps serving the old snapshot.
- [ ] Two scheduled builds in a row run without anyone touching them, and each leaves no instance, IP or volume behind.
- [ ] Measured on the test instance: time to pull a snapshot from the bucket, disk at peak, memory, and Heron's lookups and searches p50 and p99.
- [ ] Heron runs against the test instance for a week; its errors are triaged into bugs or [known differences](../compatibility.md#known-differences).

## Progress

1. **Pull and swap** (done): `reprise-server --from <destination> --data <dir>`, as described in [architecture](../architecture.md#reprise-server). Tests on a `file:///` destination cover the newest complete snapshot, a snapshot still uploading (no manifest), a corrupt file, a dump id that is not one, the swap (other snapshots and downloads deleted, other directories kept) and a snapshot that does not open (deleted, not pulled again). On the fixtures, with requests every 5 ms, the server answered from the old dump, pulled the new one, switched and deleted the old one, and every request it received got an answer.

## Sizes to plan with

From [M3's measurements](m3-search.md#measurements) on the 2026-12-10 dump:

| | |
|---|---|
| Snapshot | 35.06 GB |
| Server disk: two snapshots plus one download | about 110 GB |
| Server memory | 44 MB measured after the search benchmark; answers being built share a 1 GB budget ([architecture](../architecture.md)); the rest is page cache |
| Build | 61 min on 8 vCPU and 32 GB, 118 GB of disk at peak |
| Download from the bucket | about 6.5 min at the 90 MB/s measured for uploads in [M1](m1-builder.md#real-run-results), to be measured |

## Questions for the owner

1. **Test instance size and monthly budget.** Searches are the expensive part: on 2 cores the cold p99 was about 1 s ([M3](m3-search.md#measurements)). A 2-vCPU instance with 4 GB of RAM and about 110 GB of block storage matches the [reference deployment](../hosting.md#reference-deployment). Is that the size, and what monthly budget does it get?
2. **Who can reach it?** Only Heron (a firewall rule or a shared secret in a header), or anyone? A public instance needs the rate limit from the [open questions](../open-questions.md).
3. **Starting the builder**: the GitHub Actions workflow above needs a Scaleway API key stored as a repository secret, limited to creating and deleting instances in one project.
4. **First release**: publishing the image needs a `v0.1.0` tag on `main`, so the M2 and M3 branches merged first.
5. **The bucket**: private, or public so others can run a mirror? This is the [open question](../open-questions.md) on egress costs.

## Not in M4

- Several servers behind a load balancer, a CDN, or autoscaling.
- Hourly replication, and serving straight from object storage ([open questions](../open-questions.md)).
