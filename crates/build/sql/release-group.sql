-- SPDX-License-Identifier: AGPL-3.0-or-later
SELECT g.gid::VARCHAR AS id, d.doc
FROM c g
JOIN rg_doc d ON d.id = g.id
