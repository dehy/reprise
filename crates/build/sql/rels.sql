-- SPDX-License-Identifier: AGPL-3.0-or-later
-- The relationships of the entities in `c`, of type `{t}`, in MusicBrainz's
-- order: target type, relationship type name, dates (unknown last), ended,
-- then the ordering entity's name in MusicBrainz's collation, and ids. The
-- object is written as text: its target's key is the target type.
SELECT x.gid::VARCHAR AS id, to_json(list((
  -- The last key is `target-type`, a string: the only `}` trimmed is the object's.
  rtrim(to_json({
    'type': lt.name, 'type-id': lt.gid::VARCHAR, 'direction': r.dir,
    'begin': d(l.begin_date_year, l.begin_date_month, l.begin_date_day),
    'end': d(l.end_date_year, l.end_date_month, l.end_date_day), 'ended': l.ended,
    'attributes': coalesce(la.names, '[]'::JSON), 'attribute-values': coalesce(la.vals, '{}'::JSON),
    'attribute-ids': coalesce(la.ids, '{}'::JSON),
    'source-credit': r.sc, 'target-credit': r.tc, 'target-type': r.tt
  })::VARCHAR, '}')
  || CASE WHEN r.link_order > 0 THEN ',"ordering-key":' || r.link_order ELSE '' END
  || CASE WHEN la.credits IS NOT NULL THEN ',"attribute-credits":' || la.credits ELSE '' END
  || ',"' || r.tt || '":' || t.v::VARCHAR || '}')::JSON
  ORDER BY r.tt, lt.name,
    l.begin_date_year NULLS LAST, l.begin_date_month NULLS LAST, l.begin_date_day NULLS LAST,
    l.end_date_year NULLS LAST, l.end_date_month NULLS LAST, l.end_date_day NULLS LAST, l.ended,
    k.k, o.name, r.ord, r.id)) AS doc
FROM c x
JOIN rel r ON r.st = '{t}' AND r.src = x.id
JOIN link l ON l.id = r.link
JOIN link_type lt ON lt.id = l.link_type
LEFT JOIN link_attr la ON la.link = r.link
JOIN target t ON t.tt = r.tt AND t.id = r.tgt
JOIN target o ON o.tt = r.tt AND o.id = r.ord
LEFT JOIN target_key k ON k.tt = r.tt AND k.id = r.ord
GROUP BY x.gid
