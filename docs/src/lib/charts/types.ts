/** The data a bar chart (`BarChart.svelte`) draws. */

export interface Series {
  readonly key: string;
  readonly label: string;
  /** A colour token, e.g. `var(--color-series-1)`. */
  readonly color: string;
  /** Diagonal stripes: a variant of another series' entity in that series' colour. */
  readonly hatch?: boolean;
}

export interface Group {
  readonly label: string;
  readonly values: Readonly<Record<string, number | undefined>>;
  /** Optional `[low, high]` per series key, drawn as a whisker. */
  readonly ranges?: Readonly<
    Record<string, readonly [number, number] | undefined>
  >;
}
