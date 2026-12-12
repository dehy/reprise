-- SPDX-License-Identifier: AGPL-3.0-or-later
SELECT r.gid::VARCHAR AS id, to_json({
  'title': r.name, 'disambiguation': r.comment,
  'status': rs.name, 'status-id': rs.gid::VARCHAR,
  'packaging': rp.name, 'packaging-id': rp.gid::VARCHAR,
  'quality': CASE r.quality WHEN 0 THEN 'low' WHEN 2 THEN 'high' ELSE 'normal' END,
  'barcode': r.barcode, 'asin': m.amazon_asin,
  'date': ev.events[1].date, 'country': ev.codes[1],
  'release-events': coalesce(ev.events, []),
  'text-representation': {'language': l.iso_code_3, 'script': s.iso_code},
  'cover-art-archive': {'artwork': coalesce(ca.n, 0) > 0, 'count': coalesce(ca.n, 0),
                        'front': coalesce(ca.front, false), 'back': coalesce(ca.back, false),
                        'darkened': coalesce(m.cover_art_presence = 'darkened', false)},
  'artist-credit': ac.credit,
  'release-group': json_merge_patch(rg.doc, json_object('id', rg.gid::VARCHAR)),
  'label-info': coalesce(li.v, []),
  'media': coalesce(me.v, [])
}) AS doc
FROM c r
LEFT JOIN release_status rs ON rs.id = r.status
LEFT JOIN release_packaging rp ON rp.id = r.packaging
LEFT JOIN release_meta m ON m.id = r.id
LEFT JOIN language l ON l.id = r.language
LEFT JOIN script s ON s.id = r.script
LEFT JOIN ac ON ac.id = r.artist_credit
LEFT JOIN rg_doc rg ON rg.id = r.release_group
LEFT JOIN (
  SELECT release,
    list(ev ORDER BY k NULLS LAST, country_name NULLS LAST) AS events,
    list(code ORDER BY k NULLS LAST, country_name NULLS LAST) AS codes
  FROM release_event WHERE release IN (SELECT id FROM c) GROUP BY release
) ev ON ev.release = r.id
LEFT JOIN (
  SELECT a.release, count(DISTINCT a.id) AS n,
    bool_or(t.name = 'Front') AS front, bool_or(t.name = 'Back') AS back
  FROM cover_art a
  LEFT JOIN cover_art_type ct ON ct.id = a.id
  LEFT JOIN art_type t ON t.id = ct.type_id
  WHERE a.release IN (SELECT id FROM c)
  GROUP BY a.release
) ca ON ca.release = r.id
LEFT JOIN (
  SELECT rl.release, list({
    'catalog-number': rl.catalog_number,
    'label': CASE WHEN lb.id IS NOT NULL THEN {
      'id': lb.gid::VARCHAR, 'name': lb.name, 'sort-name': lb.name, 'disambiguation': lb.comment,
      'type': lt.name, 'type-id': lt.gid::VARCHAR, 'label-code': lb.label_code} END
  } ORDER BY rl.id) AS v
  FROM release_label rl
  LEFT JOIN label lb ON lb.id = rl.label
  LEFT JOIN label_type lt ON lt.id = lb.type
  WHERE rl.release IN (SELECT id FROM c)
  GROUP BY rl.release
) li ON li.release = r.id
LEFT JOIN (
  SELECT md.release, list({
    'id': md.gid::VARCHAR, 'position': md.position, 'title': md.name, 'format': mf.name, 'format-id': mf.gid::VARCHAR,
    'track-count': md.track_count, 'track-offset': 0, 'tracks': coalesce(tr.v, [])
  } ORDER BY md.position) AS v
  FROM medium md
  LEFT JOIN medium_format mf ON mf.id = md.format
  LEFT JOIN (
    SELECT t.medium, list({
      'id': t.gid::VARCHAR, 'position': t.position, 'number': t.number, 'title': t.name,
      'length': t.length, 'artist-credit': tac.credit,
      'recording': {'id': rec.gid::VARCHAR, 'title': rec.name, 'length': rec.length,
                    'video': rec.video, 'disambiguation': rec.comment, 'artist-credit': rac.credit,
                    'first-release-date': rf.date, 'isrcs': coalesce(ri.v, [])}
    } ORDER BY t.position) AS v
    FROM track t
    JOIN medium mm ON mm.id = t.medium AND mm.release IN (SELECT id FROM c)
    JOIN recording rec ON rec.id = t.recording
    LEFT JOIN ac tac ON tac.id = t.artist_credit
    LEFT JOIN ac rac ON rac.id = rec.artist_credit
    -- ISRCs in byte order; the server removes them unless `inc=isrcs` asks for them.
    LEFT JOIN (
      SELECT i.recording, list(i.isrc ORDER BY i.isrc) AS v
      FROM isrc i
      WHERE i.recording IN (
        SELECT t3.recording FROM track t3 JOIN medium m3 ON m3.id = t3.medium
        WHERE m3.release IN (SELECT id FROM c))
      GROUP BY i.recording
    ) ri ON ri.recording = rec.id
    -- The earliest release date of the recording, for the recordings of this chunk.
    LEFT JOIN (
      SELECT t2.recording, arg_min(e.ev.date, e.k) AS date
      FROM track t2
      JOIN medium m2 ON m2.id = t2.medium
      JOIN release_event e ON e.release = m2.release
      WHERE e.k IS NOT NULL AND t2.recording IN (
        SELECT t3.recording FROM track t3 JOIN medium m3 ON m3.id = t3.medium
        WHERE m3.release IN (SELECT id FROM c))
      GROUP BY t2.recording
    ) rf ON rf.recording = rec.id
    GROUP BY t.medium
  ) tr ON tr.medium = md.id
  WHERE md.release IN (SELECT id FROM c)
  GROUP BY md.release
) me ON me.release = r.id
