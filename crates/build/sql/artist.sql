-- SPDX-License-Identifier: AGPL-3.0-or-later
SELECT a.gid::VARCHAR AS id, to_json({
  'name': a.name, 'sort-name': a.sort_name, 'disambiguation': a.comment,
  'type': t.name, 'type-id': t.gid::VARCHAR, 'gender': g.name, 'gender-id': g.gid::VARCHAR,
  'country': cc.code, 'area': ar.ref, 'begin-area': ba.ref, 'end-area': ea.ref,
  'life-span': life(a.begin_date_year, a.begin_date_month, a.begin_date_day,
                    a.end_date_year, a.end_date_month, a.end_date_day, a.ended),
  'ipis': coalesce(ip.v, []::VARCHAR[]), 'isnis': coalesce(isn.v, []::VARCHAR[])
}) AS doc
FROM c a
LEFT JOIN artist_type t ON t.id = a.type
LEFT JOIN gender g ON g.id = a.gender
LEFT JOIN country_code cc ON cc.area = a.area
LEFT JOIN area_ref ar ON ar.id = a.area
LEFT JOIN area_ref ba ON ba.id = a.begin_area
LEFT JOIN area_ref ea ON ea.id = a.end_area
LEFT JOIN (SELECT artist, list(ipi ORDER BY ipi) AS v FROM artist_ipi
           WHERE artist IN (SELECT id FROM c) GROUP BY artist) ip ON ip.artist = a.id
LEFT JOIN (SELECT artist, list(isni ORDER BY isni) AS v FROM artist_isni
           WHERE artist IN (SELECT id FROM c) GROUP BY artist) isn ON isn.artist = a.id
