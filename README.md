# bombadil-realin

Runs [Bombadil](https://github.com/antithesishq/bombadil) tests with real window-system mouse input instead of Chrome DevTools Protocol (CDP) input, and shows a bug that only the real input finds.

Bombadil drives Chrome over CDP and clicks with `Input.dispatchMouseEvent`. Those events are trusted (`isTrusted` was `true` for every event in the probe runs), hit-tested and focus-changing, but the caller states each click's count instead of the platform counting presses. This project puts a proxy between Bombadil and Chrome that carries out Bombadil's mouse events as X server input (XTest) on the display Chrome runs on, and leaves everything else (specs, properties, traces, generators) as it is.

## Layout

| Path | What |
| --- | --- |
| `crates/realin` | Rust library and the `realin` binary: the CDP proxy, the XTest pointer, the harness (Xvfb, headed Chrome, a page server, Bombadil) and run summaries |
| `packages/bombadil-realin` | The npm package: a TypeScript API (`run`, `startProxy`, `report`) and the `realin` command, shipping the binary as Bombadil's package ships its own. Its [README](packages/bombadil-realin/README.md) documents the API |
| `examples/` | The probe and demo pages and their Bombadil specs |

## How it works

```
bombadil browser test-external ──CDP──> realin proxy ──CDP──> headed Chrome on a private Xvfb
                                             │                         ▲
                                             └── XTest pointer events ─┘
```

- The proxy forwards every CDP message unchanged, except `Input.dispatchMouseEvent` in `x11` mode. It moves the pointer and presses buttons through XTest, waits until a capture-phase listener it installs in the page has counted the resulting `mousemove`/`mousedown`/`mouseup`, and only then answers Bombadil. Wheel and keyboard events stay on CDP.
- A press with `clickCount: n` is made as n presses (`crates/realin/src/translate.rs`), so the X server and Chrome count clicks themselves.
- In `cdp` mode the proxy forwards mouse events too, so both modes run the same display, browser, proxy and spec and differ only in the input route.
- The proxy listens on loopback only and refuses a non-local `Host` or any `Origin` header, the checks Chrome's own debugging port makes and a proxy would otherwise bypass.
- Each run's Xvfb takes a random `MIT-MAGIC-COOKIE-1` from an owner-only `xauthority` file in the run folder, so other local users cannot read its screen or inject input; Chrome and the XTest pointer present the cookie.
- Bombadil's binary is looked up only in the current project's `node_modules` (up to the first folder with a `package.json`; outside a project, only on `PATH`). It is refused when it, or a folder on its real path, is owned by another user or writable by group or others, down to the first folder only its owner can enter.

## The finding: CDP clicks never count

Bombadil 0.8.1 (and `main` at [6b5623e](https://github.com/antithesishq/bombadil/blob/6b5623ee361014d8265db71eb17f2393d8e906df/lib/bombadil-browser/src/browser/actions.rs#L243-L248)) sends `Click` as one press with `clickCount: 1` and `DoubleClick` as one press with `clickCount: 2`. Chrome uses the count it is given, so with CDP input:

- two `Click`s on the same spot 20 ms apart are two clicks with `detail: 1`, never a double click;
- a page never sees `detail: 3`, a triple click;
- a double-click arrives as `click(detail 2)` + `dblclick`, without the `click(detail 1)` a real double-click starts with.

The probe page (`examples/pages/probe.html`, `just probe`) logs every mouse and pointer event. In 45 s runs on Chrome 156:

| Input | Click actions | DoubleClick actions | Drags | clicks by `detail` | `dblclick` |
| --- | --- | --- | --- | --- | --- |
| CDP | 518 | 174 | 170 | 1: 687, 2: 174 | 174 |
| X11 | 421 | 120 | 126 | 1: 555, 2: 178, 3: 49 | 178 |

With X11 input, 58 of the 178 `dblclick`s came from two separate `Click`s that landed close in time and place, and 49 clicks were triple clicks. Neither happened with CDP input.

## The demo: a bug only real input finds

`examples/pages/rows.html` is a list where one click selects a row and a double click renames it. Its click handler dispatches on the click count and knows only 1 and 2 (`byClickCount[e.detail](row)`), so a real triple click throws a `TypeError`. `rows.html?fixed` treats counts above 2 as a double click, as the negative control. `examples/specs/rows.ts` clicks and double-clicks rows and checks Bombadil's `noUncaughtExceptions` plus three invariants of the list.

3-minute runs, the three side by side on one machine (`just demo 3m` runs them one after another):

| Page | Input | Actions | Clicks by `detail` | Violations |
| --- | --- | --- | --- | --- |
| `rows.html` | CDP | 4572 Click, 1638 DoubleClick | 1: 3796, 2: 1638 | none |
| `rows.html` | X11 | 3345 Click, 1134 DoubleClick | 1: 3239, 2: 1393, 3: 421 | 421 `noUncaughtExceptions` |
| `rows.html?fixed` | X11 | 3373 Click, 1113 DoubleClick | 1: 3213, 2: 1384, 3: 439 | none |

Each X11 violation matches one triple click, and the fixed page met 439 triple clicks without a violation, so the failures come from the page's handler and not from the harness. The CDP run cannot find this bug however long it runs: Bombadil's actions only ever state a click count of 1 or 2.

The first violation in the X11 run: a `Click` on "Taxes", then 78 ms later a `DoubleClick` on "Taxes", whose two real presses Chrome counted as the second and third click:

```
00:00.532 Clicking <li> (x: 200.0, y: 120.0, content: "Taxes")
00:00.583 Waiting
00:00.610 Double-clicking <li> (x: 200.0, y: 120.0, content: "Taxes")
noUncaughtExceptions was violated:
  - "Uncaught TypeError: byClickCount[...] is not a function ..."
```

## Running it

Needs Linux with `Xvfb` (with the XTEST extension), Google Chrome or Chromium, Rust 1.94+, Node (tested on 26), pnpm and `just`. The Rust tests also need libfaketime.

```bash
just setup                  # npm dependencies, including Bombadil
just build                  # the realin binary and the npm package
just demo 60s               # the three demo runs, then a summary
just probe 45s              # the event probe through both routes
just run rows.html examples/specs/rows.ts x11 2m --exit-on-violation
just report                 # summarise every run folder
```

Cargo's target folder, the npm package store and run folders go under `$REALIN_ARTIFACTS` (default `.artifacts/`) and `$CARGO_TARGET_DIR`; set both in `.env` to put them on another disk. Each run folder holds `bombadil.log`, the Bombadil `trace.bin`, `input.jsonl` (every CDP mouse event Bombadil sent, with the screen point and how long the page took to see it in `x11` mode), `page-events.jsonl` (what pages posted to `/__realin/log`), `chrome.log`, `xauthority` (the display's cookie) and `run.json` (the outcome and summary). `realin` refuses a run folder that already holds a run, since the event logs are appended to.

## Development

- Rust: rustfmt, clippy with `pedantic` and `-D warnings`, unit tests (`just check-rust`).
- Clock steps: the timing tests also run under a stepping wall clock (`crates/realin/src/stepped_clock.rs`). The fixture runs the test again in a child process with [libfaketime](https://github.com/wolfcw/libfaketime) preloaded, and moves its wall clock an hour per 250 ms, once only back and once only ahead, leaving the monotonic clock alone. These tests need libfaketime installed (`pacman -S libfaketime`, `apt install libfaketime`; `REALIN_LIBFAKETIME` names another copy) and fail without it. Bombadil's binary is statically linked, so libfaketime cannot reach it; `just clock-step` steps the real system clock instead (needs sudo).
- TypeScript: strict `tsconfig` (`noUncheckedIndexedAccess`, `exactOptionalPropertyTypes`, `noImplicitOverride`), ESLint with typescript-eslint's strict type-checked rules, sonarjs, unicorn and security, vitest (`just check-ts`, `just test-ts`). The example specs are type-checked against Bombadil's own types.
- `just check` runs all of the above and is the pre-push gate (`scripts/checks.sh`).
- `just test-e2e` runs the demo through both input routes in a browser (about 25 s) and checks that only X11 input fails, and that the fixed page meets triple clicks without failing.

## Limits

- XTest injects at the X server, not at the kernel (evdev/uinput), so input-device properties such as pointer acceleration, pen pressure or touch are not covered. Mouse only: wheel and keys stay on CDP.
- Chrome runs on Xvfb with no window manager, so window focus and stacking are not exercised.
- `bombadil browser shrink` and `--reproduce` replay through whichever route the proxy is in. A replay through X11 depends on timing (click counting is time-based), so a reproduced trace may not fail again.
- realin's own waits, timeouts and durations use a monotonic clock, and the wall clock only names run folders. Bombadil's `--time-limit` follows the wall clock, though: a clock step of +20 s during a 30 s run ended it after 10.5 s, and -20 s stretched it to 50.5 s (`just clock-step 20 30 hold`). Alternating ±5 s steps once a second changed nothing visible.
- The proxy installs a small listener in each page (`window.__realinSeen`) to know when an injected event has arrived, and makes one pointer move per page session for calibration.
- The npm package is not published; `just build` links the binary into `packages/bombadil-realin/binaries/` for local use.
