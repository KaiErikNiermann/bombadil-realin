---
title: What real input costs
description: Action times, throughput, start-up, CPU and delivery waits with real input, measured next to Bombadil's own CDP input and headless Bombadil.
---

<script lang="ts">
  import BarChart from '#lib/charts/BarChart.svelte';
  import {
    actionsPerMinuteGroups,
    deliveryWaitGroups,
    mainActionGroups,
    realSeries,
    routeSeries,
    startupGroups,
  } from '#lib/charts/overhead.ts';

  const whole = (value: number) => value.toFixed(0);
  const tenths = (value: number) => value.toFixed(1);
</script>

# What real input costs

Real input is slower than Bombadil's own CDP input, because every injected event goes through the window system and the proxy waits until the page has seen it. This page measures by how much: with X11 input, Bombadil made 7% fewer actions per minute on a page of clicks, 14% fewer on typing and 20% fewer on drags than with CDP input; with Wayland input, 30% to 56% fewer.

All numbers come from one machine (AMD Ryzen 9 9900X3D, Linux 7.2, Chrome 156, Bombadil 0.8.1, Xvfb 21.1.25, KWin 6.8.2). They are the median of 5 runs of 30 s for each route and workload, with the smallest and largest of the 5 in brackets.

## What was compared

| Route | What runs |
| --- | --- |
| `headless` | Bombadil alone (`bombadil browser test --headless`), Chrome headless: the baseline without realin |
| `cdp` | `realin run --input cdp`: headed Chrome on Xvfb behind the proxy, with Bombadil's own CDP input |
| `x11` | `realin run --input x11`: the same, with input carried out as XTest on Xvfb |
| `wayland` | `realin run --input wayland`: headed Chrome in a nested KWin, with input carried out through EIS |

Three workloads, each an example page with its spec, use only Bombadil's built-in actions, so every route can run them:

| Workload | Page and spec | Main action |
| --- | --- | --- |
| clicks | `rows.html`, `rows.ts`: Click and DoubleClick on list rows | Clicking |
| typing | `keys.html`, `keys.ts`: focus a field, PressKey, TypeText | Typing |
| drags | `canvas.html`, `canvas.ts`: MouseDrag of 8 steps with 20 ms between steps | Dragging |

The time of an action is the gap from its line in Bombadil's log to the next action's line, so it includes Bombadil's own work between actions (capturing the state, checking the properties). Actions per minute are counted over the time from the first action to the last. The delivery wait is how long the proxy waited for the page to see each injected event, from the run's `input.jsonl`. CPU time is user plus system time of the whole process tree (Xvfb or KWin, Chrome and its helpers, the proxy, Bombadil), from GNU time.

## Results

<BarChart
  title="Actions per minute"
  caption="Bar: the median of 5 runs of 30 s; whisker: the fewest to the most. Longer is faster."
  series={routeSeries}
  groups={actionsPerMinuteGroups}
  format={whole}
  unit="/min"
/>

<BarChart
  title="Time of the main action"
  caption="Median ms from the action to the next one, median run of 5; whisker: the fastest to the slowest run. Shorter is faster."
  series={routeSeries}
  groups={mainActionGroups}
  format={whole}
  unit="ms"
/>

Clicks (`rows.html`):

| Route | Actions/min | Click, median ms | Click, p90 ms | CPU s per run |
| --- | --- | --- | --- | --- |
| headless | 2103 (2032-2143) | 33 (33-33) | 34 (34-34) | 5.9 (5.8-6.8) |
| cdp | 2080 (2011-2134) | 33 (33-33) | 34 (34-34) | 7.4 (7.2-7.6) |
| x11 | 1937 (1913-1958) | 33 (33-33) | 43 (36-47) | 10.0 (9.2-10.1) |
| wayland | 1292 (1277-1310) | 49 (49-49) | 65 (65-65) | 8.7 (8.6-9.4) |

Typing (`keys.html`):

| Route | Actions/min | TypeText, median ms | TypeText, p90 ms | CPU s per run |
| --- | --- | --- | --- | --- |
| headless | 3210 (3173-3269) | 17 (17-17) | 33 (18-33) | 8.8 (8.7-9.5) |
| cdp | 3147 (3112-3221) | 17 (17-17) | 33 (20-33) | 11.5 (10.8-11.6) |
| x11 | 2694 (2533-2753) | 18 (17-18) | 35 (34-44) | 11.8 (11.6-12.0) |
| wayland | 1370 (1356-1394) | 50 (50-51) | 83 (82-85) | 9.5 (9.1-9.6) |

Drags (`canvas.html`):

