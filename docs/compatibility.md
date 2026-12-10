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

A snapshot holds one JSON document per entity, shaped like MusicBrainz's JSON lookup. M1 builds what a lookup **without `inc=`** returns, from real lookups made on musicbrainz.org on 2026-12-09 (one per entity type). Documents also hold, under the same keys as the API, the data of some `inc=` values ([lookups](#lookups)): a release's `artist-credit`, `label-info`, `media` and `release-group`; a recording's and a release group's `artist-credit`. The server removes the keys of the `inc=` values a request did not ask for.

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

## Lookups

`/ws/2/<entity>/<mbid>`. The `inc=` values each lookup accepts, as musicbrainz.org answered on 2026-12-10 with an unknown MBID (it checks `inc=` first). *rels* stands for the 13 `<entity>-rels` values (`area-rels` … `work-rels`).

| Entity | Accepted `inc=` |
|---|---|
| area, event, place, work | rels, `aliases`, `annotation`, `tags`, `ratings`, `genres`, `artist-credits`, `discids`, `media`, `isrcs` |
| artist | the same, and `recordings`, `releases`, `release-groups`, `works`, `various-artists` |
| genre | anything: a genre lookup ignores `inc=` |
| instrument, series | rels, `aliases`, `annotation`, `tags`, `genres`, `artist-credits`, `discids`, `media`, `isrcs` (no `ratings`) |
| label | as area, and `releases` |
| recording | as area, and `releases`, `release-groups`, `work-level-rels` |
| release | as area, and `labels`, `recordings`, `release-groups`, `collections`, `recording-level-rels`, `release-group-level-rels`, `work-level-rels` |
| release-group | as area, and `releases` |
| url | rels, `artist-credits`, `discids`, `media`, `isrcs` |

The `user-` forms of `tags`, `ratings` and `genres` (and `user-collections` on a release) are accepted wherever the plain form is, and answer 401.

Switches are accepted only with the data they apply to, except on the entity that holds it:

| Switch | Needs one of | Except on |
|---|---|---|
| `discids`, `media` | `releases` | release |
| `isrcs` | `recordings` | recording |
| `various-artists` | `releases` | |
| `artist-credits` | `release-groups`, `releases`, `release-group-rels`, `release-rels`, `recordings`, `works`, `recording-rels` | recording, release, release-group |

What each `inc=` adds to a release, from real lookups on 2026-12-10:

- `artist-credits`: `artist-credit` on the release, and on its release group and its tracks and their recordings when those are asked for too. Each credit's artist has `id`, `name`, `sort-name`, `disambiguation`, `type`, `type-id`, `country`.
- `labels`: `label-info`, each with `catalog-number` and `label` (`id`, `name`, `sort-name`, `disambiguation`, `type`, `type-id`, `label-code`).
- `media`: `media`, each with `id`, `position`, `title`, `format`, `format-id`, `track-count`.
- `recordings`: `media` as above with `track-offset` and `tracks` (`id`, `position`, `number`, `title`, `length`, `recording`), the recording with `id`, `title`, `length`, `video`, `disambiguation`, `first-release-date`.
- `release-groups`: `release-group`, the same keys as a release-group lookup.

**Linked lists**: at most 25 entities, from real lookups on 2026-12-10 and from reading `musicbrainz-server`. MusicBrainz orders them by what each query sorts on; when all of it is equal, its order is undefined, and Reprise takes the internal id.

| Lookup and `inc=` | The entities | Order | Filtered by |
|---|---|---|---|
| artist `recordings` | recordings whose artist credit names the artist | title, then disambiguation | |
| artist `releases` | releases whose artist credit names the artist; with `various-artists`, those where only a track's credit does | first release date (unknown last), catalog numbers, country code, barcode as a number (unknown last), title | `type=`, `status=` |
| artist `release-groups` | release groups whose artist credit names the artist | official ones first (a group is unofficial when every release has a status other than official and withdrawn), primary type (none first), secondary types, first release date (unknown last), title | `type=` |
| artist `works` | works of the artist's recordings, and works the artist has a relationship to | title | |
| label `releases` | releases with a catalog entry of the label | earliest release date, catalog number, title, country name, barcode | `type=`, `status=` |
| recording `releases` | releases with a track of the recording | earliest release date, title | `type=`, `status=` |
| release-group `releases` | releases of the group | earliest release date, country name, barcode | `status=` |

Titles compare in MusicBrainz's collation; a release's "earliest release date" is that of its earliest release event (unknown last). `type=` keeps a release whose group has one of the primary types asked for, and one of the secondary types asked for (`compilation`, `live`…); on an artist's release groups, a group must have every secondary type asked for. `status=` keeps the releases with one of the statuses asked for. A recording's `release-groups` are those of its releases: each release has its `release-group`, there is no separate list.

The linked entities have the shape MusicBrainz nests them in:

