// SPDX-License-Identifier: AGPL-3.0-or-later
// @ts-check
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';

export default defineConfig({
  site: 'https://dehy.github.io',
  base: '/reprise',
  integrations: [
    starlight({
      title: 'Reprise',
      description: 'A lightweight, read-only server compatible with the MusicBrainz API, written in Rust.',
      social: [{ icon: 'github', label: 'GitHub', href: 'https://github.com/dehy/reprise' }],
      sidebar: [{ autogenerate: { directory: 'docs' } }],
      lastUpdated: false,
    }),
  ],
});
