# M2: Lookups, JSON

`reprise-server` answers `/ws/2/<entity>/<mbid>` in JSON, with every `inc=` MusicBrainz allows, from a snapshot built by M1. A client that sends `fmt=json` or `Accept: application/json` to musicbrainz.org gets the same answer from Reprise, for the same dump. The rules are those of the [MusicBrainz API](https://musicbrainz.org/doc/MusicBrainz_API#Lookups); [compatibility](../compatibility.md) is the contract.

## Scope

1. **`reprise-server`** (binary crate): opens one snapshot directory, checks its manifest (sizes, format version), and serves it read-only. Swapping snapshots is M3.
2. **Lookups** of the 13 entity types by MBID:
   - a merged MBID answers with the current entity, through the redirects;
   - `fmt=json` and `Accept: application/json` select JSON. A request that would get XML (the default) answers `406` until M4.
3. **Every `inc=` of a lookup**, as the API documents them:
   - **subqueries**: `artist` → `recordings`, `releases`, `release-groups`, `works`; `label` → `releases`; `recording` → `releases`, `release-groups`; `release` → `labels`, `recordings`, `release-groups`; `release-group` → `releases`. At most 25 linked entities, ordered by MBID, filtered first by `type=` and `status=` where the API allows them;
   - **switches on subqueries**: `artist-credits`, `media`, `discids`, `isrcs`, `various-artists`;
   - **misc**: `aliases`, `annotation`, `tags`, `ratings`, `genres`;
   - **relationships**: the 13 `<entity>-rels`, and `recording-level-rels`, `release-group-level-rels`, `work-level-rels`.
4. **`/ws/2/genre/all`**, with `limit` and `offset`, and its `fmt=txt` form.
5. **Errors** as MusicBrainz sends them, status and body: malformed MBID, unknown MBID, an `inc=` the entity does not allow, an authenticated `inc=` (`user-tags`, `user-ratings`, `user-genres`, `user-collections`).
6. **Headers**: `X-Reprise-Dump`, `ETag` from the dump id, `Cache-Control`.
7. **Builder**: the data the `inc=` values need (aliases, annotations, tags, genres, ratings, relationships, linked entities), in the snapshot format, documented in [snapshot format](../snapshot-format.md).
8. **Oracle and corpus** (see [How we test it](../compatibility.md#how-we-test-it)): a MusicBrainz mirror loaded with the same dump as the snapshot under test, and a corpus of lookups. For each entity type: random MBIDs, every allowed `inc=` alone and the common combinations, and the edge cases (merged MBIDs, Various Artists, a release with hundreds of tracks, entities without any optional field, non-Latin scripts).

## Acceptance criteria

- [ ] The corpus answers the same on Reprise and on the oracle, after normalising what may legitimately differ (key order, lists MusicBrainz calls unordered, like aliases). Every other difference is fixed or recorded in [known differences](../compatibility.md#known-differences).
- [ ] The derived values listed in [compatibility](../compatibility.md#documents) are confirmed against the oracle, or corrected.
- [ ] Every error case of the scope has a test that checks status and body against a recorded oracle response.
- [ ] CI starts the server on the fixture snapshot and checks a lookup of each entity type, a merged MBID and each error case.
- [ ] Measured on the real snapshot, on the machine shape of the reference deployment: lookup latency p50 and p99 with and without `inc=`, throughput, and the server's anonymous memory under load. The README's targets are confirmed or corrected.
- [ ] `docs/architecture.md` describes the server as built.

## Progress

1. **Server and `inc=` checks** (done): `reprise-server` serves the 13 lookups, merged MBIDs, `genre/all`, the errors and the headers. It accepts and refuses `inc=` values exactly as musicbrainz.org did on 2026-12-10 ([lookups](../compatibility.md#lookups)): about 80 throttled requests with an unknown MBID, since MusicBrainz checks `inc=` before the lookup. Releases answer `artist-credits`, `labels`, `media`, `recordings` and `release-groups`; recordings and release groups answer `artist-credits`. The other values answer 501 for now. The builder now adds a medium's `id`, a track's recording `first-release-date`, an artist credit's `country`, and the `artist-credit` of recordings and release groups: snapshots built by M1 lack them and must be rebuilt.
2. **`inc=` tables** (in progress): the builder loads the alias, annotation, tag and rating tables of every entity type that has them (52 more tables, all of the same layout per entity type). Where their data goes in the snapshot is decided by the measurements below.

## Not in M2

- XML (M4), browse and the other lookups (`discid`, `isrc`, `iswc`, `url?resource=`: M5), search (M6).
- Pulling and swapping snapshots, the container image, the public instance (M3).
- `inc=collections` on a release: collections belong to editors and are not in the dumps the snapshot uses. To decide with the oracle's answer: empty list, or a recorded difference.

## Choices

- **HTTP stack**: `axum` on `tokio`, settled in review (see [decisions](../decisions.md)). `tokio` is already used by the builder; `hyper` alone would mean writing routing, query parsing and content negotiation by hand.
- **Where `inc=` data lives**: in each entity's document, which the server trims to what was asked for, or in separate stores per group (relationships, aliases and tags, linked entities), read only when asked for. Separate stores keep the common lookup small: some entities have thousands of relationships. To decide by measuring both on the real dump, as in M1.
- **The oracle is paid**: a temporary machine running [musicbrainz-docker](https://github.com/metabrainz/musicbrainz-docker) with the dump loaded into PostgreSQL, for as long as the corpus runs. The server and the `inc=` data are built on fixtures first; the machine is created only once the corpus is ready, after the product owner's approval, like the M1 run.
