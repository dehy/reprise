# Snapshot format

How Reprise answers a lookup in a tenth of a millisecond: the work is done once, when the snapshot is built, and a request only reads what was prepared for it.

> **Status.** The document store, redirects, misc stores and the manifest below are implemented (`crates/snapshot`), measured on a real dump, and [chosen over SQLite](decisions.md). Browse indexes, secondary keys and search are planned and described at the end.

## The idea: answer from prepared documents

The MusicBrainz database is built for editing: a release is spread over a dozen tables (release, medium, track, recording, artist credit, label, release event…), and an API request joins them each time.

Reprise does those joins once per dump, in the builder, and stores the result: **one document per entity, already shaped like the API's JSON output**, with the summaries of the entities it links to (the artist credits, the recordings of each track, the labels). Answering a lookup then means finding one document and decompressing it. Nothing is joined, sorted or aggregated at request time.

## What a lookup costs

`GET /ws/2/release/79ed3ff2-1b33-3245-8755-947554bc8b3d?inc=recordings`

1. **Parse the MBID** into its 16 bytes.
2. **Find it** by binary search in `release.idx`: 6.0 million records, so 23 comparisons. The first levels of the search are shared by every lookup and stay in memory; a cold lookup reads a few 4 KB pages.
3. **Slice the document** out of `release.docs`: the index gives where it ends, the previous record where it starts.
4. **Decompress** it with the release dictionary: 1.2 KB on disk on average, about 8 KB of JSON.
5. **Shape the answer**: keep what `inc=` asks for, write JSON or XML.

