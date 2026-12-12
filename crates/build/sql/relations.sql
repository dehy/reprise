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
-- text its relationships are ordered by (`name`): an artist's sort name, a
-- url's address.
CREATE OR REPLACE TABLE target (tt VARCHAR, id INTEGER, name VARCHAR, v JSON);

INSERT INTO target
SELECT 'artist', a.id, a.sort_name, to_json({
  'id': a.gid::VARCHAR, 'name': a.name, 'sort-name': a.sort_name, 'disambiguation': a.comment,
  'type': t.name, 'type-id': t.gid::VARCHAR, 'country': cc.code})
FROM artist a
LEFT JOIN artist_type t ON t.id = a.type
LEFT JOIN country_code cc ON cc.area = a.area
WHERE a.id IN (SELECT id FROM need WHERE tt = 'artist');

INSERT INTO target
SELECT 'url', u.id, u.url, to_json({'id': u.gid::VARCHAR, 'resource': u.url})
FROM url u
WHERE u.id IN (SELECT id FROM need WHERE tt = 'url');
