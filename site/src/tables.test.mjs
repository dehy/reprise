// SPDX-License-Identifier: AGPL-3.0-or-later

import assert from 'node:assert/strict';
import { test } from 'node:test';

import { plain, tableAfter } from './tables.mjs';

test('reads the table under a heading', () => {
  const md = '# Roadmap\n\nIntro.\n\n| # | Name |\n|---|---|\n| M0 | [Spike](m0.md) |\n| M1 | **Builder** |\n\nAfter.\n';
  assert.deepEqual(tableAfter(md, '# Roadmap'), [
    ['M0', '[Spike](m0.md)'],
    ['M1', '**Builder**'],
  ]);
  assert.equal(plain('[Spike](m0.md)'), 'Spike');
  assert.equal(plain('**Builder**'), 'Builder');
  assert.throws(() => tableAfter(md, '# Missing'));
});
