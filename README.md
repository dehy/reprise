# Reprise

**A lightweight, read-only server for the [MusicBrainz](https://musicbrainz.org) queries [Heron Broadcaster](https://github.com/dehy/heron-broadcaster) makes, answering them as the MusicBrainz web service (`/ws/2`) does. Written in Rust.**

*Reprise*: a passage played again. Reprise plays the MusicBrainz API again, from the MusicBrainz data dumps, on a fraction of the hardware.

> **Status: design.** Nothing runs yet. The [roadmap](docs/roadmap/README.md) says what comes next.
>
> Reprise is an independent project. It is not affiliated with or endorsed by the MetaBrainz Foundation. MusicBrainz is a trademark of the MetaBrainz Foundation.

## Why

Running your own MusicBrainz mirror today ([musicbrainz-docker](https://github.com/metabrainz/musicbrainz-docker)) means PostgreSQL, Solr, Redis and the Perl server: about **350 GB of disk and 16 GB of RAM**. The public service at musicbrainz.org is rate limited to one request per second.

[Heron Broadcaster](https://github.com/dehy/heron-broadcaster) identifies a radio library's tracks against MusicBrainz, one request per second at most. Reprise is its companion: it serves the six kinds of requests Heron sends, with the same answers as musicbrainz.org for the same dump, so Heron only changes its base URL.

Heron only **reads**. Reading needs neither a relational database that accepts edits nor a full edit history. Reprise:

1. **builds** an immutable, compact, read-optimised snapshot from each twice-weekly MusicBrainz dump, once, on a temporary machine;
2. **stores** it in object storage;
3. **serves** `/ws/2` from that snapshot with a single small Rust binary.

Targets: **under 60 GB of disk and 2 GB of RAM** for the server, single-digit millisecond lookups. With Heron's lookups only, the snapshot is 8.7 GB and lookups take a few milliseconds at the median; the server's memory stays under 0.7 GB except on the largest releases, where it reached 2.8 GB ([M2](docs/roadmap/m2-lookups.md#herons-scope), dump of 2026-12-10). [M0](docs/roadmap/m0-spike.md#results) measured part of a snapshot on a real dump: about 25–40 GB of disk expected in all, lookups well under 5 ms; server RAM is still to be measured (M1).

## What it covers

| | |
|---|---|
| Release lookups | `/ws/2/release/<mbid>?inc=…` with `artist-credits`, `labels`, `recordings`, `isrcs`, `genres`, `release-groups` |
| Artist lookups | `/ws/2/artist/<mbid>?inc=…` with `artist-rels`, `url-rels` |
| Release search | `/ws/2/release?query=…` on `release` and `artist` |
| Recording search | `/ws/2/recording?query=…` on `recording`, `artist`, `release`, `status`, `primarytype`, `comment`, `rgid`, `reid` |
| Format | JSON (`fmt=json` or `Accept: application/json`) |
| Not covered | Everything else: other entity types and `inc=` values, browse, XML, cover art, submissions, anything that needs a MusicBrainz account |

Details: [API compatibility](docs/compatibility.md).

## Documentation

Start with [docs/README.md](docs/README.md), or read it on the site: [dehy.github.io/reprise](https://dehy.github.io/reprise/).

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Security issues: [SECURITY.md](SECURITY.md).

## License

Code: [GNU AGPL v3.0 or later](LICENSE).

Data served by Reprise comes from the MusicBrainz dumps and keeps their licenses: core data is [CC0](https://creativecommons.org/publicdomain/zero/1.0/), supplementary data (tags, ratings, annotations…) is [CC BY-NC-SA 3.0](https://creativecommons.org/licenses/by-nc-sa/3.0/). See [MusicBrainz License](https://musicbrainz.org/doc/About/Data_License). If you use MusicBrainz data commercially, please [support MetaBrainz](https://metabrainz.org/supporters).
