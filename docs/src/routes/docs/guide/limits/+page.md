---
title: Limits
description: What real input through realin does not cover, and where results need care.
---

# Limits

## Input that is not covered

- XTest injects at the X server and EIS at the compositor, not at the kernel (evdev or uinput), so input-device properties such as pointer acceleration, pen pressure or touch are not covered.
- Wheel events stay on CDP: pixel deltas have no exact mapping to X wheel buttons.
- Key events with modifiers and characters the keymap has no key for go over CDP and arrive without key events ([Keys and text](/docs/guide/keys-and-text)).
- No input method runs, so composition (`isComposing`) is not covered, and keys are pressed and released without a hold, so there is no key repeat.

## The environment

- On Xvfb Chrome runs with no window manager, so window focus and stacking are not exercised. On the `wayland` route KWin manages its one window.
- The `wayland` route needs KWin; other compositors offer EIS, where they offer it at all, only through the RemoteDesktop portal, which asks the user to allow it.
- The proxy installs a probe in each page: `window.__realinSeen` (to know when an injected event has arrived), `window.__realin` ([custom actions](/docs/guide/custom-actions)), a CDP binding `__realinBinding`, and wrappers around `navigator.sendBeacon` and `fetch` that divert posts to `/__realin/log` and pass every other call through. It makes one pointer move per page session to calibrate where the page is on the screen. A page that inspects its own globals, checks whether `fetch` is the native function, or counts every `mousemove` sees these.
- Custom actions that dispatch events themselves stay synthetic; only those that call `window.__realin` get real input. Keys cannot be asked for that way.

## Results

- `bombadil browser shrink` and `--reproduce` replay through whichever route the proxy is in. A replay through real input depends on timing, since click counting is time-based, so a reproduced trace may not fail again.
- Bombadil's `--time-limit` follows the wall clock, so a clock step during a run shortens or stretches it ([Compatibility](/docs/compatibility#clock-changes)).
