// SPDX-License-Identifier: AGPL-3.0-or-later

// Copies ../docs into the Starlight collection, so the repository's docs stay
// the only source: the first `# Heading` becomes the page title, and links to
// other docs or to repository files are rewritten for the site.

import { mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, join, posix } from 'node:path';
import { fileURLToPath } from 'node:url';

const REPO = 'https://github.com/dehy/reprise';
const BASE = '/reprise';
const root = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const out = join(root, 'site', 'src', 'content', 'docs', 'docs');

// Sidebar order; files not listed come after, alphabetically.
const ORDER = [
  'README.md',
  'architecture.md',
  'compatibility.md',
  'decisions.md',
  'hosting.md',
  'conventions.md',
  'open-questions.md',
  'roadmap/README.md',
];

/** Site URL or GitHub URL for a link written in repository file `from`. */
export function rewrite(href, from) {
  if (/^([a-z]+:|#|\/)/i.test(href)) return href;
  const [path, frag] = href.split('#');
  const target = posix.normalize(posix.join(posix.dirname(from), path));
  const hash = frag === undefined ? '' : `#${frag}`;
  const isDir = path === '' || path.endsWith('/');
  if (target.startsWith('docs/') && (isDir || target.endsWith('.md'))) {
    const slug = target
      .slice('docs/'.length)
      .replace(/\/$/, '')
      .replace(/(^|\/)README\.md$/, '')
      .replace(/\.md$/, '')
      .toLowerCase();
    return `${BASE}/docs/${slug ? `${slug}/` : ''}${hash}`;
  }
  if (target === 'docs') return `${BASE}/docs/${hash}`;
  return `${REPO}/${isDir ? 'tree' : 'blob'}/main/${target.replace(/\/$/, '')}${hash}`;
}

/** Frontmatter plus body for repository file `from` (e.g. docs/roadmap/README.md). */
export function convert(text, from, order) {
  const match = text.match(/^# (.+)\n+/);
  if (!match) throw new Error(`${from}: no "# Title" on the first line`);
  const body = text
    .slice(match[0].length)
    .replace(/\]\(([^)\s]+)\)/g, (_, href) => `](${rewrite(href, from)})`);
  const front = [
    '---',
    `title: ${JSON.stringify(match[1])}`,
    `editUrl: ${JSON.stringify(`${REPO}/edit/main/${from}`)}`,
    ...(order >= 0 ? [`sidebar:`, `  order: ${order}`] : []),
    '---',
    '',
  ];
  return front.join('\n') + body;
}

function walk(dir) {
  return readdirSync(join(root, dir), { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? walk(posix.join(dir, e.name)) : e.name.endsWith('.md') ? [posix.join(dir, e.name)] : [],
  );
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  rmSync(out, { recursive: true, force: true });
  for (const from of walk('docs')) {
    const rel = from.slice('docs/'.length);
    // Starlight labels sidebar groups with the directory name, and lowercases URLs.
    const dir = rel.replace(/^roadmap\//, 'Roadmap/');
    const dest = join(out, dir.replace(/(^|\/)README\.md$/, '$1index.md'));
    mkdirSync(dirname(dest), { recursive: true });
    writeFileSync(dest, convert(readFileSync(join(root, from), 'utf8'), from, ORDER.indexOf(rel)));
  }
}
