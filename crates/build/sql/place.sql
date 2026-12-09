-- SPDX-License-Identifier: AGPL-3.0-or-later
SELECT p.gid::VARCHAR AS id, to_json({
  'name': p.name, 'disambiguation': p.comment, 'type': t.name, 'type-id': t.gid::VARCHAR,
  'address': coalesce(p.address, ''), 'area': ar.ref,
  -- PostgreSQL writes a point as (latitude,longitude).
  'coordinates': CASE WHEN p.coordinates IS NOT NULL THEN {
    'latitude': split_part(trim(p.coordinates, '()'), ',', 1)::DOUBLE,
    'longitude': split_part(trim(p.coordinates, '()'), ',', 2)::DOUBLE} END,
  'life-span': life(p.begin_date_year, p.begin_date_month, p.begin_date_day,
                    p.end_date_year, p.end_date_month, p.end_date_day, p.ended)
}) AS doc
FROM c p
LEFT JOIN place_type t ON t.id = p.type
LEFT JOIN area_ref ar ON ar.id = p.area
