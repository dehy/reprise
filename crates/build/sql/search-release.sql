-- SPDX-License-Identifier: AGPL-3.0-or-later
-- One row per release of the chunk `c`: its searched fields and its hit.
SELECT r.gid::VARCHAR AS id, r.name AS release, [rp.artist] AS artist,
  to_json(json_merge_patch(to_json(rp.part), to_json({
    'asin': m.amazon_asin, 'label-info': li.v, 'media': me.v}))) AS hit
FROM c r
JOIN release_search rp ON rp.id = r.id
LEFT JOIN release_meta m ON m.id = r.id
LEFT JOIN (
  SELECT rl.release, list({'catalog-number': rl.catalog_number,
    'label': CASE WHEN lb.id IS NOT NULL THEN {'id': lb.gid::VARCHAR, 'name': lb.name} END} ORDER BY rl.id) AS v
  FROM release_label rl LEFT JOIN label lb ON lb.id = rl.label
  WHERE rl.release IN (SELECT id FROM c) GROUP BY rl.release
) li ON li.release = r.id
LEFT JOIN (
  SELECT md.release, list({'id': md.gid::VARCHAR, 'format': mf.name, 'track-count': md.track_count}
    ORDER BY md.position) AS v
  FROM medium md LEFT JOIN medium_format mf ON mf.id = md.format
  WHERE md.release IN (SELECT id FROM c) GROUP BY md.release
) me ON me.release = r.id
