-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Tables shared by the search queries. Search hits leave out what has no
-- value: `nn` drops null members of objects, at every depth but inside lists.

CREATE OR REPLACE MACRO nn(x) AS json_merge_patch('{}', to_json(x));

-- An area in a release event.
CREATE OR REPLACE TABLE area_search AS
SELECT a.id, nn({'id': a.gid::VARCHAR, 'name': a.name, 'sort-name': a.name, 'iso-3166-1-codes': i.codes}) AS doc
FROM area a
LEFT JOIN (SELECT area, list(code ORDER BY code) AS codes FROM iso_3166_1 GROUP BY area) i ON i.area = a.id;

-- A release's events, earliest first, and its first date and country. Search
-- hits show only the events with a country; one without a date has `""`.
CREATE OR REPLACE TABLE event_search AS
WITH e AS (
  SELECT release, country, dkey(date_year, date_month, date_day) AS k, coalesce(d(date_year, date_month, date_day), '') AS date
  FROM release_country
)
SELECT e.release,
  list(nn({'date': e.date, 'area': ar.doc}) ORDER BY e.k NULLS LAST, a.name NULLS LAST) AS events,
  arg_min(e.date, coalesce(e.k, 99999999)) AS date, arg_min(cc.code, coalesce(e.k, 99999999)) AS country,
  min(e.k) AS k
FROM e
LEFT JOIN area a ON a.id = e.country
LEFT JOIN area_search ar ON ar.id = e.country
LEFT JOIN country_code cc ON cc.area = e.country
GROUP BY e.release;

-- An artist credit: its MBID, as printed, and in a hit, with the artists'
-- aliases (recording hits) or without (release hits).
CREATE OR REPLACE TABLE ac_search AS
WITH al AS (
  -- Nulls stay in aliases, but an alias without a type has no `type-id`.
  SELECT x.artist, list(CASE WHEN t.gid IS NULL THEN to_json({'sort-name': x.sort_name, 'name': x.name,
        'locale': x.locale, 'type': NULL::VARCHAR, 'primary': CASE WHEN x.primary_for_locale THEN true END,
        'begin-date': d(x.begin_date_year, x.begin_date_month, x.begin_date_day),
        'end-date': d(x.end_date_year, x.end_date_month, x.end_date_day)})
      ELSE to_json({'sort-name': x.sort_name, 'type-id': t.gid::VARCHAR, 'name': x.name, 'locale': x.locale,
        'type': t.name, 'primary': CASE WHEN x.primary_for_locale THEN true END,
        'begin-date': d(x.begin_date_year, x.begin_date_month, x.begin_date_day),
        'end-date': d(x.end_date_year, x.end_date_month, x.end_date_day)}) END ORDER BY x.id) AS v
  FROM artist_alias x LEFT JOIN artist_alias_type t ON t.id = x.type
  GROUP BY x.artist
)
SELECT n.artist_credit AS id, any_value(c.gid)::VARCHAR AS gid,
  string_agg(n.name || n.join_phrase, '' ORDER BY n.position) AS text,
  list(nn({'joinphrase': nullif(n.join_phrase, ''), 'name': n.name,
           'artist': {'id': a.gid::VARCHAR, 'name': a.name, 'sort-name': a.sort_name,
                      'disambiguation': nullif(a.comment, '')}}) ORDER BY n.position) AS credit,
  list(nn({'joinphrase': nullif(n.join_phrase, ''), 'name': n.name,
           'artist': {'id': a.gid::VARCHAR, 'name': a.name, 'sort-name': a.sort_name,
                      'disambiguation': nullif(a.comment, ''), 'aliases': al.v}}) ORDER BY n.position) AS aliased
FROM artist_credit_name n
JOIN artist a ON a.id = n.artist
LEFT JOIN artist_credit c ON c.id = n.artist_credit
LEFT JOIN al ON al.artist = a.id
GROUP BY n.artist_credit;

-- A release group in a hit. `type-id` is MusicBrainz's older single type:
-- an album's secondary type when it has one, else the primary type.
CREATE OR REPLACE TABLE rg_search AS
SELECT rg.id, rg.gid, pt.name AS ptype, nn({
  'id': rg.gid::VARCHAR, 'type-id': CASE WHEN pt.name = 'Album' AND st.ids IS NOT NULL THEN st.ids[1] ELSE pt.gid::VARCHAR END, 'primary-type-id': pt.gid::VARCHAR,
  'title': rg.name, 'disambiguation': nullif(rg.comment, ''), 'primary-type': pt.name,
  'secondary-types': st.names, 'secondary-type-ids': st.ids
}) AS doc
FROM release_group rg
LEFT JOIN release_group_primary_type pt ON pt.id = rg.type
LEFT JOIN (
  SELECT j.release_group, list(t.name ORDER BY t.id) AS names, list(t.gid::VARCHAR ORDER BY t.id) AS ids
  FROM release_group_secondary_type_join j JOIN release_group_secondary_type t ON t.id = j.secondary_type
  GROUP BY j.release_group
) st ON st.release_group = rg.id;

-- What both kinds of hits show of a release, and its searched values.
CREATE OR REPLACE TABLE release_search AS
SELECT r.id, r.gid, r.name, r.comment, r.artist_credit AS ac_id, r.barcode, r.packaging, r.language, r.script, rs.name AS status,
  rs.gid AS status_gid, rg.ptype, rg.gid AS rgid, rg.doc AS rg_doc,
  ac.text AS artist, ac.gid AS ac_gid, ac.credit, ev.events, ev.date, ev.country, ev.k,
  coalesce(mc.media, 0) AS media, coalesce(mc.tracks, 0) AS tracks
FROM release r
LEFT JOIN release_status rs ON rs.id = r.status
LEFT JOIN ac_search ac ON ac.id = r.artist_credit
LEFT JOIN rg_search rg ON rg.id = r.release_group
LEFT JOIN event_search ev ON ev.release = r.id
LEFT JOIN (SELECT release, count(*) AS media, sum(track_count) AS tracks FROM medium GROUP BY release) mc
  ON mc.release = r.id;
