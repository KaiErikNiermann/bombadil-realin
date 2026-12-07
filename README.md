# bombadil-realin

Runs [Bombadil](https://github.com/antithesishq/bombadil) browser tests with real window-system input, through an X server or a Wayland compositor, instead of Chrome DevTools Protocol (CDP) input. Specifications, properties and traces stay as they are.

Documentation: **[kaierikniermann.github.io/bombadil-realin](https://kaierikniermann.github.io/bombadil-realin/)**

## Why

Bombadil clicks over CDP and states every click's count itself (`Click` is always count 1, `DoubleClick` count 2), and it types with `Input.insertText`, which gives the page no key events. A page under test never sees the click counting a real mouse gets from the platform (no double click from two quick clicks, no triple click) and never sees typing as key presses. bombadil-realin runs Bombadil against headed Chrome on a private display, through a CDP proxy that carries out Bombadil's mouse and key events as XTest or EIS (libei) input, so the window system and Chrome count clicks and turn key presses into text themselves.

The repository's demo is a list page whose click handler fails on a triple click. In 3-minute runs, CDP input found nothing; X11 input found 411 violations, one per triple click, and the fixed page met 383 triple clicks without one. [What real input finds](https://kaierikniermann.github.io/bombadil-realin/docs/guide/findings) has the measurements.

## Install

Linux (x64 or arm64) with Xvfb and Chrome or Chromium, Node 22 or later, and Bombadil 0.8; the `wayland` route also needs KWin 6.1 or later. [Installation](https://kaierikniermann.github.io/bombadil-realin/docs/installation) lists versions and install commands per distribution.

The package is not on npm yet. Build it from source with Rust 1.94 or later, pnpm and [just](https://just.systems/):

```bash
just setup    # npm dependencies, Bombadil included
just build    # the realin binary and the npm package
```

## Quickstart

```bash
realin run http://localhost:5173/ tests/app.bombadil.ts --input x11 --time-limit 2m
realin report realin-runs/*
```

```ts
import { run } from "bombadil-realin";

const outcome = await run({ url: "http://localhost:5173/", spec: "tests/app.bombadil.ts", input: "x11", timeLimit: "2m" });
console.log(outcome.exitCode, outcome.summary.violations);
```

`--input` takes `x11` (XTest on a private Xvfb, the default), `wayland` (EIS on a nested KWin) or `cdp` (Bombadil's own input, for comparison).

## Documentation

- [How it works](https://kaierikniermann.github.io/bombadil-realin/docs/guide/how-it-works) and [Input routes](https://kaierikniermann.github.io/bombadil-realin/docs/guide/input-routes)
- [Keys and text](https://kaierikniermann.github.io/bombadil-realin/docs/guide/keys-and-text)
- [What real input costs](https://kaierikniermann.github.io/bombadil-realin/docs/guide/overhead): action times, start-up and CPU next to CDP input
- [Run folders and reports](https://kaierikniermann.github.io/bombadil-realin/docs/guide/run-folders)
- [Compatibility](https://kaierikniermann.github.io/bombadil-realin/docs/compatibility) and [Limits](https://kaierikniermann.github.io/bombadil-realin/docs/guide/limits)
- [Command line](https://kaierikniermann.github.io/bombadil-realin/docs/guide/command-line) and [API reference](https://kaierikniermann.github.io/bombadil-realin/api)
- [Development](https://kaierikniermann.github.io/bombadil-realin/docs/guide/contributing): layout, checks, CI, releases

## License

MIT
