# Changelog

All notable changes are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.1.0] - 2026-12-12

First release: the MusicBrainz requests Heron Broadcaster makes, served from a snapshot of the MusicBrainz data dumps.

### Added

- `reprise-build`: fetches a full MusicBrainz dump and checks its signature, builds a snapshot (format 2.1) and publishes it to an S3 bucket or a directory, its manifest last.
- `reprise-server`: Heron's release and artist lookups (`/ws/2/release/<mbid>`, `/ws/2/artist/<mbid>` with the `inc=` values Heron sends), in JSON, with MusicBrainz's errors and merged MBIDs. Any other request answers `501`.
- Release and recording search (`/ws/2/release?query=…`, `/ws/2/recording?query=…`) on the fields and query forms Heron sends, with hits in MusicBrainz's shape. Scores and order come from Reprise's own index: they only have to lead Heron to the same choices ([compatibility](docs/compatibility.md#searches)).
- `reprise-server --from <bucket> --data <dir>`: pulls the newest snapshot, checks it against its manifest and switches to it without stopping, every hour.
- Container image `ghcr.io/dehy/reprise` for amd64 and arm64, and a guide to run it next to Heron ([self-hosting](docs/self-hosting.md)).
- A scheduled workflow that builds each new dump on a temporary Scaleway instance and publishes it to a private bucket.
- Design documentation: architecture, snapshot format, API compatibility, hosting, roadmap.

[Unreleased]: https://github.com/dehy/reprise/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/dehy/reprise/releases/tag/v0.1.0
