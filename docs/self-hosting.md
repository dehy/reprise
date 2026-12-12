# Running Reprise next to Heron

How to run `reprise-server` on the machine that runs [Heron Broadcaster](https://github.com/dehy/heron-broadcaster), in the same Docker Compose project, so that Heron's librarian sends its MusicBrainz requests to Reprise instead of musicbrainz.org.

Snapshots are not built on that machine. A scheduled workflow builds each new dump on a temporary Scaleway instance and publishes it to a private bucket ([builder](#the-builder)). The server pulls the newest snapshot from the bucket, checks it, and switches to it on its own ([architecture](architecture.md#reprise-server)).

## What it needs

Measured on the 2026-12-10 dump ([M3](roadmap/m3-search.md#measurements)):

| | |
|---|---|
| Disk | About 110 GB for Reprise's data directory: two 35 GB snapshots while switching, and room for the dumps to grow |
| Memory | 44 MB for the server itself, plus up to 1 GB while building large answers. Any free memory serves as page cache for the snapshot, and makes searches faster |
| CPU | Lookups take a few milliseconds. Searches take 23 ms at the median and up to about 1 s on 2 cores, for common titles by prolific artists |
| Network | One 35 GB download per new dump, about twice a week. Scaleway bills internet egress from the bucket beyond 75 GB a month, at €0.01/GB: about €2 a month |

Nothing listens outside Docker: only containers on Heron's network reach Reprise.

## 1. A read-only key for the bucket

The bucket is private. In the Scaleway console, in the organisation that holds the bucket:

1. **IAM → Applications → Create application**, named for example `reprise-server`.
2. **Policies → Create policy** for that application: one rule on the bucket's project, with the `ObjectStorageReadOnly` permission set.
3. **API keys → Generate API key** for that application. Set its **preferred project** to the bucket's project: Object Storage looks for buckets in the key's preferred project.

Keep the access key and the secret key for step 2.

## 2. The Reprise service

In Heron's directory, add to `.env`:

```sh
REPRISE_S3_ACCESS_KEY=<access key from step 1>
REPRISE_S3_SECRET_KEY=<secret key from step 1>
REPRISE_BUCKET=<bucket name>
```

Create the data directory, owned by the image's user (uid 10001):

```sh
sudo install -d -o 10001 -g 10001 data/reprise
```

Add the service to `docker-compose.override.yml`, next to `docker-compose.yml` (Compose reads both):

```yaml
services:
  reprise:
    image: ghcr.io/dehy/reprise:0.1
    restart: unless-stopped
    command: ["--from", "s3://${REPRISE_BUCKET:?set REPRISE_BUCKET in .env}/snapshots",
              "--data", "/data", "--listen", "0.0.0.0:8080"]
    environment:
      AWS_ACCESS_KEY_ID: ${REPRISE_S3_ACCESS_KEY:?set REPRISE_S3_ACCESS_KEY in .env}
      AWS_SECRET_ACCESS_KEY: ${REPRISE_S3_SECRET_KEY:?set REPRISE_S3_SECRET_KEY in .env}
      AWS_REGION: fr-par
      AWS_ENDPOINT: https://s3.fr-par.scw.cloud
    volumes:
      - ./data/reprise:/data
    # Background work, after the engine, like the librarian it serves.
    cpu_shares: 256
    oom_score_adj: 300
```

Start it alone first:

```sh
docker compose up -d reprise
docker compose logs -f reprise
```

The first start downloads the newest snapshot before it answers: `pulling dump <id>`, then, a few minutes later, `serving dump <id> on 0.0.0.0:8080`. Later starts serve what is on disk at once.

## 3. Point Heron at it

Add to the same `docker-compose.override.yml`:

```yaml
  heron-librarian:
    environment:
      HERON_MUSICBRAINZ_URL: http://reprise:8080/ws/2
```

and apply it:

```sh
docker compose up -d heron-librarian
```

To check an answer from inside Heron's network:

```sh
docker run --rm --network heron_default curlimages/curl -si \
  'http://reprise:8080/ws/2/artist/5b11f4ce-a62d-471e-81fc-a69a8278c7da?inc=url-rels&fmt=json'
```

The `X-Reprise-Dump` header gives the dump the answer comes from.

To go back to musicbrainz.org, remove `HERON_MUSICBRAINZ_URL` and run `docker compose up -d heron-librarian` again.

## Running it

- **New dumps.** The server checks the bucket every hour. When a newer snapshot is there, it downloads it, checks every file against the manifest, switches to it and deletes the old one. Requests still running finish on the old one. A download that fails is retried an hour later; a snapshot that does not open is skipped until a newer one comes.
- **Upgrades.** `docker compose pull reprise && docker compose up -d reprise`. The new server serves the snapshot on disk at once. A release that changes the snapshot format's major version says so in the [changelog](../CHANGELOG.md), and needs a snapshot built by the same release.
- **Logs.** `docker compose logs reprise`: each pull and switch, and any failed update.

## The builder

[`.github/workflows/snapshot.yml`](../.github/workflows/snapshot.yml) runs every morning. When MusicBrainz has published a dump that is not in the bucket yet, it:

1. starts a temporary Scaleway instance (POP2-8C-32G, 250 GB) that compiles `reprise-build`, fetches and verifies the dump, builds the snapshot and uploads it ([`scripts/build-snapshot.sh`](../scripts/build-snapshot.sh));
2. waits for the instance to report `ok` or `failed` in the bucket, and prints the end of its log;
3. deletes the instance, its IP and its volume, whatever happened;
4. keeps the two newest snapshots in the bucket.

A build takes about two hours, at €0.29 an hour: about €5 a month for two dumps a week. It can also be started by hand, for a given dump, from the Actions tab.

It needs, in the repository settings:

| Name | Kind | Value |
|---|---|---|
| `SCW_ACCESS_KEY`, `SCW_SECRET_KEY` | Secrets | An API key of an IAM application allowed `InstancesFullAccess`, `BlockStorageFullAccess` and `ObjectStorageFullAccess` on the bucket's project, with that project as its preferred project |
| `SCW_ORGANIZATION_ID`, `SCW_PROJECT_ID` | Variables | The organisation and the bucket's project |
| `REPRISE_BUCKET` | Variable | The bucket's name |

The instance receives that key in its cloud-init data, readable from the instance only, and is deleted after the build.
