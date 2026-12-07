/**
 * Every page of the site, in reading order. The sidebar, the page titles,
 * the previous/next links and the search palette all read this list.
 */

export interface NavPage {
  readonly title: string;
  /** Route without the base path, as `resolve()` takes it. */
  readonly path: string;
  /** One line for the palette and the overview cards. */
  readonly summary: string;
}

export interface NavSection {
  readonly title: string;
  readonly pages: readonly NavPage[];
}

export const NAV: readonly NavSection[] = [
  {
    title: 'Getting started',
    pages: [
      {
        title: 'Introduction',
        path: '/',
        summary: 'What the library is for, and where to go next.',
      },
      {
        title: 'Installation',
        path: '/docs/installation',
        summary: 'Install the package and import it.',
      },
      {
        title: 'Quickstart',
        path: '/docs/quickstart',
        summary: 'A first working example, from import to result.',
      },
    ],
  },
  {
    title: 'Guide',
    pages: [
      {
        title: 'Writing pages',
        path: '/docs/guide/writing-pages',
        summary:
          'How a page of this site is written: Markdown, notes, code blocks and tables.',
      },
      {
        title: 'Contributing',
        path: '/docs/guide/contributing',
        summary: 'Run the site locally, and the checks it has to pass.',
      },
    ],
  },
  {
    title: 'Reference',
    pages: [
      {
        title: 'API reference',
        path: '/api',
        summary: 'Every export, generated from the TypeScript sources.',
      },
    ],
  },
];

export const PAGES: readonly (NavPage & {readonly section: string})[] =
  NAV.flatMap((section) =>
    section.pages.map((page) => ({...page, section: section.title}))
  );

/** The page at `path`, ignoring a trailing slash. */
export function pageAt(path: string) {
  const bare = path.length > 1 ? path.replace(/\/$/, '') : path;
  return PAGES.find((page) => page.path === bare);
}
