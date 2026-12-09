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
      logo: { light: './src/assets/mark-light.svg', dark: './src/assets/mark-dark.svg' },
      customCss: [
        '@fontsource/ibm-plex-sans/latin-400.css',
        '@fontsource/ibm-plex-sans/latin-500.css',
        '@fontsource/ibm-plex-mono/latin-400.css',
        '@fontsource/newsreader/latin-400.css',
        './src/styles/theme.css',
      ],
    }),
  ],
});
