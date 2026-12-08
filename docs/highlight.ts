/**
 * Code highlighting for the whole site, run at build time: the fenced blocks
 * in Markdown pages (through mdsvex) and the API reference's signatures.
 *
 * TypeScript and JavaScript go through twoslash, which type-checks each
 * snippet against the documented library's real types and adds hover
 * types. A snippet that does not compile fails the build, so every one the
 * site shows is code that works. A preamble the reader does not need goes
 * above a `// ---cut---` line; a block that is deliberately not code (a
 * sketch with `...`) opts out with `notwoslash` after the language.
 */

import type {ElementContent} from 'hast';
import {fromHtml} from 'hast-util-from-html';
import {Check, Copy, X} from 'lucide-static';
import {renderMermaidSVG} from 'beautiful-mermaid';
import {marked} from 'marked';
import {createHighlighter} from 'shiki';
import {
  createTwoslashHub,
  transformerTwoslashHub,
  typescript,
} from '@appulsauce/twoslash-hub';
import ts from 'typescript';

const THEMES = {light: 'github-light', dark: 'github-dark'} as const;

const LANGUAGES = [
  'typescript',
  'javascript',
  'html',
  'css',
  'svelte',
  'vue',
  'tsx',
  'bash',
  'json',
  'markdown',
] as const;

type Language = (typeof LANGUAGES)[number] | 'text';

const ALIASES: Readonly<Partial<Record<string, Language>>> = {
  ts: 'typescript',
  js: 'javascript',
  jsx: 'tsx',
  sh: 'bash',
  shell: 'bash',
  md: 'markdown',
};

const isLanguage = (name: string): name is Language =>
  name === 'text' || (LANGUAGES as readonly string[]).includes(name);

/** The shiki language for a fence's info string, `text` when unknown. */
function languageOf(name: string | null | undefined): Language {
  const key = name?.toLowerCase() ?? '';
  const resolved = ALIASES[key] ?? key;
  return isLanguage(resolved) ? resolved : 'text';
}

/** Markdown as hast nodes, for the doc comments in hover popups. */
function markdownNodes(html: string): ElementContent[] {
  return fromHtml(html, {fragment: true}).children.filter(
    (node): node is ElementContent => node.type !== 'doctype'
  );
}

// Only the TypeScript backend for now: the site's blocks are TS and JS.
const hub = createTwoslashHub([
  typescript({
    compilerOptions: {
      target: ts.ScriptTarget.ES2023,
      module: ts.ModuleKind.ESNext,
      moduleResolution: ts.ModuleResolutionKind.Bundler,
      lib: ['lib.es2023.d.ts', 'lib.dom.d.ts', 'lib.dom.iterable.d.ts'],
      // Snippets may import `node:` modules; drop this for a browser-only
      // library.
      types: ['node'],
      strict: true,
      exactOptionalPropertyTypes: true,
      noUncheckedIndexedAccess: true,
      skipLibCheck: true,
      allowImportingTsExtensions: true,
      noEmit: true,
    },
  }),
]);

// The hub maps `typescript` and `javascript` fences to its `ts` and `js`.
// No file cache: its key does not cover the library types a snippet imports.
const twoslash = transformerTwoslashHub(hub, {
  explicitTrigger: false,
  // A snippet that does not type-check is a bug in the docs: fail the build.
  // `notwoslash` in a fence's meta skips the check (its default trigger).
  throws: true,
  // Doc comments are Markdown; without these the popups show it raw.
  rendererRich: {
    renderMarkdown: (markdown) =>
      markdownNodes(marked.parse(markdown, {async: false, gfm: true})),
    renderMarkdownInline: (markdown) =>
      markdownNodes(marked.parseInline(markdown, {async: false})),
  },
});

export interface HighlightOptions {
  /** The rest of the fence's info string; `notwoslash` skips the check. */
  readonly meta?: string | null;
  /** Add a copy button (CodeCopy.svelte handles its clicks). */
  readonly copy?: boolean;
}

/** `code` as highlighted HTML, in a block with a copy button by default. */
export type Highlight = (
  code: string,
  lang: string | null | undefined,
  options?: HighlightOptions
) => string;

/** One glyph per state of the copy button; CSS shows the current one. */
const glyph = (svg: string, state: string) =>
  svg.replace('<svg', () => `<svg data-glyph="${state}" aria-hidden="true"`);

const COPY_BUTTON = `<button type="button" class="code-copy" aria-label="Copy code" title="Copy code">${glyph(Copy, 'idle')}${glyph(Check, 'done')}${glyph(X, 'failed')}</button>`;

/** The renderer's stylesheet; `.diagram svg` in layout.css replaces it. */
const DIAGRAM_STYLE = /<style>[\s\S]*?<\/style>/;

/**
 * A ```mermaid block as an SVG figure, drawn at build time. The renderer's
 * own stylesheet is dropped: it loads Inter from Google Fonts, and its braces
 * would reach the page as `&#123;` (mdsvex escapes highlighter output for
 * Svelte), which a `<style>` element does not decode. layout.css sets the
 * variables it defined from the site's tokens instead, so the diagram follows
 * light and dark. The build fails if the output no longer has that shape.
 */
function diagram(code: string): string {
  const svg = renderMermaidSVG(code.trimEnd(), {
    // Set inline on the <svg>; edge labels are filled with bg, so it is the
    // figure's background, and they hide the lines behind them.
    bg: 'var(--color-code-bg)',
    fg: 'var(--color-ink)',
    transparent: true,
    // The figure has its own padding; tighter layers keep a top-down
    // diagram short enough to show at full size in the text column.
    padding: 16,
    layerSpacing: 28,
  });
  const own = svg.replace(DIAGRAM_STYLE, '');
  if (own === svg || /[{}]/.test(own)) {
    throw new Error(
      'beautiful-mermaid output changed: no <style> block, or braces outside it'
    );
  }
  return `<figure class="diagram">${own}</figure>`;
}

/**
 * The highlighter for the whole build, loaded once. Loading is async, the
 * highlighting itself is not, which mdsvex's highlight option requires.
 */
export const loadHighlighter = (() => {
  let loaded: Promise<Highlight> | undefined;
  const load = async (): Promise<Highlight> => {
    const shiki = await createHighlighter({
      themes: Object.values(THEMES),
      langs: [...LANGUAGES],
    });
    return (code, lang, {meta, copy = true} = {}) => {
      if (lang?.toLowerCase() === 'mermaid') return diagram(code);
      const html = shiki.codeToHtml(code.trimEnd(), {
        lang: languageOf(lang),
        themes: THEMES,
        defaultColor: false,
        meta: meta ? {__raw: meta} : {},
        transformers: [twoslash],
      });
      return copy
        ? `<div class="code-block">${html}${COPY_BUTTON}</div>`
        : html;
    };
  };
  return () => (loaded ??= load());
})();

/** `code` as highlighted HTML, for code that runs before the highlighter is loaded. */
export async function highlight(
  code: string,
  lang: string | null | undefined,
  options: HighlightOptions = {}
): Promise<string> {
  return (await loadHighlighter())(code, lang, options);
}
