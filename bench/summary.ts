/**
 * What a benchmark run records and how runs are summarised, shared by the driver
 * (`bench/overhead.ts`) and the docs site's charts, so a chart and a table built from the same
 * runs show the same numbers. No Node APIs: the docs site imports it in the browser build.
 */

export const ROUTES = ["cdp", "x11", "wayland", "headless"] as const;
export type Route = (typeof ROUTES)[number];
export const isRoute = (value: string): value is Route => (ROUTES as readonly string[]).includes(value);

export interface ActionStats {
  readonly actions: number;
  /** Seconds from the first action to the start of the last, which actions/min is over. */
  readonly activeS: number;
  /** Milliseconds from each main action to the next action: median and 90th percentile. */
  readonly mainMedianMs: number | null;
  readonly mainP90Ms: number | null;
  readonly mainCount: number;
}

export interface DeliveryStats {
  /** Real routes: how long the proxy waited for the page to see each event, median and p90. */
  readonly waitMedianMs: number | null;
  readonly waitP90Ms: number | null;
  readonly events: number;
  readonly undelivered: number;
}

export interface Timed {
  readonly exitCode: number;
  readonly wallS: number;
  /** Seconds from launch until Bombadil printed its first action: displays, Chrome, proxy. */
  readonly firstActionS: number | null;
  readonly cpuS: number;
}

/** One finished run, as stored in `results.jsonl`. */
export interface Sample extends ActionStats, DeliveryStats, Timed {
  readonly workload: string;
  readonly route: Route;
  readonly sample: number;
  readonly limitS: number;
  /** The machine's 1-minute load average just before and just after the run (`/proc/loadavg`). */
  readonly loadBefore: number | null;
  readonly loadAfter: number | null;
}

/** The runs in a `results.jsonl`, one JSON object per line. */
export const parseSamples = (text: string): Sample[] =>
  text
    .split("\n")
    .filter((line) => line !== "")
    .map((line) => JSON.parse(line) as Sample);

export function quantile(sorted: readonly number[], q: number): number | null {
  if (sorted.length === 0) return null;
  const at = (sorted.length - 1) * q;
  const low = Math.floor(at);
  const lower = sorted.at(low) ?? 0;
  const upper = sorted.at(Math.min(low + 1, sorted.length - 1)) ?? lower;
  return lower + (upper - lower) * (at - low);
}

export const ascending = (values: readonly number[]): number[] => values.toSorted((a, b) => a - b);

/** A value over several runs: the median run's, and the smallest and largest. */
export interface Spread {
  readonly median: number;
  readonly min: number;
  readonly max: number;
}

/** The spread of the known values, `null` when there are none. */
export function spreadOf(values: readonly (number | null)[]): Spread | null {
  const known = ascending(values.filter((value): value is number => value !== null));
  const median = quantile(known, 0.5);
  const [min] = known;
  const max = known.at(-1);
  return median === null || min === undefined || max === undefined ? null : { median, min, max };
}

/** Actions per minute over the run's active time, `null` for a run that made no action. */
export const actionsPerMinute = (sample: Sample): number | null =>
  sample.activeS > 0 ? (sample.actions * 60) / sample.activeS : null;
