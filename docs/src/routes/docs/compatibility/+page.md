---
title: Compatibility
description: Which platforms, browsers, Bombadil versions and compositors each version of bombadil-realin works with, and what is known not to work.
---

# Compatibility

This page says what bombadil-realin 0.1.0 is built against and what it was run on. [Installation](/docs/installation#requirements) has the same versions as a checklist with install links.

## Platforms

| Platform | Status |
| --- | --- |
| Linux x64 | Built, unit-tested and run end to end in CI (Ubuntu 26.04.1 LTS) and on Arch Linux |
| Linux arm64 | Built and unit-tested on GitHub's arm64 runner when a release is made; the end-to-end demo has not run on arm64 |
| macOS, Windows | Not supported: the routes need an X server or a Wayland compositor that realin starts itself. The package declares `"os": ["linux"]` |

Bombadil 0.8.1 itself ships binaries for Linux x64, Linux arm64 and macOS arm64, so arm64 Linux is the only other platform both have.

## Bombadil

realin depends on how Bombadil talks CDP: it sits between `bombadil browser test-external` and Chrome, and rewrites `Input.dispatchMouseEvent`, `Input.dispatchKeyEvent` and `Input.insertText`. It was written and run against Bombadil 0.8.1, and the package's peer dependency is `^0.8.1`. Under semver a 0.x minor release may change anything, so Bombadil 0.9 needs a probe run and a new realin release; the repository's Dependabot configuration holds Bombadil back for that reason.

## Chrome

| Version | Where | Result |
| --- | --- | --- |
| Chrome 156.0.8078.73 | Arch Linux, `x11`, `cdp` and `wayland` routes | every measurement in these pages |
| Chrome 158.0.8127.88 | CI (Ubuntu 26.04.1 LTS), `x11` and `cdp` routes | end-to-end demo passed |

realin starts Chrome with `--ozone-platform=x11` or `--ozone-platform=wayland`, `--remote-debugging-port`, `--kiosk` and a fresh `--user-data-dir`; a Chrome or Chromium that accepts those and that Bombadil 0.8 can drive should work. Chromium was not run. The click-counting numbers depend on Chrome's double-click time (500 ms) and distance (2 px per axis), measured on Chrome 156 with `realin clicks`; rerun it after a Chrome update if a test relies on them.

A cold Chrome took from 2.7 to 34.7 s to open its debugging port on GitHub's runners, with three starting at once (one measurement on each of six runners). realin waits up to 90 s for it.

## Display servers

| Route | Needs | Run with |
| --- | --- | --- |
| `x11`, `cdp` | An X.Org Xvfb with the XTEST extension (on by default) | Xvfb 21.1.25 (Arch), 21.1.22 (Ubuntu 26.04.1) |
| `wayland` | KWin 6.1 or later, `dbus-daemon`, libxkbcommon | KWin 6.8.2, dbus 1.16.2, libxkbcommon 1.13.2 |

The `wayland` route uses KWin's `org.kde.KWin.EIS.RemoteDesktop` D-Bus interface, which KWin 6.1.0 introduced ([v6.1.0 source](https://invent.kde.org/plasma/kwin/-/blob/b9ec66615f08e2bad3928b8b207be904ab62e745/src/plugins/eis/eisbackend.cpp#L74)); KWin 6.0 does not have it. Other compositors are not supported: where they offer EIS at all, it is through the xdg-desktop-portal RemoteDesktop interface, which asks the user for permission.

The `wayland` route does not run in CI: the runner image does not include KWin, and installing it there (Ubuntu 26.04 packages KWin 6.6) has not been tried. It was run on one machine, with KWin 6.8.2.

## Node and the TypeScript API

The package needs Node 22 or later (`engines` in its `package.json`); CI runs its tests on Node 22 and 24, and it was used with Node 26. It is an ES module with type declarations, written against TypeScript 6.0 in strict mode.

## Clock changes

realin's own waits, timeouts and durations use a monotonic clock, and the wall clock only names run folders, so a clock step during a run does not cut its waits short or stretch them. Bombadil's `--time-limit` follows the wall clock, though: a step of +20 s during a 30 s run ended it after 10.5 s, and -20 s stretched it to 50.5 s.
