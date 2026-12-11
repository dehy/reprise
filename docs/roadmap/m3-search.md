# M3: Heron's searches

`reprise-server` answers the release and recording searches [Heron Broadcaster](https://github.com/dehy/heron-broadcaster) makes, with the same hits, in the same JSON shape, and scores close enough that Heron makes the same choices. The rules are those of the [MusicBrainz search API](https://musicbrainz.org/doc/MusicBrainz_API/Search); [compatibility](../compatibility.md) is the contract.

## What Heron sends and reads

From `crates/librarian/src/identify/mod.rs` in heron-broadcaster at `e9e35a1`:

- **Release search**, `limit=10`: `release:"<album>" AND artist:"<artist>"`. Heron reads each hit's `id`, `title`, `date`, `country`, `artist-credit` (`name`, `joinphrase`) and `score`, and keeps hits scoring 90 or more (`SURE_SCORE`) to pick a cover.
- **Recording search**, `limit=100`, in four forms:
  - `recording:"<title>" AND artist:"<artist>"`, plus ` AND status:official`, ` AND primarytype:(album)` or `(album OR single OR ep)` or `(single OR ep)`, ` AND NOT comment:live`, each depending on the album kinds asked for;
  - the same with ` AND release:"<album>"`;
  - `rgid:<mbid> AND recording:"<title>"`, `reid:<mbid> AND recording:"<title>"` or `(rgid:<mbid> OR reid:<mbid>) AND recording:"<title>"`;
  - `rgid:<mbid>`, `reid:<mbid>` or `(rgid:<mbid> OR reid:<mbid>)` alone.

  Heron reads each hit's `id`, `title`, `disambiguation`, `artist-credit`, `score`, `length`, and in `releases`: `id`, `title`, `status`, `date`, `country`, `track-count`, `release-group` (`id`, `title`, `primary-type`, `secondary-types`), and the first medium's `position`, `format` and `track-offset`. It ranks candidates by score.

Phrases escape `\` and `"` with a backslash.

## How MusicBrainz answers them

Read from `mbsssss` (the Solr schemas) and `mb-solr` (the Solr plugins) on 2026-12-10, to learn behaviour, not to port code, and from nine searches on musicbrainz.org (`data/m3/mb/`, not committed):

- **One document per release and per recording.** The recording document holds the recording's fields and, as multi-valued fields, those of every release it appears on: a recording matches `status:official AND primarytype:(album)` when one of its releases is official and one is an album, not necessarily the same one.
- **Text fields** (`recording`, `release`, `artist`, `comment`) are split into words by MusicBrainz's own tokenizer (letters and digits; Chinese and Japanese ideographs one per character; dots of acronyms removed; a final `'s` removed), lowercased, Katakana mapped to Hiragana, Traditional Chinese to Simplified, and folded with ICU (accents and case: `artist:"Bjork"` finds Björk). No stop words, no stemming.
- **Keyword fields** (`status`, `primarytype`) are lowercased whole values; `rgid` and `reid` are MBIDs.
- **Scores**: Solr's BM25, then `trunc(100 × score / max score)`: the best hit is always 100.
- **Answers**: `{"created", "count", "offset", "releases"|"recordings": [...]}`. A hit is MusicBrainz's search shape, not the lookup shape: a release hit has `status-id`, `packaging-id`, `artist-credit-id`, `count`, `release-group` (short), `release-events`, `label-info`, `track-count` and `media` (`format`, `disc-count`, `track-count`); a recording hit has the artists' aliases in its `artist-credit`, `first-release-date`, and every release with its medium and track.

## Scope

1. **Hits**: the builder writes one hit document per release and per recording, in MusicBrainz's search shape, compressed in the snapshot like the lookup documents.
2. **Index**: one [Tantivy](https://github.com/quickwit-oss/tantivy) index per entity type in the snapshot, with the fields Heron's queries use: `release` and `artist` for releases; `recording`, `artist`, `release`, `status`, `primarytype`, `comment`, `rgid` and `reid` for recordings. Text fields analysed as close to MusicBrainz's tokenizer as Tantivy's building blocks allow.
3. **Queries**: the Lucene syntax Heron uses: `field:word`, `field:"phrase"` with `\` escapes, `AND`, `OR`, `NOT`, parentheses. Any other query answers `501`.
4. **Answers**: `query`, `limit` (1 to 100, default 25) and `offset`, `count`, scores normalised like MusicBrainz's. JSON only, like lookups.
5. **Oracle**: MusicBrainz's answers to Heron-like queries built from the same dump ([oracle run](#oracle-run)).

## Acceptance criteria

- [ ] For the release searches of the corpus, the same first hit as MusicBrainz, and the same set of hits scoring 90 or more, for at least 95 % of the queries.
- [ ] For the recording searches of the corpus, the same set of hits for the queries with fewer than 100 matches, and the same `count`, for at least 95 % of the queries; for the others, the overlap of the first 100 measured and written here.
- [ ] Hit documents equal to MusicBrainz's, after normalising key order and the lists MusicBrainz leaves unordered.
- [ ] Every query form Heron sends has a test on the fixture snapshot, and the smoke test covers one of each.
- [ ] Measured on the real dump: index and hit sizes, build time, and search latency p50 and p99 under Heron's queries.

## Progress

1. **First pass** (done): the builder writes `search/release/` and `search/recording/` (snapshot format 2.1); the server parses Heron's query forms, searches, and answers with MusicBrainz's envelope and normalised scores; the smoke test covers each form and the refusals. The hits' shape is a first draft from nine musicbrainz.org answers, to be matched field by field with the [oracle's answers](#oracle-run): `artist-credit-id`, `tags`, the discs' `disc-count`, the artists' aliases in recording hits, and keys MusicBrainz leaves out rather than sending `null`.

2. **Hit shape** (done): keys in MusicBrainz's order, empty values left out, `artist-credit-id`, aliases, tags, ISRCs, `first-release-date`, `disc-count`, from nine answers of musicbrainz.org, then checked against 49 more answers fetched on 2026-12-11 at one request every 3 s ([searches](../compatibility.md#searches)). Loads `artist_credit`, `artist_alias`, `artist_alias_type` and `medium_cdtoc` (55 tables).

## Oracle run

The M2 oracle machine also loads MusicBrainz's pre-built search indexes, which are made from the latest dump, the one the M2 snapshot is built from. It answers about 900 Heron-like queries drawn from that dump (`release`, recording searches on albums, on an album, on singles, without filters, by `rgid` and by `rgid OR reid`), and keeps the answers for M3 to compare with, so M3 needs no machine of its own until its final measurement.

## Choices

- **Tantivy**, as [architecture](../architecture.md) planned: embedded, BM25 like Solr 9, phrase queries, a memory-mapped index that fits the snapshot's read-only files.
- **Hit documents are stored whole**, like lookup documents, unless the measured size goes past the snapshot target ([architecture](../architecture.md)); the fallback is to store each release's part once and assemble recording hits at request time.

## Not in M3

- Search on other entity types or fields, dismax queries (a `query` without fields), `fmt=xml`.
- Pulling and swapping snapshots (M4).
