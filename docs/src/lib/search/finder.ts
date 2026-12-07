/**
 * The site's search: the index from /search.json in a MiniSearch, queried
 * with prefix and typo-tolerant matching. Titles weigh most, then the
 * keywords (a page's summary) and the parent's name.
 */

import MiniSearch from 'minisearch';

import type {EntryKind, SearchEntry} from './entries.ts';

/** The most results the palette lists. */
const MAX_RESULTS = 12;

/** What the palette lists before anything is typed: the pages themselves. */
const START_KINDS: ReadonlySet<SearchEntry['kind']> = new Set(['page']);

/** How much a kind of entry counts in the ranking. */
const PRIORITY: Readonly<Record<EntryKind, number>> = {
  section: 2,
  page: 4,
  heading: 2,
  group: 2,
  function: 1.5,
  const: 1.5,
  interface: 1.5,
  type: 1.5,
  member: 1,
};

export interface Finder {
  /** Entries matching `text`, best first; the pages when `text` is blank. */
  find(text: string): readonly SearchEntry[];
}

export function createFinder(entries: readonly SearchEntry[]): Finder {
  const byId = new Map(entries.map((entry) => [entry.id, entry]));
  const index = new MiniSearch<SearchEntry>({
    fields: ['title', 'keywords', 'parent'],
    storeFields: ['kind'],
    searchOptions: {
      prefix: true,
      fuzzy: 0.2,
      boost: {title: 3, parent: 0.5},
      // Pages answer a query before their headings, and those before the
      // API's many members.
      boostDocument: (_id, _term, stored) =>
        PRIORITY[(stored?.['kind'] as EntryKind | undefined) ?? 'member'],
    },
  });
  index.addAll([...entries]);

  const start = entries
    .filter((entry) => START_KINDS.has(entry.kind))
    .slice(0, MAX_RESULTS);

  return {
    find(text) {
      return text.trim() === ''
        ? start
        : index
            .search(text)
            .slice(0, MAX_RESULTS)
            .flatMap((hit) => byId.get(String(hit.id)) ?? []);
    },
  };
}
