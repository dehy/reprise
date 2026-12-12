# M3: Heron's searches

`reprise-server` answers the release and recording searches [Heron Broadcaster](https://github.com/dehy/heron-broadcaster) makes, in the same JSON shape, with hits that lead Heron to the same choices. Scores and hit order need not match MusicBrainz's ([decisions](../decisions.md), relaxed on 2026-12-11). The rules are those of the [MusicBrainz search API](https://musicbrainz.org/doc/MusicBrainz_API/Search); [compatibility](../compatibility.md) is the contract.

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
5. **Reference**: musicbrainz.org's own answers to Heron-like queries drawn from the dump ([reference run](#reference-run)).

## Acceptance criteria

- [ ] For the release searches of the corpus, the same set of hits scoring 90 or more as musicbrainz.org, for at least 95 % of the queries.
- [ ] For the recording searches of the corpus with fewer than 100 matches, the same set of hits, for at least 95 % of the queries; for the others, the overlap of the first 100 measured and written here.
- [ ] The hit fields Heron reads equal MusicBrainz's, after normalising the lists MusicBrainz leaves unordered; any other difference in the hits is listed in [known differences](../compatibility.md#known-differences).
- [ ] Every query form Heron sends has a test on the fixture snapshot, and the smoke test covers one of each.
- [x] Measured on the real dump: index and hit sizes, build time, and search latency p50 and p99 under Heron's queries ([measurements](#measurements)).

## Progress

1. **First pass** (done): the builder writes `search/release/` and `search/recording/` (snapshot format 2.1); the server parses Heron's query forms, searches, and answers with MusicBrainz's envelope and normalised scores; the smoke test covers each form and the refusals. The hits' shape is a first draft from nine musicbrainz.org answers, to be matched field by field with more answers: `artist-credit-id`, `tags`, the discs' `disc-count`, the artists' aliases in recording hits, and keys MusicBrainz leaves out rather than sending `null`.

2. **Hit shape** (done): keys in MusicBrainz's order, empty values left out, `artist-credit-id`, aliases, tags, ISRCs, `first-release-date`, `disc-count`, from nine answers of musicbrainz.org, then checked against 49 more answers fetched on 2026-12-11 at one request every 3 s ([searches](../compatibility.md#searches)). Loads `artist_credit`, `artist_alias`, `artist_alias_type` and `medium_cdtoc` (55 tables).

3. **Real dump** (done): built and measured on the 2026-12-10 dump ([measurements](#measurements)). Hits stored with zstd in 64 KB blocks instead of Tantivy's LZ4 in 16 KB: the recording index went from 43.6 to 24.2 GB. The `mbid` field is gone: every hit starts with its id. The parser refuses more than 8 levels of parentheses (60,000 overflowed the stack and aborted the server), and queries over 2 KB or 128 words answer 501. Hits with equal scores are in MBID order within a page.

## Measurements

Dump `20261210-162346`, Scaleway POP2-8C-32G (8 vCPU, 32 GB, local SSD), commit `e2062ae`, Heron's scope.

| | |
|---|---|
| Documents (M2) | 8.68 GB |
| `search/release/` | 2.19 GB, 6,006,419 hits (stored hits 2.06 GB) |
| `search/recording/` | 24.19 GB, 41,353,006 hits (stored hits 21.72 GB, terms 0.49 GB, postings 1.31 GB, positions 0.34 GB) |
| Snapshot | **35.06 GB** |
| Build | 61 min 23 s, 30.7 GB peak RSS, 118 GB peak disk (dump, work files and snapshot) |

With Tantivy's defaults (LZ4 in 16 KB blocks, a stored and indexed `mbid` field, commit `f895ade` and `0709b5b`), the indexes took 4.1 and 43.6 GB, and the build 162 GB of disk. On 1,619 real recording hits, zstd level 3 compresses 3.4× in 16 KB blocks with LZ4, 7.0× in 64 KB blocks, 8.2× in 256 KB blocks.

Search latency on the 707 Heron-like queries drawn from the dump (300 release searches, 200 on albums, 100 on an album, 7 on singles, 100 without filters), the server pinned to 2 cores, `MALLOC_ARENA_MAX=2`, page cache dropped before the first run, `wrk` picking queries at random:

| | p50 | p99 | Requests/s |
|---|---|---|---|
| Cold, 1 connection, 20 s | 26 ms | 993 ms | 28 |
| Warm, 1 connection, 30 s | 23 ms | 956 ms | 36 |
| 8 connections | 53 ms | 1.34 s | 105 |
| 64 connections | 204 ms | 1.64 s | 137 |

The slow ones are common titles by prolific artists: 100 hits of recordings on dozens of releases each, up to 1.5 MB of JSON per answer. Release searches answer in 1 ms (p90). The server's own memory stayed at 44 MB. A 2 KB phrase of 1,000 × "a" took 4.4 s, hence the 128-word limit (Heron's queries have at most 48 words).

Against the 49 answers of musicbrainz.org of 2026-12-11 (live data, a day newer than the dump; 11 more queries got a 503), Reprise gives the same `count` for 48, the same set of hits for 46 and the same first hit for 42, some of them ties. The hits' shape matches except for 21 of 592 releases in recording hits, where MusicBrainz leaves out a credit equal to the recording's for a reason not found; Heron does not read it ([known differences](../compatibility.md#known-differences)). These 49 answers are a sample, not the corpus.

## Reference run

Since the contract was relaxed on 2026-12-11, searches need no oracle mirror. About 900 Heron-like queries drawn from the dump (`release`, recording searches on albums, on an album, on singles, without filters, by `rgid` and by `rgid OR reid`) go to musicbrainz.org itself, one every 3 s (under an hour), soon after the dump comes out, with Reprise's `User-Agent`. Their answers are kept outside the repository and compared with the [acceptance criteria](#acceptance-criteria). A miss that comes from an edit made since the dump (the entity changed on musicbrainz.org) is not counted; every other miss is looked at and fixed or recorded.

## Choices

- **Tantivy**, as [architecture](../architecture.md) planned: embedded, BM25 like Solr 9, phrase queries, a memory-mapped index that fits the snapshot's read-only files.
- **Hit documents are stored whole**, like lookup documents, unless the measured size goes past the snapshot target ([architecture](../architecture.md)); the fallback is to store each release's part once and assemble recording hits at request time.

## Not in M3

- Search on other entity types or fields, dismax queries (a `query` without fields), `fmt=xml`.
- Pulling and swapping snapshots (M4).
