---
title: Installation
description: What bombadil-realin needs on the machine, and how to install it.
---

<script lang="ts">
  import Note from '#lib/components/Note.svelte';
</script>

# Installation

bombadil-realin is a TypeScript package with a Rust binary inside, `realin`, which starts the display, the browser and the proxy. It runs on Linux only, on x64 and arm64. The machine needs a virtual X server, Chrome, Node and Bombadil; the `wayland` input route needs KWin as well.

<Note tone="warn">

The package is not on the npm registry yet. Until it is, build it from source as described [below](#building-from-source).

</Note>

## Requirements

Each row names what this version of bombadil-realin (0.1.0) needs, the versions it was run with, and where to get it. "Run with" means the end-to-end demo passed on that version; other versions may work but were not run.

| Tool | Needed for | Required | Run with |
| --- | --- | --- | --- |
| Linux, x64 or arm64 | everything | the kernel and glibc of any current distribution | Arch Linux (x64), Ubuntu 26.04.1 LTS (x64, in CI) |
| [Node.js](https://nodejs.org/en/download) | the package and its `realin` command | 22 or later | 24.22.3 (CI), 26.12.1 |
| [Bombadil](https://github.com/antithesishq/bombadil) (`@antithesishq/bombadil`) | the tests themselves | 0.8.x, a peer dependency | 0.8.1 |
| [Google Chrome](https://www.google.com/chrome/) or Chromium | the browser under test | a version Bombadil 0.8 supports | Chrome 156.0.8078.73, Chrome 158.0.8127.88 (CI) |
| Xvfb with the XTEST extension | the `x11` and `cdp` routes | any X.Org Xvfb | 21.1.25, 21.1.22 (CI) |
| KWin (`kwin_wayland`) | the `wayland` route | 6.1 or later | 6.8.2 |
| `dbus-daemon` | the `wayland` route | any | 1.16.2 |
| libxkbcommon | the `wayland` route (the keymap) | any 1.x | 1.13.2 |

KWin's EIS interface, which the `wayland` route connects to, first appeared in KWin 6.1.0 ([`eisbackend.cpp` at v6.1.0](https://invent.kde.org/plasma/kwin/-/blob/b9ec66615f08e2bad3928b8b207be904ab62e745/src/plugins/eis/eisbackend.cpp#L74)); 6.0 does not have it. The route was only run on 6.8.2.

### Installing the system packages

Xvfb, KWin, dbus and libxkbcommon come from the distribution's package manager.

On Arch Linux:

```bash
sudo pacman -S xorg-server-xvfb            # x11 and cdp routes
sudo pacman -S kwin dbus libxkbcommon      # wayland route
```

On Debian and Ubuntu:

```bash
sudo apt install xvfb                                # x11 and cdp routes
sudo apt install kwin-wayland dbus libxkbcommon0     # wayland route
```

On Fedora:

```bash
sudo dnf install xorg-x11-server-Xvfb                # x11 and cdp routes
sudo dnf install kwin dbus-daemon libxkbcommon       # wayland route
```

Chrome comes from [google.com/chrome](https://www.google.com/chrome/), which offers `.deb` and `.rpm` packages, or from the distribution as Chromium (`pacman -S chromium`, `apt install chromium`). realin looks for `google-chrome-stable`, `google-chrome`, `chromium` and `chromium-browser` on `PATH`, in that order; set `REALIN_CHROME` to use another binary.

Node comes from [nodejs.org](https://nodejs.org/en/download), a version manager such as `fnm` or `nvm`, or the distribution. pnpm is installed with `corepack enable pnpm` or as described on [pnpm.io](https://pnpm.io/installation).

## Installing the package

Once the package is published, it installs next to Bombadil as a development dependency:

```bash
pnpm add -D bombadil-realin @antithesishq/bombadil
```

npm (`npm install -D`) and yarn (`yarn add -D`) work the same way. The package ships the `realin` binary for the machine's architecture and installs the `realin` command; Bombadil is found in the project's own `node_modules`.

## Building from source

Building needs, besides the requirements above, [Rust](https://www.rust-lang.org/tools/install) 1.94 or later (CI builds with the current stable release), [pnpm](https://pnpm.io/installation) 10 and [just](https://just.systems/man/en/packages.html):

```bash
git clone https://github.com/KaiErikNiermann/bombadil-realin
cd bombadil-realin
just setup    # the npm dependencies, Bombadil included
just build    # the realin binary, linked into the package, and the package
```

`just build` links the binary into `packages/bombadil-realin/binaries/`. A project can then depend on the package by path:

```bash
pnpm add -D ../bombadil-realin/packages/bombadil-realin @antithesishq/bombadil
```

## Checking the setup

`realin doctor` finds each program a route needs, reads its version, compares it with the table above, and then starts each route's display, Chrome and input backend for a moment, as a run would:

```bash
pnpm exec realin doctor                 # all three routes
pnpm exec realin doctor --input x11     # one route
pnpm exec realin doctor --no-live       # only look for the programs
```

It ends with one line per route, `ready` or `not ready` with the checks that failed, and exits 1 when a route is not ready ([`realin doctor`](/docs/guide/command-line#realin-doctor)).

The [Quickstart](/docs/quickstart) runs a first test; [Compatibility](/docs/compatibility) lists what each route depends on and what is known not to work.
