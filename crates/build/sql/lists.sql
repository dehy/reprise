-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Tables the linked lists are built from, once `ckey` holds the names'
-- sort keys in MusicBrainz's collation.

-- A release as a list holds it: its MBID, then what `status=` and `type=`
-- filter on, in lowercase as they write it; and the keys MusicBrainz sorts
-- an artist's releases by.
CREATE OR REPLACE TABLE list_release AS
SELECT r.id, r.name, r.barcode,
  json_array(r.gid::VARCHAR, lower(s.name), lower(pt.name), coalesce(st.names, [])) AS rec,
  e.k AS first_date,
  cat.nums AS catalog_numbers,
  cc.code AS country_code,
  -- The barcode's digits as a number, an empty one as 0.
  TRY_CAST(left(regexp_replace(CASE r.barcode WHEN '' THEN '0' ELSE r.barcode END, '[^0-9]+', '', 'g'), 18)
    AS BIGINT) AS barcode_number
FROM release r
LEFT JOIN release_status s ON s.id = r.status
LEFT JOIN release_group g ON g.id = r.release_group
LEFT JOIN release_group_primary_type pt ON pt.id = g.type
LEFT JOIN (
  SELECT j.release_group, list(lower(t.name) ORDER BY t.name) AS names
  FROM release_group_secondary_type_join j
  JOIN release_group_secondary_type t ON t.id = j.secondary_type
  GROUP BY j.release_group
) st ON st.release_group = r.release_group
LEFT JOIN (SELECT release, min(k) AS k FROM release_event GROUP BY release) e ON e.release = r.id
LEFT JOIN (
  SELECT release, list_sort(list_distinct(list(catalog_number))) AS nums
  FROM release_label WHERE catalog_number IS NOT NULL GROUP BY release
) cat ON cat.release = r.id
LEFT JOIN (
  SELECT c.release, min(i.code) AS code
  FROM release_country c JOIN iso_3166_1 i ON i.area = c.country GROUP BY c.release
) cc ON cc.release = r.id;

-- A release group as a list holds it, and the keys MusicBrainz sorts an
-- artist's release groups by: unofficial ones (every release with a status
-- other than official and withdrawn) last, then by types and date.
CREATE OR REPLACE TABLE list_release_group AS
SELECT g.id, g.name,
  json_array(g.gid::VARCHAR, lower(pt.name), coalesce(st.names, [])) AS rec,
  coalesce(u.unofficial, false) AS unofficial,
  pt.child_order AS primary_order, g.type AS primary_type,
  st.orders AS secondary_orders, st.ids AS secondary_types,
  CASE WHEN m.first_release_date_year IS NULL AND m.first_release_date_month IS NULL
         AND m.first_release_date_day IS NULL THEN NULL
       ELSE coalesce(m.first_release_date_year, 9999)::INTEGER * 10000
         + coalesce(m.first_release_date_month, 99) * 100 + coalesce(m.first_release_date_day, 99) END
    AS first_date
FROM release_group g
LEFT JOIN release_group_primary_type pt ON pt.id = g.type
LEFT JOIN release_group_meta m ON m.id = g.id
LEFT JOIN (
  SELECT j.release_group, list(lower(t.name) ORDER BY t.name) AS names,
    list_sort(list_distinct(list(t.child_order))) AS orders, list_sort(list_distinct(list(t.id))) AS ids
  FROM release_group_secondary_type_join j
  JOIN release_group_secondary_type t ON t.id = j.secondary_type
  GROUP BY j.release_group
) st ON st.release_group = g.id
LEFT JOIN (
  -- Status 1 is official, 5 withdrawn: "withdrawn releases were once official".
  SELECT release_group, bool_and(status IS NOT NULL AND status NOT IN (1, 5)) AS unofficial
  FROM release GROUP BY release_group
) u ON u.release_group = g.id;