- a release: as its lookup without `asin`, `cover-art-archive` and `label-info`; `media` (without tracks) with `media` or `recordings`, each medium's `discs` with `discids`; `release-group` with `release-groups`; `artist-credit` with `artist-credits`. A recording's releases with `media` have only the medium and track of the recording, with `track-offset`.
- a release group: as its lookup, `artist-credit` with `artist-credits`, and `"releases": []` when `releases` is asked for too.
- a recording: `id`, `title`, `disambiguation`, `length`, `video`; `artist-credit` with `artist-credits`, `isrcs` with `isrcs`.
- a work: as its lookup.
- each has its `aliases`, `tags` and `genres` when they are asked for, like the entity looked up, but not its `rating`: MusicBrainz shows ratings below the top level only on a release's group and recordings.

What `aliases`, `annotation`, `tags`, `genres` and `ratings` add, from real lookups of every entity type on 2026-12-10:

- `aliases`: a list, each with `name`, `sort-name`, `locale`, `type`, `type-id`, `primary`, `begin`, `end`, `ended`. `primary` is `true` or `false` for an alias with a locale, `null` without one. Sorted by name; aliases with the same name keep the order MusicBrainz loads them in: by locale (none last), primary first, begin date, end date (unknown last), then sort name.
- `annotation`: the text of the latest annotation; `null` when there never was one, or when the last edit removed the text (stored as `NULL`: 4,569 artists in the 2026-12-05 dump, measured on C.I.A.); `""` when the last edit left it empty.
- `tags`: `name` and `count`, sorted by name. Tags voted down to zero or below are left out (Various Artists has 53 of them in the dump, and none in its answer).
- `genres`: the tags whose name is a genre's name, with the genre's `id`, `name` and `disambiguation`, and the tag's `count`, sorted by name; the same tags are left out.
- `ratings`: `rating`, `{"votes-count": n, "value": v}`, the stored rating divided by 20 (91 gives 4.55), `{"votes-count": 0, "value": null}` without votes. Only artists, events, labels, places, recordings, release groups and works have it: on an area or a release, `inc=ratings` is accepted and adds nothing.

These keys appear only when their `inc=` value is asked for. Alias, tag and genre names are compared character by character (`musicbrainz-server` sorts them in Perl), which is the UTF-8 byte order.

What the 13 `<entity>-rels` add, from real lookups of an artist, a recording, a work, an event, a release and a release group on 2026-12-10, and from reading `musicbrainz-server`:

- `relations`: a list, each with `type` and `type-id` (the relationship type), `direction`, `begin`, `end`, `ended`, `attributes` (their names), `attribute-values` (name → text, for attributes that take one), `attribute-ids` (name → id), `source-credit` and `target-credit` (`""` when none), `target-type`, and the target under the key `target-type` names. `target-type` writes `release_group` with an underscore. `attribute-credits` (name → credited text) is there only when one of the attributes can be credited, and `ordering-key` only when the relationship has a position, like a part of a series.
- `direction` is `forward` when the entity is the relationship's first end, `backward` when it is the second. A relationship between two entities of the same type is seen from both of them: `forward` from one, `backward` from the other.
- The target is the short form MusicBrainz nests elsewhere: an artist with `id`, `name`, `sort-name`, `disambiguation`, `type`, `type-id`, `country`; an area with its `type` and `type-id` and, when it has some, `iso-3166-1-codes`; a label with `id`, `name`, `sort-name`, `disambiguation`, `type`, `type-id`, `label-code`; a place with `id`, `name`, `disambiguation`, `type`, `type-id`, `address`, `coordinates` and its `area` (with its type); a recording with `id`, `title`, `disambiguation`, `length`, `video`; a release as its lookup without `asin` and `cover-art-archive`; an event, a genre, an instrument, a release group, a series, a url and a work as their lookups. Recordings, releases and release groups have their `artist-credit` only when `inc=artist-credits` is asked for too.
- **Order**: by target type, in alphabetical order (`area`, `artist`, … `work`), then by relationship type name, begin date, end date (unknown dates last), `ended`, the target's name (an artist's sort name, a url's address) in MusicBrainz's collation, then by internal id.
- **Levels**, from real lookups of a release and a recording on 2026-12-10 and from reading `musicbrainz-server`: the `-level-rels` values add `relations` to nested entities, with the same target types as the lookup's own. `release-group-level-rels` adds them to a release's `release-group`, only with `inc=release-groups`; `recording-level-rels` to each track's `recording`, only with `inc=recordings`, and only on releases of at most 500 distinct recordings (MusicBrainz skips larger ones). `work-level-rels`, on a recording or a release, adds them to every work target of the relationships shown (not to the works those point to), but only the relationships whose type has few of them on the work's end (cardinality 0): a work does not list its performances. A nested entity without relationships gets `"relations": []`. None of these do anything without a `-rels` value.

**MusicBrainz's collation** (`COLLATE musicbrainz`) is ICU's root order with numbers compared by value and lowercase first: `Series 9` comes before `Series 21`. Reprise computes ICU sort keys with the same settings (`icu_collator`) for relationship targets and `genre/all`. Its ICU data may be a different version than the oracle's PostgreSQL: the corpus shows whether any name sorts differently.

