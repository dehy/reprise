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
