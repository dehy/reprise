-- SPDX-License-Identifier: AGPL-3.0-or-later
SELECT a.gid::VARCHAR AS id, json_merge_patch(to_json({
  'name': a.name, 'sort-name': a.name, 'disambiguation': a.comment,
  'type': t.name, 'type-id': t.gid::VARCHAR,
  'life-span': life(a.begin_date_year, a.begin_date_month, a.begin_date_day,
                    a.end_date_year, a.end_date_month, a.end_date_day, a.ended)
}), json_object('iso-3166-1-codes', i1.codes, 'iso-3166-2-codes', i2.codes, 'iso-3166-3-codes', i3.codes)) AS doc
FROM c a
LEFT JOIN area_type t ON t.id = a.type
LEFT JOIN (SELECT area, list(code ORDER BY code) AS codes FROM iso_3166_1 GROUP BY area) i1 ON i1.area = a.id
LEFT JOIN (SELECT area, list(code ORDER BY code) AS codes FROM iso_3166_2 GROUP BY area) i2 ON i2.area = a.id
LEFT JOIN (SELECT area, list(code ORDER BY code) AS codes FROM iso_3166_3 GROUP BY area) i3 ON i3.area = a.id
