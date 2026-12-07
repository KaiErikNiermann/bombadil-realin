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

- The proxy forwards every CDP message unchanged, except input in `x11` mode: `Input.dispatchMouseEvent`, `Input.dispatchKeyEvent` and `Input.insertText`. It moves the pointer, presses buttons and presses keys through XTest, waits until a capture-phase listener it installs in the page has counted the resulting `mousemove`/`mousedown`/`mouseup`/`keydown`/`keyup`, and only then answers Bombadil. Wheel events stay on CDP.
- Keys (`crates/realin/src/keys.rs`): a key event's Windows virtual key code is looked up in the X server's keymap, and its key down and key up become an X key press and release; the `char` event that follows a key down is answered without doing anything, since the key press already typed the character. `insertText` (Bombadil's `TypeText`) is typed character by character, with Shift held for characters the keymap has only on the shifted level. Characters the keymap has no key for (`é` and `€` on Xvfb's default US map) and key events with modifiers stay on CDP.
- A press with `clickCount: n` is made as n presses (`crates/realin/src/translate.rs`), so the X server and Chrome count clicks themselves.
- Presses are kept at least 2 ms apart. The X server stamps events in whole milliseconds, and Chrome gives a press with the same timestamp as the press before it that press's count, wherever it lands (Chromium 156 `ui/events/event.cc`, `MouseEvent::GetRepeatCount`). Before this, the presses of a `clickCount: 2` sometimes shared a millisecond: in one 45 s probe run, 10 of 108 quick same-point press pairs made no double click; with the gap, 0 of 149.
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
| CDP | 521 | 166 | 164 | 1: 684, 2: 166 | 166 |
| X11 | 459 | 132 | 105 | 1: 598, 2: 184, 3: 45 | 184 |

With X11 input there were 52 more `dblclick`s than DoubleClick actions: presses of separate actions (a Click, then a Click or a DoubleClick) that landed close in time and place. 45 clicks were triple clicks. Neither happened with CDP input.

When Chrome counts a press as a repeat, measured with `just clicks` (XTest press pairs at set gaps and offsets on Xvfb, 3 of each, Chrome 156): the second press continued the count up to a gap of 500 ms (6 of 6 at 500 ms, 0 of 3 at 501 ms) and up to 2 px from the first press on each axis (counted at 2 px, not at 3 px). This is what Chromium's source says: `kDoubleClickTimeMs = 500` compared with `<=` (`ui/events/event_constants.h`), and `kDoubleClickWidth`/`Height = 4` halved (`ui/events/event.cc`, `IsRepeatedClickEvent`), with the times taken from the X server's event times (`ui/events/x/events_x_utils.cc`). After a triple click the count starts again at 1, since the triple-click flag is part of the flags compared. Bombadil clicks the centre of an element, so its repeated presses land on exactly the same point, and any two within 500 ms count.

## Keys and text

The key probe (`examples/pages/keys.html`, `just probe-keys`) logs every `keydown`, `keypress`, `keyup`, `beforeinput` and `input` a text field gets. In one 40 s run per route, every event was trusted and the proxy saw the page receive every injected key:

| Input | `keydown` | Shift `keydown` | `input` | `insertText` data |
| --- | --- | --- | --- | --- |
| CDP | 801 | 0 | 1142 | 1 character: 639, 2-5 characters: 297, empty: 42 |
| X11 | 2158 | 274 | 1700 | 1 character: 1539, 2: 47 (characters with no key, inserted over CDP) |

Over CDP, `TypeText` reaches the page as `beforeinput` and `input` with the whole string and no key events at all, so a page that listens for keys (shortcuts, typeahead, a key-driven editor) never sees typing. Through X11 each character is a key press with its own `keydown`/`keyup`, capitals come with a Shift press, and a line break is an Enter key press: in a single-line `<input>` it types nothing, as for a person, while CDP's `insertText` handed the page the line break (21 of them in this run) for value sanitising to remove.

## The Wayland route

