-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Helpers and tables shared by the document queries.

CREATE OR REPLACE MACRO d(y, m, dd) AS
  nullif(concat_ws('-', lpad(y::VARCHAR, 4, '0'), lpad(m::VARCHAR, 2, '0'), lpad(dd::VARCHAR, 2, '0')), '');
CREATE OR REPLACE MACRO life(b_y, b_m, b_d, e_y, e_m, e_d, ended) AS
  {'begin': d(b_y, b_m, b_d), 'end': d(e_y, e_m, e_d), 'ended': ended};
-- Sort key of a partial date: an unknown month or day sorts after the known ones.
CREATE OR REPLACE MACRO dkey(y, m, dd) AS y::INTEGER * 10000 + coalesce(m, 13)::INTEGER * 100 + coalesce(dd, 32);

CREATE OR REPLACE TABLE country_code AS
SELECT area, min(code) AS code FROM iso_3166_1 GROUP BY area;

-- An area inside another entity: no type, ISO 3166-1 codes only when it has some.
CREATE OR REPLACE TABLE area_ref AS
SELECT a.id, a.name, json_merge_patch(
  to_json({'id': a.gid::VARCHAR, 'name': a.name, 'sort-name': a.name, 'disambiguation': a.comment,
           'type': NULL::VARCHAR, 'type-id': NULL::VARCHAR}),
  json_object('iso-3166-1-codes', i.codes)) AS ref
FROM area a
LEFT JOIN (SELECT area, list(code ORDER BY code) AS codes FROM iso_3166_1 GROUP BY area) i ON i.area = a.id;

CREATE OR REPLACE TABLE ac AS
SELECT n.artist_credit AS id,
  to_json(list({'name': n.name, 'joinphrase': n.join_phrase,
                'artist': {'id': a.gid::VARCHAR, 'name': a.name, 'sort-name': a.sort_name,
                           'disambiguation': a.comment, 'type': t.name, 'type-id': t.gid::VARCHAR,
                           'country': cc.code}}
               ORDER BY n.position)) AS credit
FROM artist_credit_name n
JOIN artist a ON a.id = n.artist
LEFT JOIN artist_type t ON t.id = a.type
LEFT JOIN country_code cc ON cc.area = a.area
GROUP BY n.artist_credit;

-- Release events, with and without a country, and their sort key.
CREATE OR REPLACE TABLE release_event AS
SELECT e.release, dkey(e.date_year, e.date_month, e.date_day) AS k, a.name AS country_name, cc.code,
  {'date': d(e.date_year, e.date_month, e.date_day), 'area': a.ref} AS ev
FROM release_country e
JOIN area_ref a ON a.id = e.country
LEFT JOIN country_code cc ON cc.area = e.country
UNION ALL
SELECT e.release, dkey(e.date_year, e.date_month, e.date_day), NULL, NULL,
  {'date': d(e.date_year, e.date_month, e.date_day), 'area': NULL::JSON}
FROM release_unknown_country e;

CREATE OR REPLACE TABLE rg_doc AS
SELECT rg.id, rg.gid, to_json({
  'title': rg.name, 'disambiguation': rg.comment,
  'primary-type': pt.name, 'primary-type-id': pt.gid::VARCHAR,
  'secondary-types': coalesce(st.names, []::VARCHAR[]),
  'secondary-type-ids': coalesce(st.ids, []::VARCHAR[]),
  'first-release-date': d(m.first_release_date_year, m.first_release_date_month, m.first_release_date_day),
  'artist-credit': ac.credit
}) AS doc
FROM release_group rg
LEFT JOIN ac ON ac.id = rg.artist_credit
LEFT JOIN release_group_primary_type pt ON pt.id = rg.type
LEFT JOIN release_group_meta m ON m.id = rg.id
LEFT JOIN (
  SELECT j.release_group, list(s.name ORDER BY s.name) AS names, list(s.gid::VARCHAR ORDER BY s.name) AS ids
  FROM release_group_secondary_type_join j
  JOIN release_group_secondary_type s ON s.id = j.secondary_type
  GROUP BY j.release_group
) st ON st.release_group = rg.id;
