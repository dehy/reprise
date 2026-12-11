-- SPDX-License-Identifier: AGPL-3.0-or-later
-- One row per release of the chunk `c`: its searched fields and its hit.
SELECT r.gid::VARCHAR AS id, r.name AS release, [rs.artist] AS artist,
  nn({'id': r.gid::VARCHAR, 'status-id': rs.status_gid::VARCHAR, 'packaging-id': rp.gid::VARCHAR,
    'artist-credit-id': rs.ac_gid, 'count': rs.media, 'title': r.name, 'status': rs.status,
    'disambiguation': nullif(r.comment, ''), 'packaging': rp.name,
    'text-representation': CASE WHEN coalesce(l.iso_code_3, s.iso_code) IS NOT NULL
      THEN {'language': l.iso_code_3, 'script': s.iso_code} END,
    'artist-credit': rs.credit, 'release-group': rs.rg_doc,
    'date': rs.date, 'country': rs.country, 'release-events': rs.events,
    'barcode': r.barcode, 'asin': m.amazon_asin, 'label-info': li.v,
    'track-count': rs.tracks, 'media': me.v, 'tags': tg.v}) AS hit
FROM c r
JOIN release_search rs ON rs.id = r.id
LEFT JOIN release_packaging rp ON rp.id = r.packaging
LEFT JOIN language l ON l.id = r.language
LEFT JOIN script s ON s.id = r.script
LEFT JOIN release_meta m ON m.id = r.id
LEFT JOIN (
  SELECT rl.release, list(nn({'catalog-number': rl.catalog_number,
    'label': CASE WHEN lb.id IS NOT NULL THEN {'id': lb.gid::VARCHAR, 'name': lb.name} END}) ORDER BY rl.id) AS v
  FROM release_label rl LEFT JOIN label lb ON lb.id = rl.label
  WHERE rl.release IN (SELECT id FROM c) GROUP BY rl.release
) li ON li.release = r.id
LEFT JOIN (
  SELECT md.release, list(nn({'id': md.gid::VARCHAR, 'format': mf.name, 'disc-count': coalesce(dc.n, 0),
    'track-count': md.track_count}) ORDER BY md.position) AS v
  FROM medium md LEFT JOIN medium_format mf ON mf.id = md.format
  LEFT JOIN (SELECT medium, count(*) AS n FROM medium_cdtoc GROUP BY medium) dc ON dc.medium = md.id
  WHERE md.release IN (SELECT id FROM c) GROUP BY md.release
) me ON me.release = r.id
LEFT JOIN (
  SELECT x.release, list({'count': x.count, 'name': t.name} ORDER BY t.id) AS v
  FROM release_tag x JOIN tag t ON t.id = x.tag
  WHERE x.release IN (SELECT id FROM c) GROUP BY x.release
) tg ON tg.release = r.id