`--input wayland` runs the same test on a nested KWin instead of Xvfb: a `dbus-daemon` of its own, `kwin_wayland --virtual` on that bus, and Chrome with `--ozone-platform=wayland` inside it. The proxy asks KWin for an EIS (libei) connection through `org.kde.KWin.EIS.RemoteDesktop.connectToEIS` on that private bus (KWin 6.8.2 `src/plugins/eis/eisbackend.cpp`), binds an absolute pointer with buttons and a keyboard, and sends Bombadil's mouse and key events as that emulated device's events (`crates/realin/src/eis.rs`). KWin routes them like a physical device's, and Chrome receives them as `wl_pointer` and `wl_keyboard` events. Key presses are looked up in the xkb keymap KWin sends with the keyboard.

The private bus matters twice over: a nested KWin on the desktop session's own D-Bus registers its global shortcuts there and marks the session's shortcuts inactive when it exits, and its EIS interface would be open to every program on that bus.

In one run per page on this route (Chrome 156, KWin 6.8.2):

| Page | Time | Actions | Clicks by `detail` | Result |
| --- | --- | --- | --- | --- |
| `probe.html` | 30 s | 198 Click, 67 DoubleClick, 77 drags | 1: 276, 2: 100, 3: 32 | 0 undelivered, p99 delivery 20 ms |
| `rows.html` | 60 s | 886 Click, 298 DoubleClick | 1: 837, 2: 376, 3: 110 | 110 `noUncaughtExceptions`, one per triple click |
| `keys.html` | 40 s | keys and text | 1300 `keydown` (120 Shift) | 0 undelivered, all trusted |

uinput was not used: a uinput device is a kernel device, so the compositor of the desktop session would pick it up and the injected input would move the real pointer. A nested KWin on a virtual output reads no input devices of its own.

## The demo: a bug only real input finds

`examples/pages/rows.html` is a list where one click selects a row and a double click renames it. Its click handler dispatches on the click count and knows only 1 and 2 (`byClickCount[e.detail](row)`), so a real triple click throws a `TypeError`. `rows.html?fixed` treats counts above 2 as a double click, as the negative control. `examples/specs/rows.ts` clicks and double-clicks rows and checks Bombadil's `noUncaughtExceptions` plus three invariants of the list.

3-minute runs, the three side by side on one machine (`just demo 3m` runs them one after another):

| Page | Input | Actions | Clicks by `detail` | Violations |
| --- | --- | --- | --- | --- |
| `rows.html` | CDP | 4021 Click, 1377 DoubleClick | 1: 3382, 2: 1377 | none |
| `rows.html` | X11 | 3066 Click, 1046 DoubleClick | 1: 2895, 2: 1313, 3: 411 | 411 `noUncaughtExceptions` |
| `rows.html?fixed` | X11 | 3031 Click, 982 DoubleClick | 1: 2865, 2: 1219, 3: 383 | none |

Each X11 violation matches one triple click, and the fixed page met 383 triple clicks without a violation, so the failures come from the page's handler and not from the harness. The CDP run cannot find this bug however long it runs: Bombadil's actions only ever state a click count of 1 or 2.

The first violation in the X11 run: a `Click` on "Taxes", then 78 ms later a `DoubleClick` on "Taxes", whose two real presses Chrome counted as the second and third click:

```
00:00.532 Clicking <li> (x: 200.0, y: 120.0, content: "Taxes")
00:00.583 Waiting
00:00.610 Double-clicking <li> (x: 200.0, y: 120.0, content: "Taxes")
noUncaughtExceptions was violated:
  - "Uncaught TypeError: byClickCount[...] is not a function ..."
```

## Running it

Needs Linux with `Xvfb` (with the XTEST extension), Google Chrome or Chromium, Rust 1.94+, Node (tested on 26), pnpm and `just`. The Rust tests also need libfaketime. The `wayland` route also needs KWin 6.1 or later (`kwin_wayland`; tested with 6.8.2), `dbus-daemon` and libxkbcommon.

```bash
just setup                  # npm dependencies, including Bombadil
just build                  # the realin binary and the npm package
just demo 60s               # the three demo runs, then a summary
just probe 45s              # the event probe through both routes
just probe-keys 45s         # the key and text probe through both routes
just run rows.html examples/specs/rows.ts x11 2m --exit-on-violation
just run rows.html examples/specs/rows.ts wayland 2m   # the same through a nested KWin
just report                 # summarise every run folder
```

