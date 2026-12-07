<script lang="ts">
  import {resolve} from '$app/paths';

  import Icon from '#lib/components/Icon.svelte';
  import {NAV} from '#lib/nav.ts';
  import {routeHref} from '#lib/route-href.ts';
  import site from '#lib/site.json';

  let {data} = $props();

  const guide = $derived(NAV.find((section) => section.title === 'Guide'));
</script>

<section class="flex flex-col gap-6 pt-6">
  <h1 class="font-mono text-2xl font-semibold tracking-tight">{site.name}</h1>
  <p class="max-w-(--measure) text-lg text-ink-dim">{site.description}</p>
  <!-- eslint-disable-next-line svelte/no-at-html-tags -- highlighted at build time from the site's install command -->
  <div class="max-w-(--measure)">{@html data.install}</div>
  <div class="flex flex-wrap gap-3">
    <a
      href={resolve('/docs/quickstart')}
      class="flex h-9 items-center gap-2 rounded-md bg-accent px-4 font-ui text-sm font-medium text-on-accent no-underline hover:opacity-90"
    >
      Quickstart <Icon name="arrow-right" size={14} />
    </a>
    <a
      href={resolve('/docs/installation')}
      class="flex h-9 items-center gap-2 rounded-md border border-edge px-4 font-ui text-sm font-medium text-ink no-underline hover:border-accent"
    >
      Installation
    </a>
  </div>
</section>

{#if guide}
  <section class="flex flex-col gap-4">
    <h2 class="font-ui text-xl font-semibold">{guide.title}</h2>
    <ul class="cards">
      {#each guide.pages as page (page.path)}
        <li>
          <a
            href={routeHref(page.path)}
            class="flex h-full flex-col gap-1 rounded-md border border-edge p-4 text-ink no-underline hover:border-accent"
          >
            <span class="font-ui text-sm font-semibold">{page.title}</span>
            <span class="text-sm text-ink-dim">{page.summary}</span>
          </a>
        </li>
      {/each}
    </ul>
  </section>
{/if}
