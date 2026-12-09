// SPDX-License-Identifier: AGPL-3.0-or-later

/** Cells of the first Markdown table after `heading`, header and separator rows skipped. */
export function tableAfter(markdown, heading) {
  const start = markdown.indexOf(`${heading}\n`);
  if (start < 0) throw new Error(`heading not found: ${heading}`);
  const lines = markdown.slice(start).split('\n');
  const first = lines.findIndex((l) => l.startsWith('|'));
  const rows = [];
  for (const line of lines.slice(first + 2)) {
    if (!line.startsWith('|')) break;
    rows.push(
      line
        .slice(1, -1)
        .split('|')
        .map((c) => c.trim()),
    );
  }
  if (rows.length === 0) throw new Error(`no table after: ${heading}`);
  return rows;
}

/** Text of a cell without Markdown links or emphasis. */
export function plain(cell) {
  return cell.replace(/\[([^\]]+)\]\([^)]+\)/g, '$1').replace(/\*\*([^*]+)\*\*/g, '$1');
}
