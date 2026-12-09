-- SPDX-License-Identifier: AGPL-3.0-or-later
SELECT e.gid::VARCHAR AS id, to_json({
  'name': e.name, 'disambiguation': e.comment, 'type': t.name, 'type-id': t.gid::VARCHAR,
  'life-span': life(e.begin_date_year, e.begin_date_month, e.begin_date_day,
                    e.end_date_year, e.end_date_month, e.end_date_day, e.ended),
  'time': coalesce(left(e.time, 5), ''), 'cancelled': e.cancelled, 'setlist': coalesce(e.setlist, '')
}) AS doc
FROM c e
LEFT JOIN event_type t ON t.id = e.type