Steps 2 to 4, plus parsing the JSON, took 0.06 ms at the median on the 2026-12-05 dump ([measurements](roadmap/m1-builder.md#store-experiment-results)).

## The document store

One store per entity type, three files, all written once and never modified:

| File | Contents |
|---|---|
| `release.dict` | The zstd dictionary for releases (112 KB) |
| `release.docs` | Every release document, compressed, one after the other, in MBID order |
| `release.idx` | One 24-byte record per document, in MBID order: the MBID, then where the document ends in `.docs` |

```
release.idx, 24 bytes a record          release.docs, byte ranges
MBID (16 bytes)    end (8 bytes)
0001a3…            1,104      ──────▶   [0 … 1,104)        document 0
0001b7…            2,391      ──────▶   [1,104 … 2,391)    document 1
0002f0…            3,012      ──────▶   [2,391 … 3,012)    document 2
…                  …                    …

document i = docs[end(i-1) … end(i)]                  (example values)
```

### Why each choice

| Choice | Why |
|---|---|
| **Documents shaped like the API's JSON** | A JSON lookup needs no conversion, and XML is written from the same parsed document. |
| **Linked entities embedded** | One read per lookup, instead of one per artist, recording or label. The repetition this creates is what the dictionary removes. |
| **No MBID inside the document** | The index already holds it: the server adds `"id"` when it answers. 36 bytes of text a dictionary cannot compress, saved on every document. |
| **MBIDs as 16 bytes, sorted** | Half the size of the text form, and the byte order equals the text order, so sorting is the same everywhere: in the builder (DuckDB sorts the text), in the files, in the search. |
| **A sorted array, not a tree** | Binary search over fixed-size records needs no pages, no pointers, no balancing. The index of all releases is 144 MB. |
| **End offsets only** | A document starts where the previous one ends: no length field and no extra record for the end of the file. |
| **One zstd frame per document** | Each document decompresses on its own, so a lookup never reads its neighbours. |
| **One dictionary per entity type** | A single small document compresses poorly: the compressor has seen nothing like it before. A dictionary trained on 100,000 documents of the same type gives it that knowledge: releases shrink from 9.7 GB to 6.9 GB, artists from 1.0 GB to 0.44 GB. |
| **Memory-mapped files** | The kernel's page cache is the only cache. The process itself holds 8 MB with one thread, 26 MB with eight: the files' pages are shared, cached when there is memory and dropped when there is not. |
| **Random-access advice** | The files are mapped with `MADV_RANDOM`, so the kernel reads only the pages a lookup touches. Without it, it read 345 KB around each one; with 4 GB of memory, release lookups fell from 10,900 to 660 a second ([M2 measurements](roadmap/m2-lookups.md#measurements)). |
| **Immutable files** | No locks, no journal, no write path: any number of threads read at once. A new dump is a new directory, swapped in whole. |

### Integrity

- The writer refuses an MBID that is not greater than the previous one, so the order and the absence of duplicates are guaranteed by construction.
- The reader refuses an index whose size is not a whole number of records, or whose last record does not end where the documents end.
- The same documents give byte-identical files, so a snapshot can be checked by its checksums.

## Redirects

When MusicBrainz merges two entities, the MBID of the one that disappears keeps working: it redirects to the one that stays. `release.redirects` holds one 32-byte record per merged MBID, sorted by it: the old MBID, then the current one.

The server (from M2) will search the documents first and, on a miss, the redirects, with the same binary search, then read the current entity's document. MusicBrainz points every redirect at the entity that survived, so there is never a chain to follow.

## Misc stores

`<entity>.misc` holds what `inc=aliases`, `annotation`, `tags`, `genres` and `ratings` add to a lookup: a document store like the entity's own, with the same MBIDs, read only when one of those values is asked for. Every entity type has one except genres (a genre lookup ignores `inc=`) and urls (none of these values applies).

```json
{"aliases": [{"name": "…", "sort-name": "…", "locale": "de", "type": "Artist name", "type-id": "…",
              "primary": true, "begin": null, "end": null, "ended": false}],
 "annotation": "…", "tags": [{"name": "rock", "count": 3}],
 "genres": [{"id": "…", "name": "rock", "disambiguation": "", "count": 3}],
 "rating": {"votes-count": 48, "value": 4.55}}
```

Only entities with at least one alias, annotation, positive tag or vote have a document; the server answers the others with the empty values (`[]`, `null`, `{"votes-count": 0, "value": null}`). `rating` exists only for the entity types MusicBrainz lets users rate: artist, event, label, place, recording, release group and work.

They are stores of their own, not keys of the entity's document, so a lookup without these values reads and decompresses no more than before, and the server can put the `id` in front of the stored bytes without parsing them. On the 2026-12-05 dump they are 2.5 GB of JSON before compression ([measurements](roadmap/m2-lookups.md#measurements)).

## Relationship stores

`<entity>.rels` holds what the 13 `<entity>-rels` values add: for each entity with relationships, the list of them in MusicBrainz's order ([compatibility](compatibility.md#lookups)), each with its target's short form embedded, as the [linked-entity decision](decisions.md) asks. Every entity type has one except genres, whose lookup ignores `inc=`.

```json
[{"type": "member of band", "type-id": "…", "direction": "backward", "begin": null, "end": null, "ended": false,
  "attributes": [], "attribute-values": {}, "attribute-ids": {}, "source-credit": "", "target-credit": "",
  "target-type": "artist", "artist": {"id": "…", "name": "…", "sort-name": "…", "disambiguation": "",
  "type": "Person", "type-id": "…", "country": "GB"}}]
```

The server keeps the relationships whose target type was asked for, and removes the targets' `artist-credit` unless `inc=artist-credits` is asked for too. The `-level-rels` values read the same stores for the release group, recordings and works a document names, at request time: stored per release, they would take 53 GB (recordings) and 500 GB (works) of JSON ([measured](roadmap/m2-lookups.md#size-of-the-inc-data)).

`cardinality.json` lists the relationship types whose ends are not both "few" (cardinality 0), as type MBID → `[first end, second end]`: `work-level-rels` shows only the relationships its work has few of. A store of its own, like the misc stores: relationships are the largest `inc=` data (53 GB of JSON before compression on the 2026-12-05 dump), and most lookups do not ask for them.

## Linked lists

The linked lists of `inc=` ([compatibility](compatibility.md#lookups)) each have a store, named after the entity and the list: `artist.recordings`, `artist.releases`, `artist.va-releases` (with `various-artists`), `artist.release-groups`, `artist.works`, `label.releases`, `recording.releases` and `release-group.releases`. Each holds, for every entity with a non-empty list, the whole list in MusicBrainz's order, with what `type=` and `status=` filter on, as the [linked-entity decision](decisions.md) asks: a list of MBIDs for recordings and works, of `[MBID, status, primary type, [secondary types]]` for releases and `[MBID, primary type, [secondary types]]` for release groups, names in lowercase as `type=` and `status=` write them.

```json
[["0a9b6c1e-…", "official", "album", []], ["5d3f2b7a-…", "promotion", "single", ["live"]]]
```

The server filters the list, takes the first 25, and reads their own documents for their summaries (and their misc documents if `inc=` asks for aliases, tags, genres or ratings).

## Manifest

`manifest.json` describes the snapshot and is written last, by an atomic rename: a directory without one is an incomplete snapshot and is never served.

```json
{
  "format": "1.4",
  "dump": "20261205-002220",
  "counts": { "artist": 3061239, "release": 5986825 },
  "files": [
    { "path": "release.docs", "size": 7244590630, "sha256": "…" }
  ]
}
```

| Check | When | Refused if |
|---|---|---|
| **Format version** | Opening | The major version is not one this server knows. A newer minor version is accepted. |
| **Paths** | Opening | A listed path is absolute or leaves the snapshot directory (`..`). |
| **Sizes** | Opening | A listed file is missing or has another size. Cheap: nothing is read. |
| **SHA-256** | Once, after a download | A file's content differs from the manifest. |

The manifest holds no build time or host name, so the same dump gives the same manifest.

Versions: **1.0** (M1) documents and redirects; **1.1** (M2) adds the misc stores; **1.2** (M2) adds the relationship stores; **1.3** (M2) adds `cardinality.json`; **1.4** (M2) adds the linked lists. A server cannot open a snapshot older than the stores it reads: it is missing their files, and says so.

## Measured against SQLite

Same documents, same dictionaries, same machine (8 vCPU, 32 GB), dump of 2026-12-05:

| | SQLite (rowid table, 64 KB pages) | This format |
|---|---|---|
| Release store | 7.37 GB | 7.05 GB |
| Cold release lookup, median | 0.80 ms | 0.08 ms |
| First read of 100,000 releases, 1 thread | 1,686 per second | 12,380 per second |
| Warm release lookups, 8 threads | 48,419 per second | 65,489 per second |
| Warm artist lookups, 8 threads | 251,057 per second | 831,478 per second |

SQLite reads two B-trees per lookup (the MBID index, then the table) in 64 KB pages; this format reads one small index page and the document's own bytes. All figures and the method: [M1 results](roadmap/m1-builder.md#store-experiment-results).

## Limits

- **Read-only by design.** Changing one document means building a new snapshot. That is the point: the data changes twice a week, with each dump.
- **A document is decompressed whole.** Very large releases (box sets with thousands of tracks) cost more to read than the median; they are rare.
- **Each document records its size** in its zstd frame, so the reader allocates exactly what it needs. It refuses a size over 256 MB, far above any real document, so a corrupt frame cannot make it allocate without bound.

## Planned

The same principles (built once, sorted, memory-mapped, immutable) apply to the other parts of a snapshot, built in later milestones:

| Part | Shape | Milestone |
|---|---|---|
| **Browse indexes** | Sorted (linked entity, sort key) → MBID, so a page of results is a range read | M5 |
| **Secondary keys** | Sorted disc ID, ISRC, ISWC and URL → MBIDs | M5 |
| **Search** | One Tantivy full-text index per entity type, with MusicBrainz's field names | M6 |
