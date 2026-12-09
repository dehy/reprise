-- SPDX-License-Identifier: AGPL-3.0-or-later
SELECT i.gid::VARCHAR AS id, to_json({
  'name': i.name, 'disambiguation': i.comment, 'type': t.name, 'type-id': t.gid::VARCHAR,
  'description': coalesce(i.description, '')
}) AS doc
FROM c i
LEFT JOIN instrument_type t ON t.id = i.type
