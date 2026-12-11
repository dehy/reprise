# API compatibility

**musicbrainz.org is the spec** for the requests [Heron Broadcaster](https://github.com/dehy/heron-broadcaster) makes ([scope](decisions.md)): Heron must work against Reprise by changing only its base URL. Every other request MusicBrainz answers gets `501` from Reprise ([known differences](#known-differences)).

References: [MusicBrainz API](https://musicbrainz.org/doc/MusicBrainz_API), [Search](https://musicbrainz.org/doc/MusicBrainz_API/Search), [MMD schema](https://github.com/metabrainz/mmd-schema) (XML).

## Entities

Looked up: `artist` and `release`. Searched: `release` and `recording`. Others appear only inside those answers, in their short forms: areas, labels, recordings, release groups, urls, genres.

## Endpoints

| Request | Sent by Heron as | Milestone |
|---|---|---|
| Release lookup | `/ws/2/release/<mbid>?inc=recordings+artist-credits+release-groups` and `?inc=labels+recordings+isrcs+genres+release-groups` | M2 |
| Artist lookup | `/ws/2/artist/<mbid>?inc=artist-rels` and `?inc=url-rels` | M2 |
| Release search | `/ws/2/release?query=release:"…" AND artist:"…"&limit=10` | M3 |
| Recording search | `/ws/2/recording?query=…&limit=100`, the query made of `recording:`, `artist:`, `release:`, `status:official`, `primarytype:(album OR single OR ep)`, `NOT comment:live`, `rgid:`, `reid:`, phrases in quotes, `AND`, `OR`, `NOT` and parentheses | M3 |

Any combination of the `inc=` values above is served, not only Heron's two. Behaviour to match, not only data:

- `inc=` values allowed per entity; an invalid one gives MusicBrainz's 400 error.
- MBIDs of merged entities answer with the current entity: Heron looks up release MBIDs AcoustID indexed, some merged since.
- Ordering of lists inside documents; `count` and `offset` of searches. Search scores and hit order are not matched: see [searches](#searches).
- Status codes and error bodies (`400`, `404`, `503`).
- Format negotiation: JSON with `fmt=json` or `Accept: application/json`.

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
| artist | `name`, `sort-name`, `disambiguation`, `type`, `type-id`, `gender`, `gender-id`, `country` (the area's ISO 3166-1 code, or `null`), `area`, `begin-area`, `end-area`, `life-span`, `ipis`, `isnis` |
| label | `name`, `sort-name`, `disambiguation`, `type`, `type-id`, `label-code` (number or `null`), `country`, `area`, `life-span`, `ipis`, `isnis` |
| recording | `title`, `disambiguation`, `length` (milliseconds or `null`), `video`, `first-release-date` |
| release | `title`, `disambiguation`, `status`, `status-id`, `packaging`, `packaging-id`, `quality`, `barcode`, `asin`, `date`, `country`, `release-events`, `text-representation` (`language`, `script`), `cover-art-archive` (`artwork`, `count`, `front`, `back`, `darkened`) |
| release-group | `title`, `disambiguation`, `primary-type`, `primary-type-id`, `secondary-types`, `secondary-type-ids`, `first-release-date` |
| url | `resource` |

Derived values, to be checked against the oracle in M2:

- A release's `date` and `country` come from its first release event, ordered by date then by country name. A release event without a known country has `"area": null`.
- `quality` is `low`, `normal` or `high`; MusicBrainz's "unset" prints as `normal`.
- A label's `sort-name` repeats the name: MusicBrainz stores no sort name for labels.
- A recording's `first-release-date` is the earliest date among the release events of the releases it appears on; the dumps do not ship it.
- `cover-art-archive.darkened` is set when the release's cover art was hidden by an admin.
- Lists inside a document (`ipis`, `isnis`, `release-events`, `secondary-types`) have a fixed order, so the same dump always gives the same bytes. Whether MusicBrainz uses the same order is checked in M2.

## Lookups

`/ws/2/<entity>/<mbid>`. The `inc=` values each lookup accepts, as musicbrainz.org answered on 2026-12-10 with an unknown MBID (it checks `inc=` first). *rels* stands for the 13 `<entity>-rels` values (`area-rels` … `work-rels`).

| Entity | Accepted `inc=` |
|---|---|
| artist | rels, `aliases`, `annotation`, `tags`, `ratings`, `genres`, `artist-credits`, `discids`, `media`, `isrcs`, `recordings`, `releases`, `release-groups`, `works`, `various-artists` |
| release | rels, `aliases`, `annotation`, `tags`, `ratings`, `genres`, `artist-credits`, `discids`, `media`, `isrcs`, `labels`, `recordings`, `release-groups`, `collections`, `recording-level-rels`, `release-group-level-rels`, `work-level-rels` |

Reprise checks every one of them as MusicBrainz does, then answers `501` for those outside its scope: on an artist, anything but `artist-rels` and `url-rels`; on a release, anything but `artist-credits`, `labels`, `recordings`, `isrcs`, `genres` and `release-groups` (and `media`, which `recordings` includes). A lookup of another entity type answers `501` too.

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
- `isrcs`, with `recordings`: each recording's `isrcs`, a list of codes in byte order, `[]` when none (`musicbrainz-server` sorts them in Perl).
- `genres`: the release's `genres`, and those of the entities nested in it, as MusicBrainz shows tags and genres at every level (real lookup of a release with `inc=tags` on 2026-12-10): its release group, labels and recordings, and the artists of the artist credits. An artist of a nested credit (the release group's, a track's, a recording's) gets none when the release's credit already names it, nor, in a recording's credit, when its track's credit does: `musicbrainz-server` hides them, and the lookup showed none on such artists.

What `genres` adds, from real lookups of every entity type on 2026-12-10:

- `genres`: the tags whose name is a genre's name, with the genre's `id`, `name` and `disambiguation`, and the tag's `count`, sorted by name. Tags voted down to zero or below are left out (Various Artists has 53 of them in the dump, and none in its answer).
`genres` appears only when asked for, `[]` when there are none. Genre names are compared character by character (`musicbrainz-server` sorts them in Perl), which is the UTF-8 byte order.

What `artist-rels` and `url-rels` add to an artist, from real lookups of an artist, a recording, a work, an event, a release and a release group on 2026-12-10, and from reading `musicbrainz-server`:

- `relations`: a list, each with `type` and `type-id` (the relationship type), `direction`, `begin`, `end`, `ended`, `attributes` (their names), `attribute-values` (name → text, for attributes that take one), `attribute-ids` (name → id), `source-credit` and `target-credit` (`""` when none), `target-type`, and the target under the key `target-type` names. `target-type` writes `release_group` with an underscore. `attribute-credits` (name → credited text) is there only when one of the attributes can be credited, and `ordering-key` only when the relationship has a position, like a part of a series.
- `direction` is `forward` when the entity is the relationship's first end, `backward` when it is the second. A relationship between two entities of the same type is seen from both of them: `forward` from one, `backward` from the other.
- The target is the short form MusicBrainz nests elsewhere: an artist with `id`, `name`, `sort-name`, `disambiguation`, `type`, `type-id`, `country`; a url as its lookup (`id`, `resource`).
- **Order**: by target type, in alphabetical order (`area`, `artist`, … `work`), then by relationship type name, begin date, end date (unknown dates last), `ended`, the target's name (an artist's sort name, a url's address) in MusicBrainz's collation, then by internal id.
**MusicBrainz's collation** (`COLLATE musicbrainz`) is ICU's root order with numbers compared by value and lowercase first: `Series 9` comes before `Series 21`. Reprise computes ICU sort keys with the same settings (`icu_collator`) for relationship targets. Its ICU data may be a different version than the oracle's PostgreSQL: the corpus shows whether any name sorts differently.

## Searches

Heron's searches ([M3](roadmap/m3-search.md)): `release` and `recording`, `query` in the forms Heron sends, `limit` (1 to 100, 25 by default) and `offset`. The answer is `{"created", "count", "offset", "releases"|"recordings": [hits]}`, each hit with its `score`: `trunc(100 × score / best score)`, so the best hit has 100.

Hits have MusicBrainz's search shape, not the lookup shape, as musicbrainz.org answered on 2026-12-10:

- keys in MusicBrainz's order, and keys without a value left out, except a recording's `"video": null` and the members of an alias;
- an alias without a type has no `type-id` (but `"type": null`);
- a recording hit lists every release the recording is on, each with the one medium and track it is on (`track-offset` is the number of tracks before it); its credited artists carry all their aliases;
- a release's `date`, `country` and `release-events` come from its events with a country only, and an event without a date has `"date": ""`; a recording's `first-release-date` comes from all of them;
- `count` on a release is its number of media; a release hit's media have `disc-count`, their number of disc IDs; a release group's `type-id` is its secondary type's for an album that has one, else its primary type's; an empty `text-representation` is left out.

MusicBrainz leaves some lists unordered: a recording hit's releases, an artist's aliases and the tags. Reprise orders them by internal id; the comparison with musicbrainz.org treats them as sets.

**Ranking.** MusicBrainz ranks with Solr, Reprise with Tantivy: scores and hit order differ, and need not match ([decisions](decisions.md)). What must match is what Heron decides with them:

- release search: the same hits scoring 90 or more (Heron's `SURE_SCORE`, below which it picks no cover);
- recording search: the same hits when fewer than 100 match. Heron sorts recording candidates by its own rules (album asked for, album kind, earliest date) and uses the score only to break ties, so which hits come back matters, not their order.

Hits with equal scores come in MBID order within a page; at a page's edge, a tie can bring in a different hit than MusicBrainz's.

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
| `fmt=` other than `json` or `xml` | 406 | An XML body, whatever was asked: `Invalid format. Either set an Accept header (recognized mime types are application/json and application/xml), or include a fmt= argument in the query string (valid values for fmt are json and xml).` |

Checks run in this order, and the first failure answers: `fmt=`, then each `inc=` value in the order given, then the switches' needs, then credentials, then `type=` and `status=`, then the MBID's form, then the lookup. So an invalid `inc=` on a malformed MBID is a 400 about the `inc=`. Accepted without error: an MBID in uppercase (the answer prints it in lowercase), an empty `inc=`, the same `inc` value twice. A trailing `/` after the MBID is a 404. In the switch error, musicbrainz.org lists the other values in a different order from one response to the next.

musicbrainz.org also answers 503 when a client goes over its rate limit (`{"error": "The MusicBrainz web server is currently busy. Please try again later."}`). Reprise has no rate limit of its own.

## Out of scope

Everything Heron does not ask for ([decisions](decisions.md)), among which:

- lookups of other entity types, and other `inc=` values on artists and releases;
- browse, `discid`, `isrc`, `iswc` and `url?resource=` lookups, `genre/all`;
- search on other entity types or other fields;
- XML;
- the Cover Art Archive (`coverartarchive.org`), which Heron calls directly;
- every `POST`/`PUT`/`DELETE`, anything authenticated, `/ws/1` and the JSON-LD web pages.

## Headers

Reprise adds `X-Reprise-Dump: <dump-id>` to every response, so clients know how old the data is. Like musicbrainz.org, it sends `Access-Control-Allow-Origin: *` on every response. It sends no other header MusicBrainz does not send, apart from caching headers on successful answers: `ETag` set to the dump id in quotes (one snapshot always gives the same answer to the same request), and `Cache-Control: public, max-age=3600`. musicbrainz.org computes its `ETag` from the body instead.

## How we test it

1. **Oracle, for lookups.** A reference MusicBrainz mirror ([musicbrainz-docker](https://github.com/metabrainz/musicbrainz-docker)) loaded with the **same dump** as the snapshot under test, run on a temporary machine. Comparing against the live musicbrainz.org would mix in edits made since the dump.
2. **Corpus.** Heron's requests: its two release lookups and two artist lookups on random MBIDs and the edge cases (merged MBIDs, empty lists, Various Artists, huge releases, non-Latin scripts), and its searches built from real track tags.
3. **Diff.** Run the lookups against both, normalise what may legitimately differ (element order where MusicBrainz does not define one), and report every other difference.
4. **Searches, against musicbrainz.org.** The searches need no mirror: they are sent to musicbrainz.org itself, at most one request per second, soon after the dump the snapshot is built from, and judged by the [ranking](#searches) rules. A miss caused by an edit made since the dump is not counted.
5. **Fixtures.** Small recorded responses, checked into `tests/`, for CI. The full corpus runs before each release.

## Known differences

Each entry: the request, what MusicBrainz returns, what Reprise returns, and why we accept it.

| Request | MusicBrainz | Reprise | Why |
|---|---|---|---|
| Any request answered in XML (no `fmt=`, no JSON `Accept` header, or `fmt=xml`) | XML | `406` with a plain-text message | Out of scope: Heron asks for JSON. |
| A request MusicBrainz answers that Heron does not make ([out of scope](#out-of-scope)) | The data | `501` with a JSON error naming what is not served | Out of [scope](decisions.md). |
| A search whose query is not one of Heron's forms: words without a field, other fields, `AND` and `OR` mixed without parentheses, more than 8 levels of parentheses, over 2 KB or 128 words | Hits | `501` | Out of [scope](decisions.md); see [M3](roadmap/m3-search.md). |
| A search, any | Solr's scores and order | Tantivy's BM25 scores and order | The [ranking](#searches) only has to lead Heron to the same choices. |
| A recording search, 21 of 592 releases in the hits sampled on 2026-12-11 | No `artist-credit` on the release, when it equals the recording's, for a reason not found | The release's `artist-credit` | Heron does not read a release's credit in recording hits. |
| A search with Chinese or Japanese words | Ideographs indexed one by one, Katakana as Hiragana, Traditional Chinese as Simplified | Words of letters and digits, folded to ASCII | Tantivy's analysers; to measure with the corpus. |
