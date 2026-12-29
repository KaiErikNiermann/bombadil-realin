<!--
  Horizontal grouped bars: one group per row label (a workload), one bar per series, the value
  printed at each bar's end. A group may give a range per series, drawn as a whisker over the bar
  (what the range means is the caption's to say). A range too narrow to read as a whisker (under
  MIN_WHISKER_PX at the rendered width) is printed instead, as a "±" after the value: two caps a
  few pixels apart say only "small", the number says how small. Bars, whiskers and
  labels share one scale from zero across the chart. Drawn with CSS rather than an SVG, so text
  keeps the page's type scale.
-->
<script lang="ts">
  import type {Group, Series} from './types.ts';

  interface Props {
    title: string;
    /** What the numbers are, shown under the title ("ms per sentence, median; lower is faster"). */
    caption: string;
    series: readonly Series[];
    groups: readonly Group[];
    /** A value as a number, without its unit ("1.61", "1358"). */
    format: (value: number) => string;
    /** The unit after every value ("ms", "MiB"). */
    unit: string;
  }

  let {title, caption, series, groups, format, unit}: Props = $props();

  const withUnit = (value: number): string => `${format(value)} ${unit}`;
  /** A "±" to two significant figures: a spread is known no better than that. */
  const delta = (value: number): string => String(Number(value.toPrecision(2)));

  const max = $derived(
    Math.max(
      0,
      ...groups.flatMap((g) =>
        series.map((s) =>
          Math.max(g.values[s.key] ?? 0, g.ranges?.[s.key]?.[1] ?? 0)
        )
      )
    )
  );
  /** A value's fraction of the scale, 0 to 1; CSS multiplies it by the room left for marks. */
  const share = (value: number): number => (max > 0 ? value / max : 0);

  /** The narrowest whisker drawn, in CSS px: two cap heights (--whisker-cap, 10px). A shorter one
   * reads as its two caps touching, an "H" that says only "small". */
  const MIN_WHISKER_PX = 20;
  const PM_NOTE =
    'Ranges too narrow to draw are given as ±, the larger distance from the value to either end.';
  /** Width of the scale's track in CSS px, measured; until then (server render) every range that
   * has width gets its whisker. */
  let track = $state<number | undefined>();
  /** How a range is shown: a whisker, a "±" (the larger distance from the value to either end),
   * or nothing for a range without width (one process, one sample). */
  const shape = (
    value: number,
    range: readonly [number, number] | undefined
  ) => {
    if (!range || range[1] <= range[0]) return {kind: 'none'} as const;
    const px = (track ?? Infinity) * (share(range[1]) - share(range[0]));
    return px >= MIN_WHISKER_PX
      ? ({kind: 'whisker', range} as const)
      : ({
          kind: 'pm',
          delta: Math.max(range[1] - value, value - range[0]),
        } as const);
  };
  const hasPm = $derived(
    groups.some((g) =>
      series.some((s) => {
        const v = g.values[s.key];
        return v !== undefined && shape(v, g.ranges?.[s.key]).kind === 'pm';
      })
    )
  );
</script>

