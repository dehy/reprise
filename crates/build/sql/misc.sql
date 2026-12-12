-- SPDX-License-Identifier: AGPL-3.0-or-later
-- The genres of the entities in `c`, whose table is `{t}`, for those that
-- have any: the tags with a genre's name, voted above zero, by name.
SELECT x.gid::VARCHAR AS id, to_json({'genres': list({
  'id': ge.gid::VARCHAR, 'name': ge.name, 'disambiguation': ge.comment, 'count': e.count
} ORDER BY ge.name)}) AS doc
FROM c x
JOIN {t}_tag e ON e.{t} = x.id
JOIN tag g ON g.id = e.tag
JOIN genre ge ON ge.name = g.name
WHERE e.count > 0
GROUP BY x.gid
