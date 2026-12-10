-- SPDX-License-Identifier: AGPL-3.0-or-later
SELECT w.gid::VARCHAR AS id, to_json({
  'title': w.name, 'disambiguation': w.comment, 'type': t.name, 'type-id': t.gid::VARCHAR,
  'language': CASE WHEN len(wl.v) = 1 THEN wl.v[1] WHEN len(wl.v) > 1 THEN 'mul' END,
  'languages': coalesce(wl.v, []::VARCHAR[]),
  'iswcs': coalesce(i.v, []::VARCHAR[]),
  'attributes': coalesce(a.v, []::JSON[])
}) AS doc
FROM c w
LEFT JOIN work_type t ON t.id = w.type
LEFT JOIN (SELECT wl.work, list(l.iso_code_3 ORDER BY l.iso_code_3) AS v
           FROM work_language wl JOIN language l ON l.id = wl.language
           WHERE wl.work IN (SELECT id FROM c) GROUP BY wl.work) wl ON wl.work = w.id
LEFT JOIN (SELECT work, list(iswc ORDER BY iswc) AS v FROM iswc
           WHERE work IN (SELECT id FROM c) GROUP BY work) i ON i.work = w.id
LEFT JOIN (
  SELECT wa.work, list(json_merge_patch(
      to_json({'type': wt.name, 'type-id': wt.gid::VARCHAR,
               'value': coalesce(av.value, wa.work_attribute_text)}),
      json_object('value-id', av.gid::VARCHAR))
    ORDER BY wt.name, coalesce(av.value, wa.work_attribute_text)) AS v
  FROM work_attribute wa
  JOIN work_attribute_type wt ON wt.id = wa.work_attribute_type
  LEFT JOIN work_attribute_type_allowed_value av ON av.id = wa.work_attribute_type_allowed_value
  WHERE wa.work IN (SELECT id FROM c)
  GROUP BY wa.work
) a ON a.work = w.id
