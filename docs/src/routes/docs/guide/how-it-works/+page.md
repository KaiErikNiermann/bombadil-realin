---
title: How it works
description: Why CDP input misses what real input does, and how the proxy carries Bombadil's events out on a real display.
---

# How it works

## What CDP input leaves out

Bombadil drives Chrome over the Chrome DevTools Protocol (CDP) and clicks with `Input.dispatchMouseEvent`. Those events are trusted (`isTrusted` was `true` for every event in the probe runs), hit-tested and focus-changing, but the caller states each click's count instead of the platform counting presses. Bombadil 0.8.1 (and `main` at [6b5623e](https://github.com/antithesishq/bombadil/blob/6b5623ee361014d8265db71eb17f2393d8e906df/lib/bombadil-browser/src/browser/actions.rs#L243-L248)) sends `Click` as one press with `clickCount: 1` and `DoubleClick` as one press with `clickCount: 2`. Chrome uses the count it is given, so with CDP input:

- two `Click`s on the same spot 20 ms apart are two clicks with `detail: 1`, never a double click;
- a page never sees `detail: 3`, a triple click;
- a double click arrives as `click(detail 2)` and `dblclick`, without the `click(detail 1)` a real double click starts with.

Typing has the same gap: Bombadil's `TypeText` is `Input.insertText`, which reaches the page as `beforeinput` and `input` with the whole string and no key events at all.

## The proxy

bombadil-realin puts a proxy between Bombadil and Chrome. Bombadil runs as `bombadil browser test-external` against the proxy's address, and the proxy forwards every CDP message to Chrome unchanged except input:

```mermaid
flowchart TD
  B["Bombadil<br/>browser test-external"] -->|CDP| P["realin proxy"]
  P -->|"CDP, except input"| C["headed Chrome"]
  P -->|"XTest or EIS"| D["X server or<br/>Wayland compositor"]
  D -->|"real input events"| C
```

For `Input.dispatchMouseEvent`, `Input.dispatchKeyEvent` and `Input.insertText`, the proxy moves the pointer, presses buttons and presses keys on the display Chrome runs on, through XTest on an X server or through EIS on a Wayland compositor (see [Input routes](/docs/guide/input-routes)). It then waits until a capture-phase listener it installs in the page has counted the resulting `mousemove`, `mousedown`, `mouseup`, `keydown` or `keyup`, and only then answers Bombadil. Wheel events stay on CDP.

Specifications, properties, generators and traces stay as they are: Bombadil does not know its input took another route.

## Click counts

A press with `clickCount: n` is made as n presses (`crates/realin/src/translate.rs`), so the window system and Chrome count clicks themselves. A `DoubleClick` becomes two quick presses, and a `Click` that follows another on the same point within Chrome's double-click time continues its count, as it would for a person.

Presses are kept at least 2 ms apart. The X server stamps events in whole milliseconds, and Chrome gives a press with the same timestamp as the press before it that press's count, wherever it lands (Chromium 156 `ui/events/event.cc`, `MouseEvent::GetRepeatCount`). Before the gap, the presses of a `clickCount: 2` sometimes shared a millisecond: in one 45 s probe run, 10 of 108 quick same-point press pairs made no double click; with the gap, 0 of 149.

## The harness

`realin run` (and `run()` in TypeScript) puts the pieces together for one test:

1. A private display: Xvfb with a random `MIT-MAGIC-COOKIE-1` for the `x11` and `cdp` routes, or a nested `kwin_wayland --virtual` on a `dbus-daemon` of its own for `wayland`.
2. Headed Chrome on it, in kiosk mode, with a fresh profile in the run folder.
3. Optionally a page server for a folder (`--serve`), with a sink at `/__realin/log` that pages can post their own events to.
4. The proxy in front of Chrome's debugging port.
5. Bombadil, run against the proxy until its time limit or the first violation.

Everything is stopped when Bombadil exits, and the run folder keeps the logs, the trace and a summary ([Run folders and reports](/docs/guide/run-folders)). In `cdp` mode the proxy forwards mouse events too, so the two modes run the same display, browser, proxy and specification and differ only in the input route.

## Safety

- The proxy listens on loopback only and refuses a request with a non-local `Host` or any `Origin` header, the checks Chrome's own debugging port makes and a proxy would otherwise bypass.
- Each run's Xvfb accepts only the cookie in an owner-only `xauthority` file in the run folder, so other local users cannot read its screen or inject input; Chrome and the XTest connection present the cookie.
- The nested KWin runs on its own D-Bus daemon, so its EIS interface is not open to other programs on the session bus.
- Bombadil's binary is looked up only in the current project's `node_modules` (up to the first folder with a `package.json`; outside a project, only on `PATH`). It is refused when it, or a folder on its real path, is owned by another user or writable by group or others, down to the first folder only its owner can enter.
