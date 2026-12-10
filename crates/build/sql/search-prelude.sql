-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Tables shared by the search queries.

-- An artist credit as printed, and in a search hit's short form.
CREATE OR REPLACE TABLE ac_search AS
SELECT n.artist_credit AS id,
  string_agg(n.name || n.join_phrase, '' ORDER BY n.position) AS text,
  to_json(list({'name': n.name, 'joinphrase': nullif(n.join_phrase, ''),
                'artist': {'id': a.gid::VARCHAR, 'name': a.name, 'sort-name': a.sort_name,
                           'disambiguation': nullif(a.comment, '')}}
               ORDER BY n.position)) AS credit
FROM artist_credit_name n
JOIN artist a ON a.id = n.artist
GROUP BY n.artist_credit;

-- A release group in a search hit.
CREATE OR REPLACE TABLE rg_search AS
SELECT rg.id, rg.gid, pt.name AS ptype, to_json({
  'id': rg.gid::VARCHAR, 'type-id': pt.gid::VARCHAR, 'primary-type-id': pt.gid::VARCHAR,
  'title': rg.name, 'primary-type': pt.name,
  'secondary-types': nullif(st.names, []::VARCHAR[]), 'secondary-type-ids': nullif(st.ids, []::VARCHAR[])
}) AS doc
FROM release_group rg
LEFT JOIN release_group_primary_type pt ON pt.id = rg.type
LEFT JOIN (
  SELECT j.release_group, list(t.name ORDER BY t.name) AS names, list(t.gid::VARCHAR ORDER BY t.name) AS ids
  FROM release_group_secondary_type_join j JOIN release_group_secondary_type t ON t.id = j.secondary_type
  GROUP BY j.release_group
) st ON st.release_group = rg.id;

-- A release's part of a search hit, shared by the release and recording hits.
CREATE OR REPLACE TABLE release_search AS
SELECT r.id, r.gid, r.name, rs.name AS status, rg.ptype, rg.gid AS rgid, ac.text AS artist,
  coalesce(mc.media, 0) AS media, coalesce(mc.tracks, 0) AS tracks, {
  'id': r.gid::VARCHAR, 'status-id': rs.gid::VARCHAR, 'packaging-id': rp.gid::VARCHAR,
  'count': coalesce(mc.media, 0), 'title': r.name, 'status': rs.name, 'packaging': rp.name,
  'disambiguation': nullif(r.comment, ''),
  'text-representation': {'language': l.iso_code_3, 'script': s.iso_code},
  'artist-credit': ac.credit, 'release-group': rg.doc,
  'date': ev.events[1].date, 'country': ev.codes[1], 'release-events': ev.events,
  'barcode': r.barcode, 'track-count': coalesce(mc.tracks, 0)
} AS part
FROM release r
LEFT JOIN release_status rs ON rs.id = r.status
LEFT JOIN release_packaging rp ON rp.id = r.packaging
LEFT JOIN language l ON l.id = r.language
LEFT JOIN script s ON s.id = r.script
LEFT JOIN ac_search ac ON ac.id = r.artist_credit
LEFT JOIN rg_search rg ON rg.id = r.release_group
LEFT JOIN (SELECT release, count(*) AS media, sum(track_count) AS tracks FROM medium GROUP BY release) mc
  ON mc.release = r.id
LEFT JOIN (
  SELECT release,
    list(ev ORDER BY k NULLS LAST, country_name NULLS LAST) AS events,
    list(code ORDER BY k NULLS LAST, country_name NULLS LAST) AS codes
  FROM release_event GROUP BY release
) ev ON ev.release = r.id;
