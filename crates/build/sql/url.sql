-- SPDX-License-Identifier: AGPL-3.0-or-later
SELECT u.gid::VARCHAR AS id, to_json({'resource': u.url}) AS doc
FROM c u
