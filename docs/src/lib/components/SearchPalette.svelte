<!--
  The site search: a modal dialog over every page, heading and API symbol.
  Arrow keys move through the results, Enter goes to one, Escape closes.
-->
<script lang="ts">
  import {goto} from '$app/navigation';
  import {tick} from 'svelte';

  import type {SearchEntry} from '#lib/search/entries.ts';
  import {createFinder, type Finder} from '#lib/search/finder.ts';
  import {routeHref} from '#lib/route-href.ts';

  import Icon from './Icon.svelte';

  let dialog: HTMLDialogElement | undefined = $state();
  let input: HTMLInputElement | undefined = $state();
  let text = $state('');
  let active = $state(0);
  let finder: Finder | undefined = $state();
  let failure = $state('');
  let loading: Promise<void> | undefined;

  const results = $derived(finder?.find(text) ?? []);
  const current = $derived(results.at(active));

  async function fetchIndex(): Promise<void> {
    try {
      const response = await fetch(routeHref('/search.json'));
      if (!response.ok) {
        throw new Error(`search index: HTTP ${response.status}`);
      }
      finder = createFinder((await response.json()) as SearchEntry[]);
    } catch (error) {
      failure = error instanceof Error ? error.message : String(error);
      loading = undefined;
    }
  }

  // The index is fetched when the palette is first opened, not with the page.
  function load(): Promise<void> {
    loading ??= fetchIndex();
    return loading;
  }

  /** Open the palette, optionally with a search already typed. */
  export async function open(search = ''): Promise<void> {
    text = search;
    active = 0;
    failure = '';
    dialog?.showModal();
    await tick();
    input?.select();
    await load();
  }

  function go(entry: SearchEntry | undefined): void {
    if (!entry) return;
    dialog?.close();
    void goto(routeHref(entry.path));
  }

  function onkeydown(event: KeyboardEvent): void {
    switch (event.key) {
      case 'ArrowDown': {
        active = Math.min(active + 1, results.length - 1);
        break;
      }
      case 'ArrowUp': {
        active = Math.max(active - 1, 0);
        break;
      }
      case 'Enter': {
        go(current);
        break;
      }
      default: {
        return;
      }
    }
    event.preventDefault();
    document.querySelector('[aria-selected="true"]')?.scrollIntoView({
      block: 'nearest',
    });
  }

  // A press on the backdrop lands on the dialog element itself.
  function closeOnBackdrop(event: MouseEvent): void {
    if (event.target === event.currentTarget) dialog?.close();
  }
</script>

<dialog
  bind:this={dialog}
  class="palette"
  aria-label="Search the docs"
  onclick={closeOnBackdrop}
>
  <div class="flex items-center gap-2 border-b border-edge px-3">
    <Icon name="search" size={14} />
    <input
      bind:this={input}
      bind:value={text}
      type="search"
      class="h-11 min-w-0 flex-1 bg-transparent font-ui text-base outline-none placeholder:text-ink-dim"
      placeholder="Search the docs"
      autocomplete="off"
      spellcheck="false"
      role="combobox"
      aria-expanded="true"
      aria-controls="search-results"
      aria-activedescendant={current ? `search-hit-${active}` : undefined}
      oninput={() => (active = 0)}
      {onkeydown}
    />
  </div>

  {#if failure}
    <p class="px-4 py-3 text-sm text-danger" role="alert">{failure}</p>
  {:else}
    <ul
      id="search-results"
      role="listbox"
      aria-label="Results"
      class="flex max-h-(--palette-list) flex-col overflow-y-auto overscroll-contain p-1"
    >
      {#each results as entry, index (entry.id)}
        <li
          id="search-hit-{index}"
          role="option"
          aria-selected={index === active}
          class="rounded-sm aria-selected:bg-raised"
        >
          <a
            href={routeHref(entry.path)}
            class="flex items-baseline gap-3 px-3 py-1.5 font-ui text-sm text-ink no-underline"
            tabindex="-1"
            onmousemove={() => (active = index)}
            onclick={(event) => {
              event.preventDefault();
              go(entry);
            }}
          >
            <span class="min-w-0 truncate">{entry.title}</span>
            <span class="ms-auto shrink-0 text-xs text-ink-dim">
              {entry.parent ?? entry.section}
            </span>
          </a>
        </li>
      {:else}
        <li class="px-3 py-2 text-sm text-ink-dim">
          {finder ? 'No results' : 'Loading'}
        </li>
      {/each}
    </ul>
  {/if}

  <div
    class="flex gap-4 border-t border-edge bg-raised px-3 py-1.5 font-ui text-xs text-ink-dim"
  >
    <span>
      <kbd class="font-mono">Up</kbd> <kbd class="font-mono">Down</kbd> move
    </span>
    <span><kbd class="font-mono">Enter</kbd> go</span>
    <span><kbd class="font-mono">Esc</kbd> close</span>
  </div>
</dialog>
