-- SPDX-License-Identifier: AGPL-3.0-or-later
-- One row per recording of the chunk `c`: its searched fields, with those of
-- every release it is on, and its hit.
SELECT rec.gid::VARCHAR AS id, rec.name AS recording, [ac.text] AS artist, rec.comment AS comment,
  coalesce(o.titles, []) AS release, coalesce(o.statuses, []) AS status, coalesce(o.ptypes, []) AS primarytype,
  coalesce(o.rgids, []) AS rgid, coalesce(o.reids, []) AS reid,
  to_json({'id': rec.gid::VARCHAR, 'title': rec.name, 'length': rec.length, 'video': CASE WHEN rec.video THEN true END,
           'disambiguation': nullif(rec.comment, ''), 'artist-credit': ac.credit,
           'releases': o.parts}) AS hit
FROM c rec
LEFT JOIN ac_search ac ON ac.id = rec.artist_credit
LEFT JOIN (
  SELECT t.recording,
    list(DISTINCT rs.name) AS titles, list(DISTINCT lower(rs.status)) FILTER (rs.status IS NOT NULL) AS statuses,
    list(DISTINCT lower(rs.ptype)) FILTER (rs.ptype IS NOT NULL) AS ptypes,
    list(DISTINCT rs.rgid::VARCHAR) AS rgids, list(DISTINCT rs.gid::VARCHAR) AS reids,
    list(json_merge_patch(to_json(rs.part), to_json({'media': [{
      'id': md.gid::VARCHAR, 'position': md.position, 'format': mf.name,
      'track': [{'id': t.gid::VARCHAR, 'number': t.number, 'title': t.name, 'length': t.length}],
      'track-count': md.track_count, 'track-offset': t.position - 1}]})) ORDER BY rs.gid) AS parts
  FROM track t
  JOIN medium md ON md.id = t.medium
  LEFT JOIN medium_format mf ON mf.id = md.format
  JOIN release_search rs ON rs.id = md.release
  WHERE t.recording IN (SELECT id FROM c)
  GROUP BY t.recording
) o ON o.recording = rec.id
