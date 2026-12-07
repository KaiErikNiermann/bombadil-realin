---
title: Run folders and reports
description: What a run leaves behind, how pages can log their own events, and how runs are summarised.
---

# Run folders and reports

## A run folder

Every run gets a folder of its own under the runs folder (`--runs-dir`, `runsDir`; `realin-runs` by default). Its name is the time, the page and the input route unless `--name` gives one. realin refuses a folder that already holds a run, since the event logs are appended to.

| File | What it holds |
| --- | --- |
| `bombadil.log` | Bombadil's output: each action, and each violation with its property and state |
| `trace.bin` | Bombadil's trace, for `bombadil browser inspect` |
| `input.jsonl` | Every CDP mouse, key and text event Bombadil sent, one JSON line each, with how it was carried out and, on the `x11` and `wayland` routes, how long the page took to see it |
| `page-events.jsonl` | What pages posted to the event sink (below) |
| `chrome.log` | Chrome's standard error |
| `xauthority` | The display's cookie (`x11` and `cdp` routes), readable only by its owner |
| `profile/` | Chrome's profile for the run |
| `run.json` | The outcome: route, URL, specification, Bombadil's exit code, duration and the summary |

## The event sink

Pages can post their own events to `/__realin/log`. With `--serve`, realin's page server answers that path; for pages from any other server (a dev server, a deployed site), realin's probe takes posts to that path made with `navigator.sendBeacon` or `fetch` (a string body, method `POST`) and hands them to the proxy over its CDP binding instead of the network, so the sink works either way. Each request body is appended to `page-events.jsonl` as one line (line breaks inside it become spaces). For the summary to count clicks, a body is a batch of events with their `type` and `detail`, as the example pages send it:

```js notwoslash
const queue = [];
for (const type of ['click', 'dblclick']) {
  document.addEventListener(type, (e) => queue.push({ type, detail: e.detail, trusted: e.isTrusted }), { capture: true });
}
const flush = () => {
  if (queue.length > 0) navigator.sendBeacon('/__realin/log', JSON.stringify({ page: 'app', events: queue.splice(0) }));
};
setInterval(flush, 250);
addEventListener('pagehide', flush);
```

The summary counts `click` events by `detail` and `dblclick`s from these batches, and ignores other fields and event types; a page that posts nothing shows empty click columns. A line that is not such a batch makes `realin report` fail for that folder, naming the line. Events still queued when Chrome stops are lost, so the last quarter second of a run may be missing.

## Reports

```bash
pnpm exec realin report realin-runs/*
pnpm exec realin report --json realin-runs/demo-x11
```

prints one row per run folder, or a JSON array with `--json`. From TypeScript:

```ts
import { report } from 'bombadil-realin';

const [summary] = await report(['realin-runs/demo-x11']);
console.log(summary?.clickDetails); // clicks by event.detail, from pages that post to the sink
console.log(summary?.undelivered); // injected events the page did not see in time
```

| Field | Meaning |
| --- | --- |
| `input` | The route the proxy logged events for, or `null` if it logged none |
| `actions` | Bombadil's actions by the verb its log prints (`Clicking`, `Double-clicking`, `Dragging`, ...); custom actions as `name()`. A custom action runs in the page, so its events are synthetic and do not pass through realin: a run whose actions are mostly custom tested little real input |
| `violations` | Violation reports per property |
| `clickDetails` | `click` events the page posted, by `event.detail` |
| `dblclicks` | `dblclick` events the page posted |
| `undelivered` | Injected events the page did not report seeing within the proxy's wait |

A non-zero `undelivered` means the page did not see an event the proxy carried out, for example because it was covered or the page was navigating; every measured run on these pages had 0. During a native drag (selected text or a `draggable` element dragged), Chrome sends the page no pointer events until the drag ends: a move counts as seen when it arrives as `dragover`, and the release when it arrives as `dragend`. Before realin counted those, each move of such a drag waited out the proxy's 2 s and was reported undelivered.

A point off the screen (the display is `--width` by `--height`, 1024 by 768 by default) is carried out at the nearest point on it, as a real pointer pushed past the edge stops there, and its line in `input.jsonl` has `clamped` with the point asked for. A move that ends where the pointer already is moves nothing and is not waited for. Before, the X server clamped such moves itself and EIS dropped them, so on the `wayland` route each one waited out the 2 s and was reported undelivered.