`/ws/2/genre/all` lists every genre by name in MusicBrainz's collation, 25 per page by default: `limit=0` also means 25, and a `limit` above 100 means 100. A page past the end is empty and reports the offset as `genre-count`. `fmt=txt` (or `Accept: text/plain`) gives every name, one per line with no final newline, and ignores `limit` and `offset`.

## Errors

Measured on musicbrainz.org on 2026-12-10, with `fmt=json`. The body is `{"error": "<message>", "help": "For usage, please see: https://musicbrainz.org/development/mmd"}` (key order varies), served as `application/json; charset=utf-8`.

| Request | Status | `error` |
|---|---|---|
| Malformed MBID, or the nil MBID `00000000-0000-0000-0000-000000000000` | 400 | `Invalid mbid.` |
| Well-formed MBID that matches nothing | 404 | `Not Found` |
| Unknown path, like `/ws/2/artis/<mbid>` | 404 | `Not Found` |
| An `inc=` value the entity does not allow | 400 | `<inc> is not a valid inc parameter for the <entity> resource.` |
| A switch without the subquery it applies to, like `inc=discids` on an area | 400 | `<inc> is not a valid option for the inc parameter for the <entity> resource unless you specify one of the following other inc parameters: <list>` |
| `user-tags`, `user-ratings`, `user-genres` without credentials | 401 | `You are not authorized to access this resource.` |
| `type=` without `inc=releases` or `inc=release-groups` | 400 | `type is not a valid parameter unless releases or release-groups are requested.` |
| `status=` without `inc=releases` | 400 | `status is not a valid parameter unless releases are requested.` |
| An unknown `type=` or `status=` value (several are separated by `\|`) | 400 | `<value> is not a recognized release-group type.` / `<value> is not a recognized release status.` |
| `limit=` or `offset=` that is not a positive integer (`genre/all`) | 400 | `The 'limit' and 'offset' parameters must be positive integers` |
| `fmt=` other than `json` or `xml` | 406 | An XML body, whatever was asked: `Invalid format. Either set an Accept header (recognized mime types are application/json and application/xml), or include a fmt= argument in the query string (valid values for fmt are json and xml).` |

Checks run in this order, and the first failure answers: `fmt=`, then each `inc=` value in the order given, then the switches' needs, then credentials, then `type=` and `status=`, then the MBID's form, then the lookup. So an invalid `inc=` on a malformed MBID is a 400 about the `inc=`. Accepted without error: an MBID in uppercase (the answer prints it in lowercase), an empty `inc=`, the same `inc` value twice. A trailing `/` after the MBID is a 404. In the switch error, musicbrainz.org lists the other values in a different order from one response to the next.

musicbrainz.org also answers 503 when a client goes over its rate limit (`{"error": "The MusicBrainz web server is currently busy. Please try again later."}`). Reprise has no rate limit of its own.

## Out of scope

- Every `POST`/`PUT`/`DELETE` (tags, ratings, ISRCs, barcodes, collections).
- Anything authenticated: `user-tags`, `user-ratings`, `user-genres`, private collections, `/ws/2/collection`.
- Search on `annotation`, `cdstub`, `tag`: decided in [open questions](open-questions.md).
- `/ws/1` and the JSON-LD web pages.

## Headers

Reprise adds `X-Reprise-Dump: <dump-id>` to every response, so clients know how old the data is. Like musicbrainz.org, it sends `Access-Control-Allow-Origin: *` on every response. It sends no other header MusicBrainz does not send, apart from caching headers on successful answers: `ETag` set to the dump id in quotes (one snapshot always gives the same answer to the same request), and `Cache-Control: public, max-age=3600`. musicbrainz.org computes its `ETag` from the body instead.

## How we test it

1. **Oracle.** A reference MusicBrainz mirror ([musicbrainz-docker](https://github.com/metabrainz/musicbrainz-docker)) loaded with the **same dump** as the snapshot under test, run on a temporary machine. Comparing against the live musicbrainz.org would mix in edits made since the dump.
2. **Corpus.** A list of requests: every entity type × every `inc=`, browse by each link, the edge cases (merged MBIDs, empty lists, Various Artists, huge releases, non-Latin scripts), and real queries for search.
3. **Diff.** Run the corpus against both, normalise what may legitimately differ (search scores, element order where MusicBrainz does not define one), and report every other difference.
4. **Fixtures.** Small recorded oracle responses, checked into `tests/`, for CI. The full corpus runs before each release.

Search results cannot be identical: MusicBrainz ranks with Solr, Reprise with its own index. We aim for the same query syntax, the same fields, the same top results for exact queries, and measure overlap for the rest.

## Known differences

Each entry: the request, what MusicBrainz returns, what Reprise returns, and why we accept it.

| Request | MusicBrainz | Reprise | Why |
|---|---|---|---|
| Any request answered in XML (no `fmt=`, no JSON `Accept` header, or `fmt=xml`) | XML | `406` with a plain-text message | XML comes in [M4](roadmap/README.md). Until then, clients must ask for JSON. |
| An `inc=` value whose data the snapshot does not hold yet: `discids`, `isrcs` and `collections` | The data | `501` with a JSON error naming it | Temporary, while [M2](roadmap/m2-lookups.md) adds the data to the builder. |
