-- SPDX-License-Identifier: AGPL-3.0-or-later
SELECT s.gid::VARCHAR AS id, to_json({
  'name': s.name, 'disambiguation': s.comment, 'type': t.name, 'type-id': t.gid::VARCHAR
}) AS doc
FROM c s
LEFT JOIN series_type t ON t.id = s.type
