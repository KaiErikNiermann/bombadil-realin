<!--
  Hover types for twoslash code blocks. Twoslash draws each popup inside
  its <pre>, which scrolls sideways and so clips anything that leaves it;
  twoslash-hub's client shows a copy of the hovered token's popup in a
  fixed layer instead, and keeps it on its token while the page or the
  block scrolls. The layer's styles are in src/styles/twoslash.css.
-->
<script lang="ts">
  import {attachTwoslashPopups} from '@appulsauce/twoslash-hub/client';

  $effect(() => attachTwoslashPopups());
</script>
