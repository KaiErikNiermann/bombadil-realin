---
title: What real input finds
description: Measurements of click counting with CDP and real input, Chrome's multi-click thresholds, and a bug only real input finds.
---

# What real input finds

All numbers on this page come from runs on one Linux machine with Chrome 156 and Bombadil 0.8.1, unless a row says otherwise. Each is one run, not an average.

## Click counting

The probe page (`examples/pages/probe.html`, `just probe`) logs every mouse and pointer event. In 45 s runs:

| Input | Click actions | DoubleClick actions | Drags | Clicks by `detail` | `dblclick` |
| --- | --- | --- | --- | --- | --- |
| CDP | 521 | 166 | 164 | 1: 684, 2: 166 | 166 |
| X11 | 459 | 132 | 105 | 1: 598, 2: 184, 3: 45 | 184 |

With X11 input there were 52 more `dblclick`s than DoubleClick actions: presses of separate actions (a Click, then a Click or a DoubleClick) that landed close in time and place. 45 clicks were triple clicks. Neither happened with CDP input.

The `wayland` route gave the same kind of counts in a 30 s run (KWin 6.8.2): 198 Click, 67 DoubleClick and 77 drag actions made clicks with `detail` 1: 276, 2: 100 and 3: 32, with no injected event undelivered and a 99th-percentile delivery time of 20 ms.

## When Chrome counts a repeat

`realin clicks` (`just clicks`) measures it: XTest press pairs at set gaps and offsets on Xvfb, 3 of each. With Chrome 156 the second press continued the count up to a gap of 500 ms (6 of 6 at 500 ms, 0 of 3 at 501 ms) and up to 2 px from the first press on each axis (counted at 2 px, not at 3 px).

That matches Chromium's source: `kDoubleClickTimeMs = 500` compared with `<=` (`ui/events/event_constants.h`), and `kDoubleClickWidth` and `kDoubleClickHeight` of 4 halved (`ui/events/event.cc`, `IsRepeatedClickEvent`), with the times taken from the X server's event times (`ui/events/x/events_x_utils.cc`). After a triple click the count starts again at 1, since the triple-click flag is part of the flags compared.

Bombadil clicks the centre of an element, so its repeated presses on one element land on exactly the same point, and any two within 500 ms count as one multi-click.

## A bug only real input finds

`examples/pages/rows.html` is a list where one click selects a row and a double click renames it. Its click handler dispatches on the click count and knows only 1 and 2 (`byClickCount[e.detail](row)`), so a real triple click throws a `TypeError`. `rows.html?fixed` treats counts above 2 as a double click, as the negative control. `examples/specs/rows.ts` clicks and double-clicks rows and checks Bombadil's `noUncaughtExceptions` plus three invariants of the list.

3-minute runs, the three side by side (`just demo 3m` runs them one after another):

| Page | Input | Actions | Clicks by `detail` | Violations |
| --- | --- | --- | --- | --- |
| `rows.html` | CDP | 4021 Click, 1377 DoubleClick | 1: 3382, 2: 1377 | none |
| `rows.html` | X11 | 3066 Click, 1046 DoubleClick | 1: 2895, 2: 1313, 3: 411 | 411 `noUncaughtExceptions` |
| `rows.html?fixed` | X11 | 3031 Click, 982 DoubleClick | 1: 2865, 2: 1219, 3: 383 | none |

Each X11 violation matches one triple click, and the fixed page met 383 triple clicks without a violation, so the failures come from the page's handler and not from the harness. The CDP run cannot find this bug however long it runs: Bombadil's actions only ever state a click count of 1 or 2. On the `wayland` route a 60 s run found it too: 110 triple clicks, 110 violations.

The first violation in the X11 run was a `Click` on "Taxes", then 78 ms later a `DoubleClick` on "Taxes", whose two real presses Chrome counted as the second and third click:

```text
00:00.532 Clicking <li> (x: 200.0, y: 120.0, content: "Taxes")
00:00.583 Waiting
00:00.610 Double-clicking <li> (x: 200.0, y: 120.0, content: "Taxes")
noUncaughtExceptions was violated:
  - "Uncaught TypeError: byClickCount[...] is not a function ..."
```

The end-to-end test (`just test-e2e`) runs this demo through the `cdp` and `x11` routes in CI and checks that only X11 input fails, and that the fixed page meets triple clicks without failing.
