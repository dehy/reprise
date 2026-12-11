-- SPDX-License-Identifier: AGPL-3.0-or-later
-- One row per recording of the chunk `c`: its searched fields, with those of
-- every release it is on, and its hit. A recording that is no video has
-- `"video":null`, the one null MusicBrainz keeps: written as a marker that
-- the builder replaces, since `nn` would drop it.
SELECT rec.gid::VARCHAR AS id, rec.name AS recording, [ac.text] AS artist, rec.comment AS comment,
  coalesce(o.titles, []) AS release, coalesce(o.statuses, []) AS status, coalesce(o.ptypes, []) AS primarytype,
  coalesce(o.rgids, []) AS rgid, coalesce(o.reids, []) AS reid,
  nn({'id': rec.gid::VARCHAR, 'artist-credit-id': ac.gid, 'title': rec.name, 'length': rec.length,
      'disambiguation': nullif(rec.comment, ''),
      'video': CASE WHEN rec.video THEN 'true'::JSON ELSE '"reprise:null"'::JSON END,
      'artist-credit': ac.aliased, 'first-release-date': fr.date, 'releases': o.parts,
      'isrcs': i.v, 'tags': tg.v}) AS hit
FROM c rec
LEFT JOIN ac_search ac ON ac.id = rec.artist_credit
LEFT JOIN (
  SELECT t.recording,
    list(DISTINCT rs.name) AS titles, list(DISTINCT lower(rs.status)) FILTER (rs.status IS NOT NULL) AS statuses,
    list(DISTINCT lower(rs.ptype)) FILTER (rs.ptype IS NOT NULL) AS ptypes,
    list(DISTINCT rs.rgid::VARCHAR) AS rgids, list(DISTINCT rs.gid::VARCHAR) AS reids,
    -- A release credited like the recording shows no credit of its own.
    list(nn({'id': rs.gid::VARCHAR, 'status-id': rs.status_gid::VARCHAR,
      'artist-credit-id': CASE WHEN rs.ac_id <> r2.artist_credit THEN rs.ac_gid END,
      'count': rs.media, 'title': rs.name, 'status': rs.status, 'disambiguation': nullif(rs.comment, ''),
      'artist-credit': CASE WHEN rs.ac_id <> r2.artist_credit THEN rs.credit END, 'release-group': rs.rg_doc, 'date': rs.date, 'country': rs.country,
      'release-events': rs.events, 'track-count': rs.tracks,
      'media': [nn({'id': md.gid::VARCHAR, 'position': md.position, 'format': mf.name,
        'track': [nn({'id': t.gid::VARCHAR, 'number': t.number, 'title': t.name, 'length': t.length})],
        'track-count': md.track_count, 'track-offset': t.position - 1})]}) ORDER BY rs.gid) AS parts
  FROM track t
  JOIN recording r2 ON r2.id = t.recording
  JOIN medium md ON md.id = t.medium
  LEFT JOIN medium_format mf ON mf.id = md.format
  JOIN release_search rs ON rs.id = md.release
  WHERE t.recording IN (SELECT id FROM c)
  GROUP BY t.recording
) o ON o.recording = rec.id
-- The earliest date of any release event, with a country or not.
LEFT JOIN (
  SELECT t.recording, arg_min((e.ev).date, e.k) AS date
  FROM track t JOIN medium m ON m.id = t.medium JOIN release_event e ON e.release = m.release
  WHERE e.k IS NOT NULL AND t.recording IN (SELECT id FROM c)
  GROUP BY t.recording
) fr ON fr.recording = rec.id
LEFT JOIN (
  SELECT recording, list(isrc ORDER BY id) AS v FROM isrc WHERE recording IN (SELECT id FROM c) GROUP BY recording
) i ON i.recording = rec.id
LEFT JOIN (
  SELECT x.recording, list({'count': x.count, 'name': t.name} ORDER BY t.id) AS v
  FROM recording_tag x JOIN tag t ON t.id = x.tag
  WHERE x.recording IN (SELECT id FROM c) GROUP BY x.recording
) tg ON tg.recording = rec.id
