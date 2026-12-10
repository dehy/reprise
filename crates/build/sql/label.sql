-- SPDX-License-Identifier: AGPL-3.0-or-later
SELECT l.gid::VARCHAR AS id, to_json({
  'name': l.name, 'sort-name': l.name, 'disambiguation': l.comment,
  'type': t.name, 'type-id': t.gid::VARCHAR, 'label-code': l.label_code,
  'country': cc.code, 'area': ar.ref,
  'life-span': life(l.begin_date_year, l.begin_date_month, l.begin_date_day,
                    l.end_date_year, l.end_date_month, l.end_date_day, l.ended),
  'ipis': coalesce(ip.v, []::VARCHAR[]), 'isnis': coalesce(isn.v, []::VARCHAR[])
}) AS doc
FROM c l
LEFT JOIN label_type t ON t.id = l.type
LEFT JOIN country_code cc ON cc.area = l.area
LEFT JOIN area_ref ar ON ar.id = l.area
LEFT JOIN (SELECT label, list(ipi ORDER BY ipi) AS v FROM label_ipi
           WHERE label IN (SELECT id FROM c) GROUP BY label) ip ON ip.label = l.id
LEFT JOIN (SELECT label, list(isni ORDER BY isni) AS v FROM label_isni
           WHERE label IN (SELECT id FROM c) GROUP BY label) isn ON isn.label = l.id
