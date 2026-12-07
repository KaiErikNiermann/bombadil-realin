# bombadil-realin

Runs [Bombadil](https://github.com/antithesishq/bombadil) tests with real window-system mouse input instead of Chrome DevTools Protocol (CDP) input, and shows a bug that only the real input finds.

Bombadil drives Chrome over CDP and clicks with `Input.dispatchMouseEvent`. Those events go through Chrome's input pipeline: they are trusted (`isTrusted` was `true` for every event in the probe runs below), hit-tested and focus-changing. But they skip the platform layer, and in particular the caller states the click count instead of the platform counting presses. This project puts a proxy between Bombadil and Chrome that carries out Bombadil's mouse events as X server input (XTest) on the display Chrome runs on, and leaves everything else (specs, properties, traces, generators) as it is.

## How it works

```
bombadil browser test-external ──CDP──> realin proxy ──CDP──> headed Chrome on a private Xvfb
                                             │                         ▲
                                             └── XTest pointer events ─┘
```

- `src/realin/run.py` starts a private Xvfb display, a static server for `pages/`, headed Chrome in kiosk mode with remote debugging, the proxy, and `bombadil browser test-external` pointed at the proxy.
- `src/realin/proxy.py` forwards every CDP message unchanged, except `Input.dispatchMouseEvent` in `x11` mode. It moves the pointer and presses buttons through XTest, waits until a capture-phase listener it installs in the page has counted the resulting `mousemove`/`mousedown`/`mouseup`, and only then answers Bombadil. A press with `clickCount: n` is made as n presses, so the X server and Chrome count clicks themselves. The viewport offset is calibrated from one injected pointer move. Wheel and keyboard events stay on CDP.
- In `cdp` mode the proxy forwards mouse events too, so both modes run the same display, browser, proxy and spec, and differ only in the input route.
- `src/realin/report.py` summarises run folders: the actions Bombadil took, violations per property, and the click counts (`event.detail`) the page reported.

## The finding: CDP clicks never count

Bombadil 0.8.1 (and `main` at [6b5623e](https://github.com/antithesishq/bombadil/blob/6b5623ee361014d8265db71eb17f2393d8e906df/lib/bombadil-browser/src/browser/actions.rs#L243-L248)) sends `Click` as one press with `clickCount: 1` and `DoubleClick` as one press with `clickCount: 2`. Chrome uses the count it is given, so with CDP input:

- two `Click`s on the same spot 20 ms apart are two clicks with `detail: 1`, never a double click;
- a page never sees `detail: 3` (a triple click);
- a double-click arrives as `click(detail 2)` + `dblclick`, without the `click(detail 1)` a real double-click starts with.

The probe page (`pages/probe.html`, `just probe`) logs every mouse and pointer event. In 45 s runs on Chrome 156:

| Input | Click actions | DoubleClick actions | clicks by `detail` | `dblclick` |
| --- | --- | --- | --- | --- |
| CDP | 533 | 163 | 1: 693, 2: 163 | 163 |
| X11 | 471 | 132 | 1: 1197, 2: 285, 3: 64 | 285 |

With X11 input, 153 of the 285 `dblclick`s came from two separate `Click`s that landed close in time and place, and 64 clicks were triple clicks. Neither happened with CDP input.

## The demo: a bug only real input finds

`pages/rows.html` is a list where one click selects a row and a double click renames it. Its click handler dispatches on the click count and knows only 1 and 2: `byClickCount[e.detail](row)`. A real triple click throws `TypeError: byClickCount[e.detail] is not a function`. `rows.html?fixed` treats counts above 2 as a double click, as the negative control. `specs/rows.ts` clicks and double-clicks rows and checks Bombadil's `noUncaughtExceptions` plus three invariants of the list.

3-minute runs, all three side by side on one machine:

| Page | Input | Actions | Clicks by `detail` | Violations |
| --- | --- | --- | --- | --- |
| `rows.html` | CDP | 3814 Click, 1246 DoubleClick | 1: 3211, 2: 1246 | none |
| `rows.html` | X11 | 2901 Click, 977 DoubleClick | 1: 2802, 2: 1197, 3: 365 | 365 `noUncaughtExceptions` |
| `rows.html?fixed` | X11 | 2952 Click, 922 DoubleClick | 1: 2743, 2: 1185, 3: 366 | none |

Each X11 violation matches one triple click, and the fixed page met 366 triple clicks without a violation, so the failures come from the page's handler and not from the harness. The CDP run cannot find this bug however long it runs: Bombadil's actions only ever state a click count of 1 or 2.

The first violation in the X11 run, from its log: a `DoubleClick` on "Dentist" (two real presses), then 76 ms later a `Click` on "Dentist", which Chrome counted as the third click:

```
00:00.199 Double-clicking <li> (x: 200.0, y: 176.0, content: "Dentist")
00:00.275 Clicking <li> (x: 200.0, y: 176.0)
noUncaughtExceptions was violated:
  - "Uncaught TypeError: byClickCount[e.detail] is not a function ..."
```

## Running it

Needs Linux with `Xvfb` (with the XTEST extension), Google Chrome or Chromium, Python 3.13+ (tested on 3.14), Poetry, pnpm and `just`.

```bash
just setup                    # Python venv and Bombadil
just demo 60s                 # the three runs above, then the summary
just probe 45s                # the event probe through both routes
just run rows.html specs/rows.ts x11 2m --exit-on-violation
just report                   # summarise every run folder
just check                    # ruff and pyright (the pre-push gate)
```

The venv, npm packages, Chrome profiles and run folders all go under `$REALIN_ARTIFACTS` (default `.artifacts/`). To put them on another disk, set it in `.env`:

```bash
REALIN_ARTIFACTS=/path/on/other/disk/bombadil-realin
```

Each run folder holds `bombadil.log`, the Bombadil `trace.bin`, `input.jsonl` (every CDP mouse event Bombadil sent, with the screen point and how long the page took to see it in `x11` mode), `page-events.jsonl` (what the page reported) and `chrome.log`.

## Limits

- XTest injects at the X server, not at the kernel (evdev/uinput), so input-device properties such as pointer acceleration, pen pressure or touch are not covered. Mouse only: wheel and keys stay on CDP.
- Chrome runs on Xvfb with no window manager, so window focus and stacking are not exercised.
- `bombadil browser shrink` and `--reproduce` replay through whichever route the proxy is in. A replay through X11 depends on timing (click counting is time-based), so a reproduced trace may not fail again.
- The proxy installs a small listener in each page (`window.__realinSeen`) to know when an injected event has arrived, and makes one pointer move per page session for calibration.
