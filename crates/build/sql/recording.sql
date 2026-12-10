-- SPDX-License-Identifier: AGPL-3.0-or-later
SELECT r.gid::VARCHAR AS id, to_json({
  'title': r.name, 'disambiguation': r.comment, 'length': r.length, 'video': r.video,
  'first-release-date': f.date, 'artist-credit': ac.credit
}) AS doc
FROM c r
LEFT JOIN ac ON ac.id = r.artist_credit
LEFT JOIN (
  SELECT t.recording, arg_min(e.ev.date, e.k) AS date
  FROM track t
  JOIN medium m ON m.id = t.medium
  JOIN release_event e ON e.release = m.release
  WHERE t.recording IN (SELECT id FROM c) AND e.k IS NOT NULL
  GROUP BY t.recording
) f ON f.recording = r.id