| Route | Actions/min | Drag, median ms | Drag, p90 ms | CPU s per run |
| --- | --- | --- | --- | --- |
| headless | 476 (451-508) | 200 (200-201) | 218 (217-218) | 2.5 (2.3-2.6) |
| cdp | 460 (410-498) | 199 (197-199) | 204 (203-217) | 4.0 (3.8-4.1) |
| x11 | 369 (327-378) | 266 (263-267) | 284 (281-284) | 4.3 (4.0-4.5) |
| wayland | 320 (288-347) | 300 (300-301) | 316 (315-316) | 5.1 (4.5-5.2) |

How long the proxy waited for the page to see each injected event, in ms (median of each run's median and of each run's 90th percentile):

<BarChart
  title="Delivery wait per injected event"
  caption="Median ms the proxy waited for the page to see an event, median run of 5; whisker: the fastest to the slowest run."
  series={realSeries}
  groups={deliveryWaitGroups}
  format={tenths}
  unit="ms"
/>

| Workload | `x11`, median | `x11`, p90 | `wayland`, median | `wayland`, p90 |
| --- | --- | --- | --- | --- |
| clicks | 0.7 (0.7-0.8) | 6.9 (6.9-12.6) | 6.6 (6.6-6.6) | 12.9 (12.9-12.9) |
| typing | 0.4 (0.4-0.5) | 6.4 (2.5-6.6) | 6.5 (6.5-6.6) | 13.5 (13.1-20.2) |
| drags | 6.9 (6.8-7.0) | 14.0 (13.8-19.2) | 7.0 (6.9-7.1) | 19.7 (19.5-19.7) |

No injected event went undelivered in these runs: 0 of 32,388 on `x11` and 0 of 20,534 on `wayland`. Actions per minute include the actions that are not the main one (Waiting, the focus clicks of the typing spec), so they fall by less than the main action's time rises.

## What the numbers show

- **Harness without real input.** `cdp` under realin made as many actions per minute as Bombadil alone (1% to 3% fewer, inside the spread of the runs), with the same action times. Headed Chrome on Xvfb cost CPU: 1.5 to 2.7 s more per 30 s run than headless Chrome.
- **X11.** A click or a TypeText took the same median time as with CDP input (33 and 18 ms against 33 and 17 ms); the slower tail (p90 43 against 34 ms for clicks) and the fewer actions per minute come from the events that waited longer, up to about 7 ms at the 90th percentile. A drag took 67 ms longer at the median, since each of its steps is a separate event that waits for delivery (about 7 ms each at the median).
- **Wayland.** Every event waited about 6.5 to 7 ms at the median for the page to see it, so actions made of several events slowed down most: a TypeText took 50 ms against 17 ms with CDP input. Why EIS delivery through KWin took this long, compared with XTest on Xvfb, was not measured separately.
- **CPU.** Per 30 s run, `x11` used 0.3 to 2.6 s more CPU than `cdp`, and `wayland` 1.1 to 1.3 s more on clicks and drags; on typing `wayland` used 2 s less than `cdp`, having made 56% fewer actions in the same time.

## Start-up

The time from launch to Bombadil's first action, in 10 s runs on the same machine, 3 runs each, with run folders on an NVMe disk:

<BarChart
  title="Seconds to the first action"
  caption="Median of 3 runs; whisker: the fastest to the slowest."
  series={routeSeries}
  groups={startupGroups}
  format={tenths}
  unit="s"
/>

| Route | Seconds to first action |
| --- | --- |
| headless | 0.4 (0.3-0.4) |
| cdp | 0.6 (0.6-0.6) |
| x11 | 0.6 (0.6-0.6) |
| wayland | 1.0 (0.9-1.1) |

Start-up depends on the disk the run folder is on, since Chrome's profile lives in it. In the 30 s runs, whose run folders were on a spinning disk, the first action came after 2.8 to 4.0 s (medians) on the three realin routes and 0.4 s for Bombadil alone, which keeps its profile in the system temporary folder. The action times and actions per minute of the two sets of runs agreed (for clicks, 33, 33 and 48 ms on NVMe against 33, 33 and 49 ms).

## Reproducing

```bash
just bench-overhead          # 5 runs of 30 s per route and workload, about 35 minutes
just bench-overhead 3 10     # 3 runs of 10 s
```

The driver is `bench/overhead.ts` (Node 22.18 or later runs it directly). It interleaves the runs (sample 1 of every route, then sample 2, with the route order rotated each time), starts each run only once the 1-minute load average is at most 4 (`--max-load`), appends each finished run to `results.jsonl` in the output folder and skips runs already there when started again, and writes the tables above as `summary-30s.md`. Every run records the load average before and after it. 43 of the runs on this page ran before the driver had that gate and 17 with it; across all 60 the load average was at most 5.8 before a run and 4.2 after. 17 runs of a first pass that started while another job loaded the machine (load average up to 52) were thrown away and run again; one of them, on `wayland`, had made no action at all in its 30 s.

These are measurements of one machine and these three pages. A page that does more work per event, or a spec that sends more events per action, will see different numbers; the delivery waits in `input.jsonl` of your own runs show what real input costs there.
