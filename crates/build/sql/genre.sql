-- SPDX-License-Identifier: AGPL-3.0-or-later
SELECT g.gid::VARCHAR AS id, to_json({'name': g.name, 'disambiguation': g.comment}) AS doc
FROM c g
