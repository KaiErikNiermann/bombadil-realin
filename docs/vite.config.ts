import {realpath} from 'node:fs/promises';
import path from 'node:path';
import {fileURLToPath} from 'node:url';

import adapter from '@sveltejs/adapter-static';
import {sveltekit} from '@sveltejs/kit/vite';
import {vitePreprocess} from '@sveltejs/vite-plugin-svelte';
import tailwindcss from '@tailwindcss/vite';
import {mdsvex} from 'mdsvex';
import {defineConfig} from 'vite';

import {loadHighlighter} from './highlight.ts';
import site from './src/lib/site.json' with {type: 'json'};

const root = path.dirname(fileURLToPath(import.meta.url));

// SvelteKit wants `paths.base` empty or root-relative. BASE_PATH comes from
// the Pages workflow; a malformed value fails here instead of shipping a site
// whose links all break.
function basePath(): '' | `/${string}` {
  if (process.argv.includes('dev')) return '';
  const base = process.env['BASE_PATH'] ?? '';
  if (base === '' || base.startsWith('/')) return base as '' | `/${string}`;
  throw new Error(
    `BASE_PATH must be empty or start with "/", got ${JSON.stringify(base)}`
  );
}

const BASE = basePath();

// mdsvex's highlight option must be synchronous; loading shiki is not.
const highlight = await loadHighlighter();

/**
 * Markdown pages. Links written from the site root (`/docs/quickstart`) get
 * the base path in front, so they work when the site is served from a
 * subfolder; the prerender crawl fails the build on any that break. Tables
 * render through `#lib/markdown.ts`.
 */
const markdown = mdsvex({
  extensions: ['.md'],
  heading_ids: true,
  smart_punctuation: true,
  links: {base: BASE},
  components: '#lib/markdown.ts',
  highlight: (code, {lang, meta, inline}) =>
    inline ? null : highlight(code, lang, {meta}),
});

// The library can be a workspace link that resolves outside this directory;
// the dev server only serves files under the roots it is told about.
const linked = [await realpath(path.join(root, 'node_modules', site.package))];

export default defineConfig({
  plugins: [
    tailwindcss(),
    markdown,
    sveltekit({
      extensions: ['.svelte', '.md'],
      preprocess: [vitePreprocess()],
      compilerOptions: {
        // Highlighted code is a <pre tabindex="0">, so a keyboard can scroll
        // a block wider than the page; in a Markdown page Svelte sees it as
        // markup and flags the tabindex.
        warningFilter: ({code, filename}) =>
          !(
            code === 'a11y_no_noninteractive_tabindex' &&
            filename?.endsWith('.md')
          ),
      },
      // Runes for the site's own components; packages compile as they ship.
      dynamicCompileOptions: ({filename}) =>
        filename.startsWith(path.join(root, 'src') + path.sep)
          ? {runes: true}
          : undefined,
      adapter: adapter({
        pages: 'build',
        assets: 'build',
        fallback: '404.html',
        strict: true,
      }),
      paths: {base: BASE},
      prerender: {handleHttpError: 'fail', handleMissingId: 'fail'},
    }),
  ],
  server: {
    port: site.devPort,
    // The benchmark charts read the pinned runs and their summary code in
    // ../bench.
    fs: {allow: [root, path.join(root, '..', 'bench'), ...linked]},
  },
});
