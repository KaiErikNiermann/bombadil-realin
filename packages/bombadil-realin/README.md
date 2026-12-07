# bombadil-realin

Run [Bombadil](https://github.com/antithesishq/bombadil) tests with real X11 pointer input instead of Chrome DevTools Protocol (CDP) input.

Bombadil clicks and types over CDP and states every click's count itself (`Click` is always count 1, `DoubleClick` count 2), so a page under test never sees the click counting a real mouse gets from the platform: no double click from two quick clicks, no triple click. This package runs Bombadil against headed Chrome on a private Xvfb display, through a CDP proxy that carries out Bombadil's mouse and key events as XTest events, so the X server and Chrome count clicks and turn key presses into text themselves. Specs, properties and traces stay as they are.

Linux only (x64 and arm64), with `Xvfb` (with the XTEST extension) and Chrome or Chromium installed. Bombadil is a peer dependency.

```bash
pnpm add -D bombadil-realin @antithesishq/bombadil
```

## Run a test

```ts
import { run } from "bombadil-realin";

const outcome = await run({
  url: "http://localhost:5173/",   // or a path under `serve`
  spec: "tests/app.bombadil.ts",
  input: "x11",                   // or "cdp", the same harness with Bombadil's own input
  timeLimit: "3m",
  runsDir: "realin-runs",
  onOutput: (line) => console.log(line),
});

console.log(outcome.exitCode);           // Bombadil's: 0 when no property was violated
console.log(outcome.summary.violations); // { noUncaughtExceptions: 365 }
console.log(outcome.runDir);             // trace.bin, bombadil.log, input.jsonl, ...
```

`run` resolves whatever Bombadil found, and rejects with a `RealinError` (with `exitCode` and the tail of `stderr`) when the harness could not run the test, for example for a value it refused.

| Option | Default | Meaning |
| --- | --- | --- |
| `url` | required | Start URL; with `serve`, a path under the served folder |
| `spec` | required | Bombadil specification file |
| `input` | `"x11"` | `"x11"` (XTest on Xvfb), `"wayland"` (EIS on a nested KWin 6.1+) or `"cdp"` (unchanged) |
| `timeLimit` | `"60s"` | Bombadil `--time-limit` |
| `serve` | none | Folder to serve over HTTP; pages may `POST` JSON lines to `/__realin/log` |
| `runsDir`, `name` | `realin-runs`, time, random suffix, page and input | Where the run folder goes |
| `width`, `height` | 1024, 768 | Viewport and screen size |
| `exitOnViolation` | `false` | Stop at the first violation |
| `bombadil`, `chrome` | found | Binaries; Bombadil from the installed package, Chrome from `REALIN_CHROME` or `PATH` |
| `bombadilArgs` | none | Extra `bombadil browser test-external` arguments |

## Only the proxy

To drive a Chrome you started yourself (`--remote-debugging-port`, on an X display):

```ts
import { startProxy } from "bombadil-realin";

const proxy = await startProxy({ upstream: "127.0.0.1:9222", display: ":3", eventLog: "input.jsonl" });
// bombadil browser test-external --remote-debugger <proxy.url> ...
await proxy.close();
```

The proxy listens only on loopback and refuses requests with a non-local `Host` or any `Origin` header, as Chrome's own debugging port does. It connects to the display with the usual `XAUTHORITY` lookup; `run` instead gives each run's display a random cookie, so other local users cannot connect to it.

## Summaries

```ts
import { report } from "bombadil-realin";

const [summary] = await report(["realin-runs/demo-x11"]);
summary.clickDetails; // { "1": 2802, "2": 1197, "3": 365 }, from pages that post to the sink
```

## Command line

The package installs `realin`: `realin run URL SPEC [--input x11|cdp] [--time-limit 90s] [--serve DIR] [-- BOMBADIL_ARGS]`, `realin proxy --upstream HOST:PORT --display :N` (or `--input wayland --eis-bus ADDRESS` for a KWin's session bus), `realin report DIR...`, and `realin clicks`, which measures the gap and distance within which Chrome counts two X11 presses as one multi-click. `realin run` exits with Bombadil's code, 3 when the harness failed and 64 for a refused value.

## Limits

XTest injects at the X server, not at the kernel, so device properties (acceleration, pressure, touch) are not covered. Key presses and typed text go through XTest too; wheel events, key events with modifiers and characters the X keymap has no key for stay on CDP, and no input method runs. Chrome runs without a window manager. A trace replayed through `x11` depends on timing, so it may not fail again.
