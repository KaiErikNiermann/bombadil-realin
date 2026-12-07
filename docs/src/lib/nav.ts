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
        summary: 'What bombadil-realin is for, and where to go next.',
      },
      {
        title: 'Installation',
        path: '/docs/installation',
        summary:
          'Requirements with versions, and how to install them and the package.',
      },
      {
        title: 'Quickstart',
        path: '/docs/quickstart',
        summary:
          'Run a Bombadil specification with real input, from the command line or TypeScript.',
      },
      {
        title: 'Compatibility',
        path: '/docs/compatibility',
        summary:
          'Platforms, Bombadil, Chrome and compositor versions, and what does not work.',
      },
    ],
  },
  {
    title: 'Guide',
    pages: [
      {
        title: 'How it works',
        path: '/docs/guide/how-it-works',
        summary:
          'Why CDP input misses what real input does, and how the proxy carries events out.',
      },
      {
        title: 'Input routes',
        path: '/docs/guide/input-routes',
        summary: 'The x11, wayland and cdp routes, and what each one needs.',
      },
      {
        title: 'Keys and text',
        path: '/docs/guide/keys-and-text',
        summary:
          'How key presses and typed text are carried out, and what pages see.',
      },
      {
        title: 'Custom actions',
        path: '/docs/guide/custom-actions',
        summary:
          'Press, hold, drag and hover with real input from a custom action.',
      },
      {
        title: 'What real input finds',
        path: '/docs/guide/findings',
        summary:
          "Click counting measured, Chrome's multi-click thresholds, and a bug only real input finds.",
      },
      {
        title: 'What real input costs',
        path: '/docs/guide/overhead',
        summary:
          'Action times, start-up, CPU and delivery waits with real input, next to CDP input and headless Bombadil.',
      },
      {
        title: 'Run folders and reports',
        path: '/docs/guide/run-folders',
        summary:
          'What a run leaves behind, the page event sink, and summaries.',
      },
      {
        title: 'The proxy alone',
        path: '/docs/guide/proxy',
        summary:
          'Put the input proxy in front of a Chrome you started yourself.',
      },
      {
        title: 'Limits',
        path: '/docs/guide/limits',
        summary: 'What real input through realin does not cover.',
      },
    ],
  },
  {
    title: 'Reference',
    pages: [
      {
        title: 'Command line',
        path: '/docs/guide/command-line',
        summary:
          "The realin command's subcommands, options, environment and exit codes.",
      },
      {
        title: 'API reference',
        path: '/api',
        summary: 'Every export, generated from the TypeScript sources.',
      },
      {
        title: 'Development',
        path: '/docs/guide/contributing',
        summary:
          'The repository, its checks and tests, releases, and this site.',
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
