# API compatibility

**musicbrainz.org is the spec.** A client that works against `https://musicbrainz.org/ws/2/` must work against Reprise by changing only the base URL.

References: [MusicBrainz API](https://musicbrainz.org/doc/MusicBrainz_API), [Search](https://musicbrainz.org/doc/MusicBrainz_API/Search), [MMD schema](https://github.com/metabrainz/mmd-schema) (XML).

## Entities

`area`, `artist`, `event`, `genre`, `instrument`, `label`, `place`, `recording`, `release`, `release-group`, `series`, `work`, `url`.

## Endpoints

| Request | Example | Milestone |
|---|---|---|
| Lookup | `/ws/2/release/<mbid>?inc=artist-credits+labels+recordings` | M2 (JSON), M4 (XML) |
| Browse | `/ws/2/release?artist=<mbid>&limit=100&offset=200` | M5 |
| Non-MBID lookups | `/ws/2/discid/<id>`, `/ws/2/isrc/<isrc>`, `/ws/2/iswc/<iswc>`, `/ws/2/url?resource=<url>` | M5 |
| Search | `/ws/2/artist?query=artist:radiohead AND country:GB` | M6 |
| Genres | `/ws/2/genre/all` | M2 |

Behaviour to match, not only data:

- `inc=` values allowed per entity and request type; an invalid one gives MusicBrainz's 400 error.
- MBIDs of merged entities answer with the current entity.
- Default and maximum `limit` (25 and 100), `offset`, and the counts returned (`release-count`, `count`…).
- Ordering of browse results and of lists inside documents.
- Status codes and error bodies (`400`, `404`, `503`).
- Format negotiation: XML by default, JSON with `fmt=json` or `Accept: application/json`.

## Documents

A snapshot holds one JSON document per entity, shaped like MusicBrainz's JSON lookup. M1 builds what a lookup **without `inc=`** returns, from real lookups made on musicbrainz.org on 2026-12-09 (one per entity type). Releases also keep what M0 built for `inc=artist-credits+labels+recordings+release-groups`, under the same keys as the API. From M2 on, the server removes the keys of the `inc=` values a request did not ask for.

Rules seen in every sample:

- **Every key is always there**, with `null` when the value is unknown: `"gender": null`, `"life-span": {"begin": null, "end": null, "ended": false}`.
- **Lists are `[]` when empty**, never `null`: `"ipis": []`, `"secondary-types": []`.
- **Text MusicBrainz stores as optional prints as `""`**, not `null`: `disambiguation`, an instrument's `description`, an event's `time` and `setlist`.
- **Types come with their id**: `"type": "Group", "type-id": "<uuid>"`. Same for `status-id`, `packaging-id`, `gender-id`, `primary-type-id`, `secondary-type-ids`.
- **Dates are partial**: `"1991"`, `"1989-07"`, `"1931-11-12"`.
- **An area inside another entity** (`area`, `begin-area`, `end-area`, a release event's `area`) has `id`, `name`, `sort-name`, `disambiguation`, and `type` and `type-id` set to `null` even when the area has a type. It has `iso-3166-1-codes` only when the area has such codes.
- **Key order is not part of the contract**: MusicBrainz's own order changes between responses.

| Entity | Keys besides `id` |
|---|---|
| area | `name`, `sort-name`, `disambiguation`, `type`, `type-id`, `life-span`; `iso-3166-1-codes`, `iso-3166-2-codes`, `iso-3166-3-codes`, each only when not empty |
| artist | `name`, `sort-name`, `disambiguation`, `type`, `type-id`, `gender`, `gender-id`, `country` (the area's ISO 3166-1 code, or `null`), `area`, `begin-area`, `end-area`, `life-span`, `ipis`, `isnis` |
| event | `name`, `disambiguation`, `type`, `type-id`, `life-span`, `time`, `cancelled`, `setlist` |
| genre | `name`, `disambiguation` |
| instrument | `name`, `disambiguation`, `type`, `type-id`, `description` |
| label | `name`, `sort-name`, `disambiguation`, `type`, `type-id`, `label-code` (number or `null`), `country`, `area`, `life-span`, `ipis`, `isnis` |
| place | `name`, `disambiguation`, `type`, `type-id`, `address`, `area`, `coordinates` (`{"latitude", "longitude"}` as numbers, or `null`), `life-span` |
| recording | `title`, `disambiguation`, `length` (milliseconds or `null`), `video`, `first-release-date` |
| release | `title`, `disambiguation`, `status`, `status-id`, `packaging`, `packaging-id`, `quality`, `barcode`, `asin`, `date`, `country`, `release-events`, `text-representation` (`language`, `script`), `cover-art-archive` (`artwork`, `count`, `front`, `back`, `darkened`) |
| release-group | `title`, `disambiguation`, `primary-type`, `primary-type-id`, `secondary-types`, `secondary-type-ids`, `first-release-date` |
| series | `name`, `disambiguation`, `type`, `type-id` |
| url | `resource` |
| work | `title`, `disambiguation`, `type`, `type-id`, `language`, `languages`, `iswcs`, `attributes` (`type`, `type-id`, `value`, and `value-id` for a value from a fixed list) |

Derived values, to be checked against the oracle in M2:

- A release's `date` and `country` come from its first release event, ordered by date then by country name. A release event without a known country has `"area": null`.
- `quality` is `low`, `normal` or `high`; MusicBrainz's "unset" prints as `normal`.
- A work's `language` is its only language, `mul` when it has several, `null` when none. An event's `time` prints as `HH:MM`.
- An area's and a label's `sort-name` repeat the name: MusicBrainz stores no sort name for them.
- A recording's `first-release-date` is the earliest date among the release events of the releases it appears on; the dumps do not ship it.
- `cover-art-archive.darkened` is set when the release's cover art was hidden by an admin.
- Lists inside a document (`ipis`, `isnis`, `iswcs`, `languages`, `attributes`, `release-events`, `secondary-types`) have a fixed order, so the same dump always gives the same bytes. Whether MusicBrainz uses the same order is checked in M2.

## Out of scope

- Every `POST`/`PUT`/`DELETE` (tags, ratings, ISRCs, barcodes, collections).
- Anything authenticated: `user-tags`, `user-ratings`, `user-genres`, private collections, `/ws/2/collection`.
- Search on `annotation`, `cdstub`, `tag`: decided in [open questions](open-questions.md).
- `/ws/1` and the JSON-LD web pages.

## Headers

Reprise adds `X-Reprise-Dump: <dump-id>` to every response, so clients know how old the data is. It sends no other header MusicBrainz does not send, apart from caching headers (`ETag` from the dump id, `Cache-Control`).

## How we test it

1. **Oracle.** A reference MusicBrainz mirror ([musicbrainz-docker](https://github.com/metabrainz/musicbrainz-docker)) loaded with the **same dump** as the snapshot under test, run on a temporary machine. Comparing against the live musicbrainz.org would mix in edits made since the dump.
2. **Corpus.** A list of requests: every entity type × every `inc=`, browse by each link, the edge cases (merged MBIDs, empty lists, Various Artists, huge releases, non-Latin scripts), and real queries for search.
3. **Diff.** Run the corpus against both, normalise what may legitimately differ (search scores, element order where MusicBrainz does not define one), and report every other difference.
4. **Fixtures.** Small recorded oracle responses, checked into `tests/`, for CI. The full corpus runs before each release.

Search results cannot be identical: MusicBrainz ranks with Solr, Reprise with its own index. We aim for the same query syntax, the same fields, the same top results for exact queries, and measure overlap for the rest.

## Known differences

None yet. Each entry: the request, what MusicBrainz returns, what Reprise returns, and why we accept it.
