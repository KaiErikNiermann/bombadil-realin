# bombadil-realin

Run [Bombadil](https://github.com/antithesishq/bombadil) browser tests with real X11 or Wayland input instead of Chrome DevTools Protocol (CDP) input.

Bombadil clicks and types over CDP and states every click's count itself, so a page under test never sees the click counting a real mouse gets (no double click from two quick clicks, no triple click) and never sees typing as key presses. This package runs Bombadil against headed Chrome on a private display, through a CDP proxy that carries out Bombadil's mouse and key events as XTest or EIS input. Specs, properties and traces stay as they are.

Linux only (x64 and arm64), with Xvfb and Chrome or Chromium, Node 22 or later and Bombadil 0.8 as a peer dependency; the `wayland` route also needs KWin 6.1 or later. Documentation: https://kaierikniermann.github.io/bombadil-realin/

```bash
pnpm add -D bombadil-realin @antithesishq/bombadil
```

```ts
import { run } from "bombadil-realin";

const outcome = await run({ url: "http://localhost:5173/", spec: "tests/app.bombadil.ts", input: "x11", timeLimit: "3m" });
console.log(outcome.exitCode);           // Bombadil's: 0 when no property was violated
console.log(outcome.summary.violations); // violation reports per property
```

The package also installs the `realin` command (`realin run`, `realin proxy`, `realin report`, `realin clicks`) and exports `startProxy` for a Chrome you started yourself. See the [quickstart](https://kaierikniermann.github.io/bombadil-realin/docs/quickstart), the [command line](https://kaierikniermann.github.io/bombadil-realin/docs/guide/command-line) and the [API reference](https://kaierikniermann.github.io/bombadil-realin/api).
