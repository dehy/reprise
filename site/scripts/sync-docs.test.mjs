// SPDX-License-Identifier: AGPL-3.0-or-later

import assert from 'node:assert/strict';
import { test } from 'node:test';

import { convert, rewrite } from './sync-docs.mjs';

test('rewrites links between docs to site URLs', () => {
  assert.equal(rewrite('decisions.md', 'docs/README.md'), '/reprise/docs/decisions/');
  assert.equal(rewrite('compatibility.md#headers', 'docs/architecture.md'), '/reprise/docs/compatibility/#headers');
  assert.equal(rewrite('../decisions.md', 'docs/roadmap/m0-spike.md'), '/reprise/docs/decisions/');
  assert.equal(rewrite('roadmap/README.md', 'docs/README.md'), '/reprise/docs/roadmap/');
  assert.equal(rewrite('roadmap/', 'docs/README.md'), '/reprise/docs/roadmap/');
  assert.equal(rewrite('docs/README.md', 'README.md'), '/reprise/docs/');
});

test('sends links outside docs to GitHub and keeps external links', () => {
  assert.equal(rewrite('../CONTRIBUTING.md', 'docs/README.md'), 'https://github.com/dehy/reprise/blob/main/CONTRIBUTING.md');
  assert.equal(rewrite('../../crates/', 'docs/roadmap/m1-builder.md'), 'https://github.com/dehy/reprise/tree/main/crates');
  assert.equal(rewrite('https://musicbrainz.org', 'docs/README.md'), 'https://musicbrainz.org');
  assert.equal(rewrite('#scope', 'docs/README.md'), '#scope');
});

test('turns the first heading into the title', () => {
  const page = convert('# M0: Spike\n\nSee [d](../decisions.md).\n', 'docs/roadmap/m0-spike.md', -1);
  assert.match(page, /^---\ntitle: "M0: Spike"\n/);
  assert.match(page, /See \[d\]\(\/reprise\/docs\/decisions\/\)\./);
  assert.doesNotMatch(page, /# M0/);
  assert.throws(() => convert('No title\n', 'docs/x.md', -1));
});
