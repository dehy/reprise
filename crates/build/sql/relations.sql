-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Tables the relationship documents are built from, once `rel` exists: each
-- relationship from both of its ends (`st` and `src` the end it is seen
-- from, `tt` and `tgt` the other, `ord` the entity whose name orders it).

-- The entities whose short form a relationship document needs.
CREATE OR REPLACE TABLE need AS
SELECT tt, tgt AS id FROM rel UNION SELECT tt, ord FROM rel;

-- A link's attributes, by name as MusicBrainz loads them. Objects are written
-- as text: their keys are attribute names.
CREATE OR REPLACE TABLE link_attr AS
SELECT a.link,
  to_json(list(t.name ORDER BY t.name)) AS names,
  ('{' || coalesce(string_agg(CASE WHEN v.text_value <> '' THEN
      to_json(t.name)::VARCHAR || ':' || to_json(v.text_value)::VARCHAR END, ',' ORDER BY t.name), '')
   || '}')::JSON AS vals,
  ('{' || string_agg(to_json(t.name)::VARCHAR || ':' || to_json(t.gid::VARCHAR)::VARCHAR, ',' ORDER BY t.name)
   || '}')::JSON AS ids,
  -- `attribute-credits` is there when one of the attributes can be credited.
  CASE WHEN bool_or(ct.attribute_type IS NOT NULL) THEN
    ('{' || coalesce(string_agg(CASE WHEN cr.credited_as <> '' THEN
        to_json(t.name)::VARCHAR || ':' || to_json(cr.credited_as)::VARCHAR END, ',' ORDER BY t.name), '')
     || '}') END AS credits
FROM link_attribute a
JOIN link_attribute_type t ON t.id = a.attribute_type
LEFT JOIN link_attribute_text_value v ON v.link = a.link AND v.attribute_type = a.attribute_type
LEFT JOIN link_attribute_credit cr ON cr.link = a.link AND cr.attribute_type = a.attribute_type
LEFT JOIN link_creditable_attribute_type ct ON ct.attribute_type = a.attribute_type
GROUP BY a.link;

-- The short form of each relationship target (`v`, with its `id`), and the
-- text its relationships are ordered by (`name`). Event, genre, instrument,
-- series, url and work targets are their lookup documents, added by the
-- builder from the entity queries.
CREATE OR REPLACE TABLE target (tt VARCHAR, id INTEGER, name VARCHAR, v JSON);

INSERT INTO target
SELECT 'area', a.id, a.name, json_merge_patch(
  to_json({'id': a.gid::VARCHAR, 'name': a.name, 'sort-name': a.name, 'disambiguation': a.comment,
           'type': t.name, 'type-id': t.gid::VARCHAR}),
  json_object('iso-3166-1-codes', i.codes))
FROM area a
LEFT JOIN area_type t ON t.id = a.type
LEFT JOIN (SELECT area, list(code ORDER BY code) AS codes FROM iso_3166_1 GROUP BY area) i ON i.area = a.id
WHERE a.id IN (SELECT id FROM need WHERE tt = 'area' UNION SELECT p.area FROM place p
               WHERE p.id IN (SELECT id FROM need WHERE tt = 'place'));

INSERT INTO target
SELECT 'artist', a.id, a.sort_name, to_json({
  'id': a.gid::VARCHAR, 'name': a.name, 'sort-name': a.sort_name, 'disambiguation': a.comment,
  'type': t.name, 'type-id': t.gid::VARCHAR, 'country': cc.code})
FROM artist a
LEFT JOIN artist_type t ON t.id = a.type
LEFT JOIN country_code cc ON cc.area = a.area
WHERE a.id IN (SELECT id FROM need WHERE tt = 'artist');

INSERT INTO target
SELECT 'label', l.id, l.name, to_json({
  'id': l.gid::VARCHAR, 'name': l.name, 'sort-name': l.name, 'disambiguation': l.comment,
  'type': t.name, 'type-id': t.gid::VARCHAR, 'label-code': l.label_code})
FROM label l
LEFT JOIN label_type t ON t.id = l.type
WHERE l.id IN (SELECT id FROM need WHERE tt = 'label');

-- A place's area has its type, unlike an area inside a lookup document.
INSERT INTO target
SELECT 'place', p.id, p.name, to_json({
  'id': p.gid::VARCHAR, 'name': p.name, 'disambiguation': p.comment, 'type': t.name, 'type-id': t.gid::VARCHAR,
  'address': coalesce(p.address, ''), 'area': ar.v,
  'coordinates': CASE WHEN p.coordinates IS NOT NULL THEN {
    'latitude': split_part(trim(p.coordinates, '()'), ',', 1)::DOUBLE,
    'longitude': split_part(trim(p.coordinates, '()'), ',', 2)::DOUBLE} END})
FROM place p
LEFT JOIN place_type t ON t.id = p.type
LEFT JOIN target ar ON ar.tt = 'area' AND ar.id = p.area
WHERE p.id IN (SELECT id FROM need WHERE tt = 'place');

-- Recordings, releases and release groups keep their `artist-credit`: the
-- server removes it unless `inc=artist-credits` asks for it.
INSERT INTO target
SELECT 'recording', r.id, r.name, to_json({
  'id': r.gid::VARCHAR, 'title': r.name, 'disambiguation': r.comment, 'length': r.length, 'video': r.video,
  'artist-credit': ac.credit})
FROM recording r
LEFT JOIN ac ON ac.id = r.artist_credit
WHERE r.id IN (SELECT id FROM need WHERE tt = 'recording');

INSERT INTO target
SELECT 'release', r.id, r.name, to_json({
  'id': r.gid::VARCHAR, 'title': r.name, 'disambiguation': r.comment,
  'status': rs.name, 'status-id': rs.gid::VARCHAR,
  'packaging': rp.name, 'packaging-id': rp.gid::VARCHAR,
  'quality': CASE r.quality WHEN 0 THEN 'low' WHEN 2 THEN 'high' ELSE 'normal' END,
  'barcode': r.barcode, 'date': ev.events[1].date, 'country': ev.codes[1],
  'release-events': coalesce(ev.events, []),
  'text-representation': {'language': l.iso_code_3, 'script': s.iso_code},
  'artist-credit': ac.credit})
FROM release r
LEFT JOIN release_status rs ON rs.id = r.status
LEFT JOIN release_packaging rp ON rp.id = r.packaging
LEFT JOIN language l ON l.id = r.language
LEFT JOIN script s ON s.id = r.script
LEFT JOIN ac ON ac.id = r.artist_credit
LEFT JOIN (
  SELECT release,
    list(ev ORDER BY k NULLS LAST, country_name NULLS LAST) AS events,
    list(code ORDER BY k NULLS LAST, country_name NULLS LAST) AS codes
  FROM release_event WHERE release IN (SELECT id FROM need WHERE tt = 'release') GROUP BY release
) ev ON ev.release = r.id
WHERE r.id IN (SELECT id FROM need WHERE tt = 'release');

INSERT INTO target
SELECT 'release_group', g.id, g.name, json_merge_patch(d.doc, json_object('id', g.gid::VARCHAR))
FROM release_group g
JOIN rg_doc d ON d.id = g.id
WHERE g.id IN (SELECT id FROM need WHERE tt = 'release_group');
