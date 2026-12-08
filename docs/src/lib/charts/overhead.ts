/**
 * The charts on "What real input costs", built at build time from the runs the page's tables
 * come from (`bench/results/`), through the same summary code as the benchmark driver
 * (`bench/summary.ts`): each bar is the median run, its whisker the smallest and largest run.
 */

import overheadRuns from '../../../../bench/results/overhead-30s.jsonl?raw';
import startupRuns from '../../../../bench/results/startup-10s.jsonl?raw';
import {
  actionsPerMinute,
  parseSamples,
  spreadOf,
  type Route,
  type Sample,
} from '../../../../bench/summary.ts';
import type {Group, Series} from './types.ts';

const overhead = parseSamples(overheadRuns);
const startup = parseSamples(startupRuns);

/** The routes in the page's order: the baseline, the harness alone, then real input. */
const ROUTE_SERIES: readonly (Series & {key: Route})[] = [
  {key: 'headless', label: 'headless', color: 'var(--color-series-base)'},
  {
    key: 'cdp',
    label: 'cdp',
    color: 'var(--color-series-base)',
    hatch: true,
  },
  {key: 'x11', label: 'x11', color: 'var(--color-series-1)'},
  {key: 'wayland', label: 'wayland', color: 'var(--color-series-2)'},
];

/** The real-input routes alone, for what only they record. */
const REAL_SERIES = ROUTE_SERIES.filter(
  (s) => s.key === 'x11' || s.key === 'wayland'
);

/** The workloads in the page's order, labelled by their main action. */
const WORKLOADS = [
  {key: 'rows', label: 'Clicks'},
  {key: 'keys', label: 'Typing'},
  {key: 'canvas', label: 'Drags'},
] as const;

type Metric = (sample: Sample) => number | null;

/** One group per workload (or one for all runs), one bar per route that ran it. */
function groups(
  samples: readonly Sample[],
  series: readonly (Series & {key: Route})[],
  metric: Metric,
  by: readonly {readonly key: string; readonly label: string}[]
): Group[] {
  return by.map(({key, label}) => {
    const values: Record<string, number | undefined> = {};
    const ranges: Record<string, readonly [number, number] | undefined> = {};
    for (const s of series) {
      const spread = spreadOf(
        samples
          .filter((x) => x.workload === key && x.route === s.key)
          .map((x) => metric(x))
      );
      if (spread === null) continue;
      values[s.key] = spread.median;
      ranges[s.key] = [spread.min, spread.max];
    }
    return {label, values, ranges};
  });
}

export const routeSeries = ROUTE_SERIES;
export const realSeries = REAL_SERIES;

export const actionsPerMinuteGroups = groups(
  overhead,
  ROUTE_SERIES,
  actionsPerMinute,
  WORKLOADS
);

export const mainActionGroups = groups(
  overhead,
  ROUTE_SERIES,
  (s) => s.mainMedianMs,
  [
    {key: 'rows', label: 'Click'},
    {key: 'keys', label: 'TypeText'},
    {key: 'canvas', label: 'Drag'},
  ]
);

export const deliveryWaitGroups = groups(
  overhead,
  REAL_SERIES,
  (s) => s.waitMedianMs,
  WORKLOADS
);

export const startupGroups = groups(
  startup,
  ROUTE_SERIES,
  (s) => s.firstActionS,
  [{key: 'rows', label: 'Clicks page, NVMe disk'}]
);
