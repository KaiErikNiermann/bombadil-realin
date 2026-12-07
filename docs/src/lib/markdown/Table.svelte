<!--
  A Markdown table in a box that scrolls sideways on its own, so a table
  wider than a phone does not make the whole page scroll. The table keeps
  `display: table` (and its semantics); only the wrapper scrolls.
-->
<script lang="ts">
  import type {Snippet} from 'svelte';
  import type {HTMLTableAttributes} from 'svelte/elements';

  const {children, ...rest}: HTMLTableAttributes & {children?: Snippet} =
    $props();
</script>

<div class="table-scroll">
  <table {...rest}>{@render children?.()}</table>
</div>
