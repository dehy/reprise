-- SPDX-License-Identifier: AGPL-3.0-or-later
-- Aliases, annotation, tags, genres and rating of the entities in `c`, whose
-- table is `{t}`, for those that have any. On rated entity types, `{rating}`
-- adds the rating from `{rating_join}`, and `{has_rating}` keeps the rated
-- ones; all three are empty on other types.
SELECT x.gid::VARCHAR AS id, to_json({
  'aliases': coalesce(al.v, '[]'::JSON), 'annotation': an.v,
  'tags': coalesce(tg.v, '[]'::JSON), 'genres': coalesce(gn.v, '[]'::JSON){rating}
}) AS doc
FROM c x
LEFT JOIN (
  SELECT a.{t} AS id, to_json(list({
    'name': a.name, 'sort-name': a.sort_name, 'locale': a.locale, 'type': ty.name, 'type-id': ty.gid::VARCHAR,
    -- `primary` is null for an alias without a locale, as MusicBrainz answers.
    'primary': CASE WHEN a.locale IS NOT NULL THEN a.primary_for_locale END,
    'begin': d(a.begin_date_year, a.begin_date_month, a.begin_date_day),
    'end': d(a.end_date_year, a.end_date_month, a.end_date_day), 'ended': a.ended
  -- By name; ties in the order MusicBrainz loads aliases in (sort name in
  -- byte order here, in its collation there: a tie that deep is rare).
  } ORDER BY a.name, a.locale NULLS LAST, a.primary_for_locale DESC,
    a.begin_date_year NULLS LAST, a.begin_date_month NULLS LAST, a.begin_date_day NULLS LAST,
    a.end_date_year NULLS LAST, a.end_date_month NULLS LAST, a.end_date_day NULLS LAST,
    a.sort_name, a.id)) AS v
  FROM {t}_alias a
  LEFT JOIN {t}_alias_type ty ON ty.id = a.type
  WHERE a.{t} IN (SELECT id FROM c)
  GROUP BY 1
) al ON al.id = x.id
-- The latest annotation: annotation ids grow with each edit. Its text is
-- NULL when the last edit removed it, and MusicBrainz then answers null.
LEFT JOIN (
  SELECT e.{t} AS id, arg_max_null(n.text, n.id) AS v
  FROM {t}_annotation e
  JOIN annotation n ON n.id = e.annotation
  WHERE e.{t} IN (SELECT id FROM c)
  GROUP BY 1
) an ON an.id = x.id
LEFT JOIN (
  SELECT e.{t} AS id, to_json(list({'name': g.name, 'count': e.count} ORDER BY g.name)) AS v
  FROM {t}_tag e
  JOIN tag g ON g.id = e.tag
  -- Tags voted down to zero or below are not shown.
  WHERE e.{t} IN (SELECT id FROM c) AND e.count > 0
  GROUP BY 1
) tg ON tg.id = x.id
-- A genre is a tag with a genre's name.
LEFT JOIN (
  SELECT e.{t} AS id, to_json(list({
    'id': ge.gid::VARCHAR, 'name': ge.name, 'disambiguation': ge.comment, 'count': e.count
  } ORDER BY ge.name)) AS v
  FROM {t}_tag e
  JOIN tag g ON g.id = e.tag
  JOIN genre ge ON ge.name = g.name
  WHERE e.{t} IN (SELECT id FROM c) AND e.count > 0
  GROUP BY 1
) gn ON gn.id = x.id
{rating_join}
WHERE al.id IS NOT NULL OR an.id IS NOT NULL OR tg.id IS NOT NULL{has_rating}
