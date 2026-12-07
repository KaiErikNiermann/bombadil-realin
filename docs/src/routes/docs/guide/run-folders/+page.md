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
| `xvfb.log` | Xvfb's standard error (`x11` and `cdp` routes) |
| `kwin.log`, `dbus.log` | The nested KWin's and its D-Bus daemon's standard error (`wayland` route) |
| `xauthority` | The display's cookie (`x11` and `cdp` routes), readable only by its owner |
| `profile/` | Chrome's profile for the run |
| `run.json` | The outcome: route, URL, specification, Bombadil's exit code, duration, the summary, `failed` and `problems` (below) |

## Problems

Besides the test's own result, a run can go wrong in ways that make that result worthless: Chrome crashes, the display server exits, real input cannot be carried out, or Bombadil makes no actions at all. realin watches for these and lists each one in `run.json` under `problems`, with its `source`, a `message`, whether it is `fatal`, when it was first seen (`atS`, seconds into the run), how often (`count`) and the `log` that says more. The same messages are printed on standard error at the end of the run.

| Problem | Source | Fatal |
| --- | --- | --- |
| Chrome, Xvfb, KWin or its D-Bus daemon exits during the run, with its exit code or signal and the last lines of its log | `chrome`, `xvfb`, `kwin`, `dbus` | yes |
| The page server or the proxy stops during the run | `pages`, `proxy` | yes |
| An event cannot be carried out on the `x11` or `wayland` route (the connection to the X server or the compositor failed), so it goes to Chrome over CDP instead; its line in `input.jsonl` has `error` and `fell_back` | `input` | yes |
| Bombadil is killed by a signal, such as `SIGSEGV` | `bombadil` | yes |
| Bombadil makes no actions, so the run tested nothing | `bombadil` | no |
| Injected events that the page did not see in time (`undelivered` in the summary) | `input` | no |
| A mouse event with no equivalent on the route, such as an unsupported button, goes to Chrome over CDP | `input` | no |
| The connection between Bombadil and Chrome breaks | `proxy` | no |

When a fatal problem is seen while Bombadil runs, realin stops Bombadil (SIGTERM, then SIGKILL after 5 s), adds a note that it did, and sets `failed`. `realin run` then exits 3 whatever Bombadil returned, and `run()` in the TypeScript package rejects with a `RealinError` whose `outcome` holds the run. `exitCode` stays Bombadil's own code, which is 128 plus the signal's number when a signal ended Bombadil (143 after SIGTERM). A dependency that fails before the run starts (Xvfb, KWin, dbus or Chrome exiting at start-up) makes `realin run` exit 3 at once with the same kind of message, without a `run.json`.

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
console.log(summary?.fellBack); // events that went to Chrome over CDP because injection failed
```

| Field | Meaning |
| --- | --- |
| `input` | The route the proxy logged events for, or `null` if it logged none |
| `actions` | Bombadil's actions by the verb its log prints (`Clicking`, `Double-clicking`, `Dragging`, ...); custom actions as `name()`. A custom action runs in the page, so its events are synthetic and do not pass through realin: a run whose actions are mostly custom tested little real input |
| `violations` | Violation reports per property |
| `clickDetails` | `click` events the page posted, by `event.detail` |
| `dblclicks` | `dblclick` events the page posted |
| `undelivered` | Injected events the page did not report seeing within the proxy's wait |
| `fellBack` | Events that could not be carried out on the route and went to Chrome over CDP instead |

A non-zero `undelivered` means the page did not see an event the proxy carried out, for example because it was covered or the page was navigating; every measured run on these pages had 0. During a native drag (selected text or a `draggable` element dragged), Chrome sends the page no pointer events until the drag ends: a move counts as seen when it arrives as `dragover`, and the release when it arrives as `dragend`. Before realin counted those, each move of such a drag waited out the proxy's 2 s and was reported undelivered.

A point off the screen (the display is `--width` by `--height`, 1024 by 768 by default) is carried out at the nearest point on it, as a real pointer pushed past the edge stops there, and its line in `input.jsonl` has `clamped` with the point asked for. A move that ends where the pointer already is moves nothing and is not waited for. Before, the X server clamped such moves itself and EIS dropped them, so on the `wayland` route each one waited out the 2 s and was reported undelivered.
