# Hosting on Scaleway

The reference deployment runs on Scaleway, Paris region. Nothing in the code is Scaleway-specific: snapshots go through the S3 API, and the server is a container.

## Which storage for what

| | Object Storage | File Storage | Block Storage / local SSD |
|---|---|---|---|
| What it is | S3 API, HTTP requests | Managed network file system | A disk attached to one instance |
| Latency per read | Milliseconds to tens of milliseconds (one HTTP request) | Network round trip per uncached read | Sub-millisecond |
| Fits random reads of a mmap'd index | No | Poorly | **Yes** |
| Shared by several servers | Yes | Yes | No |
| Price (Dec 2026) | ~€0.015/GB/month (Standard, multi-AZ); **requests and ingress free**; 75 GB/month internet egress free, then €0.01/GB | Public beta, Paris only, 25 GB – 50 TB; price to check | See the pricing page |
| **Our use** | **Keep and distribute snapshots** | **Not used** | **Serve requests** |

### Why not serve from Object Storage, as the question was asked

Every lookup reads a few small pages of an index and a document. From local disk that is microseconds. From object storage each read is an HTTP request: a lookup would cost one to three round trips (tens of milliseconds), and a search, which jumps around a full-text index, dozens. Object storage has no request fees at Scaleway, so this is about latency, not cost.

So object storage is the **source of truth** for snapshots (cheap, durable, shared by every server and by anyone who wants to run a mirror), and each server keeps **one local copy** on its own disk.

### Why not File Storage

It solves sharing one writable file system between several machines. We have nothing to share that object storage does not already share, our data is read-only, and a network file system under a memory-mapped index brings back the latency problem above. It is also still in public beta.

### Can a deployment skip object storage?

Yes. The builder writes to a destination given as a URL, and a local directory (`file:///data/snapshots`) works as well as a bucket (`s3://<bucket>/snapshots`): the same code handles both. A one-machine install builds into a directory and serves from it, at the price of about 120 GB of free disk during a build (dump, DuckDB files and the new snapshot: 118 GB at peak on the 2026-12-10 dump, [M3](roadmap/m3-search.md#measurements)) and a build competing with the server for CPU and memory.

The reference deployment keeps the bucket, for about €1 a month: the builder can be destroyed as soon as it has uploaded, a failed build never touches the snapshot servers are using, several servers pull the same snapshot, and others can run a mirror without building.

### Could the server read object storage directly?

Later, maybe, for very small or cold deployments: snapshots are immutable, so the server could fetch pages with HTTP range requests and keep a bounded local cache (the way SQLite-over-HTTP projects do). That trades latency for disk. It is listed in [open questions](open-questions.md), not planned.

## Reference deployment

| Part | Shape | Notes |
|---|---|---|
| Bucket | One private Object Storage bucket, Paris, in its own project | `snapshots/<dump-id>/`; the builder workflow keeps the last 2 snapshots |
| Server | Next to Heron, on Heron's machine ([self-hosting](self-hosting.md)); or one small instance: 2 vCPU, 4 GB RAM, disk sized for **two** snapshots | Two so a new snapshot is downloaded before the old one is dropped. More RAM only means more page cache |
| Builder | A temporary POP2-8C-32G instance with 250 GB, after each dump, deleted when the build is uploaded | Started by a GitHub Actions workflow ([builder](self-hosting.md#the-builder)) |

Traffic between an instance and a bucket in the same region is not billed as internet egress; only users downloading snapshots from outside are.

Rough monthly cost, to be measured: two 35 GB snapshots in the bucket ≈ €1 ([M3](roadmap/m3-search.md#measurements)), about €5 of builder instance (two hours per dump at €0.29 an hour), and, for a server outside Scaleway, about €2 of egress (35 GB per dump beyond the 75 GB free each month).

## Sources

- [Scaleway storage pricing](https://www.scaleway.com/en/pricing/storage/)
- [Scaleway File Storage](https://www.scaleway.com/en/file-storage/)
- [MusicBrainz full export directory](https://data.metabrainz.org/pub/musicbrainz/data/fullexport/)
