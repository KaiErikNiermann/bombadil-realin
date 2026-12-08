<script lang="ts">
  import ApiMembers from '#lib/api/ApiMembers.svelte';
  import {moduleAnchor} from '#lib/api/anchors.ts';

  let {data} = $props();
  const {modules} = $derived(data.api);

  const KIND_LABEL = {
    function: 'function',
    const: 'const',
    interface: 'interface',
    type: 'type',
  } as const;
</script>

<article class="prose">
  <h1>API reference</h1>
  <p>
    Generated from the library at build time: every type and signature from its
    TypeScript sources through TypeDoc, and each description from the doc
    comment in the source.
  </p>
</article>

{#each modules as module (module.specifier)}
  <section class="flex flex-col gap-6">
    <header class="prose">
      <h2 id={moduleAnchor(module.specifier)}>
        <code>{module.specifier}</code>
      </h2>
      <p>
        Exports of <code>import … from '{module.specifier}'</code>.
      </p>
    </header>
    {#each module.entries as entry (entry.anchor)}
      <div id={entry.anchor} class="measure flex flex-col gap-3">
        <h3 class="flex flex-wrap items-baseline gap-3 font-ui">
          <a
            href="#{entry.anchor}"
            class="font-mono text-lg font-medium text-ink no-underline hover:text-accent"
          >
            {entry.name}
          </a>
          <span
            class="text-xs font-normal tracking-label text-ink-dim uppercase"
          >
            {KIND_LABEL[entry.kind]}
          </span>
          {#if entry.source}
            <a href={entry.source} class="ms-auto text-xs font-normal">
              source
            </a>
          {/if}
        </h3>
        <div class="prose">
          <!-- eslint-disable-next-line svelte/no-at-html-tags -- generated from the library's types at build time -->
          {@html entry.signature}
          <!-- eslint-disable-next-line svelte/no-at-html-tags -- the library's own doc comments, rendered at build time -->
          {@html entry.description}
        </div>
        {#if entry.members.length > 0}
          <ApiMembers members={entry.members} />
        {/if}
      </div>
    {/each}
  </section>
{/each}
