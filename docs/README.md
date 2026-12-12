# Reprise documentation

Reprise serves the MusicBrainz queries [Heron Broadcaster](https://github.com/dehy/heron-broadcaster) makes, as the MusicBrainz web service (`/ws/2`) answers them, from a compact snapshot built from the MusicBrainz data dumps. See the root [README](../README.md) for the why.

These files are also published as the project site, [dehy.github.io/reprise](https://dehy.github.io/reprise/).

## Start here

| Document | Contents |
|---|---|
| [Locked decisions](decisions.md) | Choices that are fixed. Ask before going against one |
| [Roadmap](roadmap/README.md) | Milestones, in order, with their acceptance criteria |
| [Conventions](conventions.md) | How we work: milestones, code, tests, commits, releases |
| [Open questions](open-questions.md) | What is not decided yet, and when it must be |

## Design

| Document | Contents |
|---|---|
| [Architecture](architecture.md) | Builder, snapshot format, server, and how a request is answered |
| [Snapshot format](snapshot-format.md) | The files a snapshot is made of, and why a lookup reads them so fast |
| [API compatibility](compatibility.md) | Endpoints, formats, what is out of scope, how we test compatibility, known differences |
| [Hosting on Scaleway](hosting.md) | Object Storage vs File Storage vs Block Storage, the reference deployment and its cost |
| [Running Reprise next to Heron](self-hosting.md) | The server in Heron's Docker Compose project, the read key, and the scheduled builder |

## Names

| Thing | Name |
|---|---|
| Project | Reprise |
| Repository | `github.com/dehy/reprise` |
| Binaries | `reprise-build` (dump → snapshot), `reprise-server` (snapshot → HTTP) |
| Crates | `reprise-*` under `crates/` |
| Container image | `ghcr.io/dehy/reprise` |
| Site | `dehy.github.io/reprise`, built from `docs/` by `site/` |
| License | AGPL-3.0-or-later |