Cargo's target folder, the npm package store and run folders go under `$REALIN_ARTIFACTS` (default `.artifacts/`) and `$CARGO_TARGET_DIR`; set both in `.env` to put them on another disk. Each run folder holds `bombadil.log`, the Bombadil `trace.bin`, `input.jsonl` (every CDP mouse, key and text event Bombadil sent, with how it was carried out and how long the page took to see it in `x11` mode), `page-events.jsonl` (what pages posted to `/__realin/log`), `chrome.log`, `xauthority` (the display's cookie) and `run.json` (the outcome and summary). `realin` refuses a run folder that already holds a run, since the event logs are appended to.

## Development

- Rust: rustfmt, clippy with `pedantic` and `-D warnings`, unit tests (`just check-rust`).
- Clock steps: the timing tests also run under a stepping wall clock (`crates/realin/src/stepped_clock.rs`). The fixture runs the test again in a child process with [libfaketime](https://github.com/wolfcw/libfaketime) preloaded, and moves its wall clock an hour per 250 ms, once only back and once only ahead, leaving the monotonic clock alone. These tests need libfaketime installed (`pacman -S libfaketime`, `apt install libfaketime`; `REALIN_LIBFAKETIME` names another copy) and fail without it. Bombadil's binary is statically linked, so libfaketime cannot reach it; `just clock-step` steps the real system clock instead (needs sudo).
- TypeScript: strict `tsconfig` (`noUncheckedIndexedAccess`, `exactOptionalPropertyTypes`, `noImplicitOverride`), ESLint with typescript-eslint's strict type-checked rules, sonarjs, unicorn and security, vitest (`just check-ts`, `just test-ts`). The example specs are type-checked against Bombadil's own types.
- `just check` runs all of the above and is the pre-push gate (`scripts/checks.sh`).
- `just test-e2e` runs the demo through both input routes in a browser (about 25 s) and checks that only X11 input fails, and that the fixed page meets triple clicks without failing.
- CI (`.github/workflows/ci.yml`) runs the same gate split by area: formatting, ESLint, the semgrep rules and copy detection on every change, and the Rust job, the TypeScript job and the e2e demo (cdp and x11 on Xvfb) only when their inputs changed. The `wayland` route is not run in CI: the runner image has no KWin 6.1.
- Releases: `just release patch` bumps, checks, tags and pushes; `just gh-release NOTES.md` publishes the GitHub release; `release.yml` then attaches `realin-linux-x64` and `realin-linux-arm64` to it, and `just watch-release` waits for both.

## Limits

- XTest injects at the X server, not at the kernel (evdev/uinput), so input-device properties such as pointer acceleration, pen pressure or touch are not covered. Wheel events stay on CDP, and so do key events with modifiers and characters the keymap lacks. No input method runs, so composition (`isComposing`) is not covered, and keys are pressed and released without a hold, so there is no key repeat.
- On Xvfb Chrome runs with no window manager, so window focus and stacking are not exercised; on the `wayland` route KWin manages its one window.
- The `wayland` route needs KWin: other compositors offer EIS only through the RemoteDesktop portal, which asks the user to allow it.
- `bombadil browser shrink` and `--reproduce` replay through whichever route the proxy is in. A replay through X11 depends on timing (click counting is time-based), so a reproduced trace may not fail again.
- realin's own waits, timeouts and durations use a monotonic clock, and the wall clock only names run folders. Bombadil's `--time-limit` follows the wall clock, though: a clock step of +20 s during a 30 s run ended it after 10.5 s, and -20 s stretched it to 50.5 s (`just clock-step 20 30 hold`). Alternating ±5 s steps once a second changed nothing visible.
- The proxy installs a small listener in each page (`window.__realinSeen`) to know when an injected event has arrived, and makes one pointer move per page session for calibration.
- The npm package is not published; `just build` links the binary into `packages/bombadil-realin/binaries/` for local use.
