/**
 * The llms.txt files (https://llmstxt.org): `/llms.txt`, an index of the
 * pages with one line each, and `/llms-full.txt`, every page's text and the
 * API reference in one Markdown file. Built at build time from the nav, the
 * pages' Markdown and the same API data the reference page renders.
 *
 * A page's Markdown is the mdsvex source made readable without the site:
 * its `<script>` goes, a `<Note>` keeps its text without the tags, a live
 * demo (`<SomethingDemo />`) becomes a line pointing at the page it runs on,
 * a chart (`<SomethingChart />`) goes, since a table beside it gives its
 * numbers,
 * twoslash setup above `// ---cut---` is cut, and site links (and links to a
 * heading of the same page) become absolute URLs.
 */

import {Lexer, type Token, type Tokens} from 'marked';

import type {ApiEntry, ApiReference} from '../api/model.ts';
import {apiReference} from '../api/reference.server.ts';
import {NAV, type NavPage} from '../nav.ts';
import site from '../site.json';
import {sourceFile, sourceFor} from './sources.ts';

/** Where the site is published; links in the files point there. */
const SITE = site.url;

/** An absolute URL for a route of the site, `/` included. */
const siteUrl = (route: string): string =>
  new URL(route.replace(/^\//, ''), SITE).href;

const SITE_LINK = /\]\((\/[^)\s]*)\)/g;
const SAME_PAGE_LINK = /\]\((#[^)\s]*)\)/g;
const DEMO_TAG = /^<[A-Z]\w*Demo\b[^>]*\/>$/;
const NOTE_TAG = /^<\/?Note\b[^>]*>\s*$/;
const CHART_TAG = /^<[A-Z]\w*Chart\b[^>]*\/>$/;
const CUT = '// ---cut---\n';
/** Whether a cut line is left on its own; prose may name it in inline code. */
const hasCutLine = (text: string): boolean =>
  text.split('\n').some((line) => line.trim() === CUT.trim());

/**
 * A code fence without its twoslash setup, as plain Markdown. The imports
 * above the cut stay: the site hides them as clutter, but a reader of the
 * file has no page around the snippet to say where a name comes from.
 */
function codeBlock(token: Tokens.Code): string {
  const cut = token.text.indexOf(CUT);
  if (cut === -1) return `\`\`\`${token.lang ?? ''}\n${token.text}\n\`\`\``;
  const imports = token.text
    .slice(0, cut)
    .split('\n')
    .filter((line) => line.startsWith('import '));
  const body = token.text.slice(cut + CUT.length);
  const text = imports.length > 0 ? `${imports.join('\n')}\n\n${body}` : body;
  return `\`\`\`${token.lang ?? ''}\n${text}\n\`\`\``;
}

/** The whitespace a token ends with, kept so blocks stay apart. */
const trailing = (raw: string): string => raw.slice(raw.trimEnd().length);

/** One top-level token of a page as the text the files carry. */
function tokenText(token: Token, file: string, page: NavPage): string {
  const raw = token.raw.trim();
  if (token.type === 'code') {
    return codeBlock(token as Tokens.Code) + trailing(token.raw);
  }
  // A `<Note>` wrapper goes (the paragraphs inside it are tokens of their
  // own), and so does a chart, whose numbers a table beside it gives.
  if (NOTE_TAG.test(raw) || CHART_TAG.test(raw)) return '';
  if (token.type === 'html' && raw.startsWith('<script')) return '';
  if (DEMO_TAG.test(raw)) {
    return `A live demo runs here on the site: ${siteUrl(page.path)}${trailing(token.raw)}`;
  }
  if (/^<[A-Z]/.test(raw) || token.type === 'html') {
    throw new Error(`${file}: no plain-text form for ${raw.slice(0, 40)}`);
  }
  return token.raw
    .replaceAll(SITE_LINK, (_, route: string) => `](${siteUrl(route)})`)
    .replaceAll(
      SAME_PAGE_LINK,
      (_, hash: string) => `](${siteUrl(page.path)}${hash})`
    );
}

/** A Markdown page as the llms files carry it. */
function pageText(page: NavPage): string {
  const file = sourceFile(page.path);
  const source = sourceFor(page.path);
  if (source === undefined) throw new Error(`no Markdown for ${page.path}`);
  const text = new Lexer()
    .lex(source)
    .map((token) => tokenText(token, file, page))
    .join('')
    .replaceAll(/\n{3,}/g, '\n\n')
    .trim();
  if (hasCutLine(text)) {
    throw new Error(`${file}: a twoslash cut is left in a nested block`);
  }
  return text;
}

/** One API entry: its signature, description and members. */
function entryText(entry: ApiEntry): string {
  const members = entry.members.map((member) =>
    [
      `#### \`${entry.name}.${member.name}\``,
      member.signatureSource
        ? `\`\`\`ts\n${member.signatureSource}\n\`\`\``
        : '',
      member.descriptionSource,
    ]
      .filter(Boolean)
      .join('\n\n')
  );
  return [
    `### \`${entry.name}\` (${entry.kind})`,
    `\`\`\`ts\n${entry.signatureSource}\n\`\`\``,
    entry.descriptionSource,
    entry.source ? `Source: ${entry.source}` : '',
    ...members,
  ]
    .filter(Boolean)
    .join('\n\n');
}

function apiText({modules}: ApiReference): string {
  return [
    '# API reference',
    ...modules.flatMap(({specifier, entries}) => [
      `## \`${specifier}\``,
      ...entries.map((entry) => entryText(entry)),
    ]),
  ].join('\n\n');
}

const TITLE = `# ${site.name}`;
const SUMMARY = `> ${site.description}`;
const INSTALL = `Install it with \`${site.install}\`, then import it from \`${site.package}\`.`;

/** `/llms.txt`: what the package is, then every page with its summary. */
export function llmsIndex(): string {
  const sections = NAV.map((section) =>
    [
      `## ${section.title}`,
      section.pages
        .map(
          (page) => `- [${page.title}](${siteUrl(page.path)}): ${page.summary}`
        )
        .join('\n'),
    ].join('\n\n')
  );
  return (
    [
      TITLE,
      SUMMARY,
      INSTALL,
      `Every page below, with the API reference, is also in one file: ${siteUrl('/llms-full.txt')}`,
      ...sections,
    ].join('\n\n') + '\n'
  );
}

/**
 * `/llms-full.txt`: every page in reading order, each after a line with its
 * URL. The introduction is a Svelte page, so it is the summary here; the
 * API reference page is rendered from the API data.
 */
export async function llmsFull(): Promise<string> {
  const api = await apiReference();
  const pages = NAV.flatMap((section) => section.pages).map((page) => {
    let body: string;
    if (page.path === '/') body = [TITLE, SUMMARY, INSTALL].join('\n\n');
    else if (page.path === '/api') body = apiText(api);
    else body = pageText(page);
    return `URL: ${siteUrl(page.path)}\n\n${body}`;
  });
  return pages.join('\n\n---\n\n') + '\n';
}
