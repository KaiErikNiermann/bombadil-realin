---
title: Input routes
description: The three routes Bombadil's input can take, x11, wayland and cdp, and what each one needs.
---

<script lang="ts">
  import Note from '#lib/components/Note.svelte';
</script>

# Input routes

`--input` (`input` in TypeScript) chooses how Bombadil's mouse and key events reach Chrome. All three run the same harness, browser and proxy; only the route differs.

| Route | Display | Events carried out as | Needs |
| --- | --- | --- | --- |
| `x11` (default) | a private Xvfb | XTest pointer and key events | Xvfb with XTEST |
| `wayland` | a nested KWin on a virtual output | EIS (libei) device events | KWin 6.1 or later, `dbus-daemon`, libxkbcommon |
| `cdp` | a private Xvfb | Bombadil's own CDP events, forwarded unchanged | Xvfb |

## x11

Chrome runs with `--ozone-platform=x11` on a private Xvfb. The proxy connects to that display with the run's cookie and uses the XTEST extension: `fake_input` motion to the event's point, button press and release, key press and release. The X server stamps and delivers the events as it would a physical device's, and Chrome's X11 backend counts clicks from their times and positions.

XTest injects at the X server, not at the kernel, so input-device properties (pointer acceleration, pen pressure, touch) are not covered. Chrome runs with no window manager, so window focus and stacking are not exercised.

## wayland

`--input wayland` runs the same test on a nested KWin instead of Xvfb: a `dbus-daemon` of its own, `kwin_wayland --virtual` on that bus, and Chrome with `--ozone-platform=wayland` inside it. The proxy asks KWin for an EIS connection through `org.kde.KWin.EIS.RemoteDesktop.connectToEIS` on that private bus ([KWin 6.8.2 `eisbackend.cpp`](https://invent.kde.org/plasma/kwin/-/blob/f130ab33c8e6f3b9d728aade87836086ae9a8ed4/src/plugins/eis/eisbackend.cpp#L112-L141)), binds an absolute pointer with buttons and a keyboard, and sends Bombadil's mouse and key events as that emulated device's events (`crates/realin/src/eis.rs`). KWin routes them like a physical device's, and Chrome receives them as `wl_pointer` and `wl_keyboard` events. Key presses are looked up in the xkb keymap KWin sends with the keyboard.

The private bus matters twice over. A nested KWin on the session's own D-Bus registers its global shortcuts there and marks the session's shortcuts inactive when it exits; and its EIS interface would be open to every program on that bus.

KWin releases a device's held buttons and keys one second after the device stops emulating, so realin keeps its device emulating for the whole run.

<Note>

The route needs KWin. Other compositors offer EIS, where they offer it at all, only through the RemoteDesktop portal, which asks the user to allow the connection, so it cannot run unattended.

</Note>

uinput was not used for this route: a uinput device is a kernel device, so the desktop session's own compositor would pick it up and the injected input would move the real pointer. A nested KWin on a virtual output reads no input devices of its own.

## cdp

`--input cdp` forwards Bombadil's events to Chrome as they are. It is the comparison route: the same display, browser, proxy and specification as `x11`, with only the input route changed. A violation that shows up with `x11` and not with `cdp` comes from how real input differs, such as click counting or key events.

## Choosing one

- `x11` is the default and needs only Xvfb. It ran in every measurement on these pages and in CI.
- `wayland` tests Chrome's Wayland backend and a real compositor's input routing. It needs KWin, and it does not run in CI (the runner image does not include KWin).
- `cdp` is for comparison, or for a machine where only Bombadil's own input is wanted with the same run folders and reports.

For a Chrome started some other way, [the proxy alone](/docs/guide/proxy) takes the same routes with `--display` or `--eis-bus`.