<figure class={['chart', hasPm && 'wide-values']}>
  <figcaption class="flex flex-col gap-1">
    <span class="text-sm font-semibold text-ink">{title}</span>
    <span class="text-xs text-ink-dim">
      {hasPm ? `${caption} ${PM_NOTE}` : caption}
    </span>
  </figcaption>
  {#if series.length > 1}
    <ul class="legend" aria-label="Series">
      {#each series as s (s.key)}
        <li class="flex items-center gap-1.5 text-xs text-ink-dim">
          <span
            class={['swatch', s.hatch && 'hatch']}
            style:--bar-color={s.color}
            aria-hidden="true"
          ></span>{s.label}
        </li>
      {/each}
    </ul>
  {/if}
  <div class="groups">
    <span class="track" aria-hidden="true" bind:clientWidth={track}></span>
    {#each groups as g (g.label)}
      <div class="group" role="group" aria-label={g.label}>
        <span class="text-xs font-semibold text-ink">{g.label}</span>
        {#each series as s (s.key)}
          {const value = $derived(g.values[s.key])}
          {const given = $derived(g.ranges?.[s.key])}
          {#if value !== undefined}
            {const r = $derived(shape(value, given))}
            {const spread = $derived(
              !given || r.kind === 'none'
                ? ''
                : `, range ${withUnit(given[0])} to ${withUnit(given[1])}`
            )}
            <div
              class="bar-row"
              title="{g.label}, {s.label}: {withUnit(value)}{spread}"
            >
              <span class="sr-only">{s.label}{spread}</span>
              <span
                class={['bar', s.hatch && 'hatch']}
                style:--bar-color={s.color}
                style:--bar-share={share(value)}
              ></span>
              {#if r.kind === 'whisker'}
                {#each ['whisker-halo', 'whisker'] as part (part)}
                  <span
                    class={part}
                    aria-hidden="true"
                    style:--from={share(r.range[0])}
                    style:--to={share(r.range[1])}
                  ></span>
                {/each}
              {/if}
              <span
                class="value text-xs text-ink"
                style:--at={share(
                  r.kind === 'whisker' ? Math.max(value, r.range[1]) : value
                )}
              >
                {format(value)}{#if r.kind === 'pm'}<span
                    class="text-ink-dim"
                    aria-hidden="true"
                  >
                    &nbsp;±&nbsp;{delta(r.delta)}
                  </span>{/if}&nbsp;{unit}
              </span>
            </div>
          {/if}
        {/each}
      </div>
    {/each}
  </div>
</figure>

<style>
  .chart {
    display: flex;
    flex-direction: column;
    gap: var(--space-3);
    padding: var(--space-4);
    border: var(--hairline);
    border-radius: var(--radius-md);
    background: var(--color-raised);
  }

  /* A row even inside prose, whose lists are columns. */
  .legend {
    display: flex;
    flex-direction: row;
    flex-wrap: wrap;
    gap: var(--space-1) var(--space-4);
    padding: 0;
    margin: 0;
    list-style: none;
  }

  .swatch {
    flex: none;
    inline-size: var(--space-3);
    block-size: var(--space-3);
    border-radius: var(--radius-bar);
    background: var(--bar-color);
  }

  /* An empty line as wide as the scale, measured to decide which ranges are wide enough to draw. */
  .track {
    position: absolute;
    inset-block-start: 0;
    inset-inline-start: 0;
    inline-size: calc(100% - var(--value-room));
  }

  .wide-values {
    --value-room: var(--value-room-wide);
  }

  .groups {
    position: relative;
    display: flex;
    flex-direction: column;
    gap: var(--space-4);
  }

  .group {
    display: flex;
    flex-direction: column;
    gap: var(--bar-gap);
  }

  /* Bar, whisker and value stacked in one grid cell and placed along the row by their share of
     the scale, which spans the row less a fixed room for the longest value's label. */
  .bar-row {
    display: grid;
    align-items: center;
  }

  .bar-row > * {
    grid-area: 1 / 1;
  }

  .bar {
    inline-size: calc((100% - var(--value-room)) * var(--bar-share));
    min-inline-size: var(--bar-gap);
    block-size: var(--bar-thickness);
    border-start-end-radius: var(--radius-bar);
    border-end-end-radius: var(--radius-bar);
    background: var(--bar-color);
  }

  /* A line from low to high with end caps, in the ink colour, over a halo: the same shape
     --whisker-ring larger on every side, in the chart's surface colour, so the part over a dark bar
     stays visible. Borders and backgrounds rather than a drop-shadow filter: Firefox rasterises a
     filtered element on its own surface and drew the line up to 0.48 device px off the bar's
     centre; plain boxes snap like the bar does. */
  .whisker,
  .whisker-halo {
    --line: calc(var(--whisker-width) + 2 * var(--ring));

    inline-size: calc(
      (100% - var(--value-room)) * (var(--to) - var(--from)) + 2 * var(--ring)
    );
    block-size: calc(var(--whisker-cap) + 2 * var(--ring));
    margin-inline-start: calc(
      (100% - var(--value-room)) * var(--from) - var(--ring)
    );
    border-inline: var(--line) solid var(--ink);
    background: linear-gradient(var(--ink), var(--ink)) center / 100%
      var(--line) no-repeat;
  }

  .whisker {
    --ring: 0px;
    --ink: var(--color-ink);
  }

  .whisker-halo {
    --ring: var(--whisker-ring);
    --ink: var(--color-raised);
  }

  .value {
    justify-self: start;
    margin-inline-start: calc(
      (100% - var(--value-room)) * var(--at) + var(--space-2)
    );
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }

  /* Stripes at 135 degrees: the series colour and the same colour faded into the surface. Last,
     so it replaces the plain fill of a bar or swatch. */
  .hatch {
    background: repeating-linear-gradient(
      135deg,
      var(--bar-color) 0 var(--hatch-band),
      color-mix(in oklch, var(--bar-color) 40%, var(--color-raised))
        var(--hatch-band) calc(2 * var(--hatch-band))
    );
  }
</style>
