---
title: Command line
description: The realin command's subcommands, options, environment variables and exit codes.
---

# Command line

The package installs `realin`. `realin --help` and `realin <command> --help` print the same options as below.

## realin run

```text
realin run [OPTIONS] <URL> <SPEC> [-- <BOMBADIL_ARGS>...]
```

Runs a Bombadil test on headed Chrome on a private display, through the proxy.

| Option | Default | Meaning |
| --- | --- | --- |
| `URL` | required | Start URL; with `--serve`, a path under the served folder, such as `rows.html?fixed` |
| `SPEC` | required | Bombadil specification file |
| `--input` | `x11` | `x11`, `wayland` or `cdp` ([Input routes](/docs/guide/input-routes)) |
| `--time-limit` | `60s` | Bombadil's `--time-limit`: a whole number with `s`, `m`, `h` or `d` |
| `--serve DIR` | none | Folder to serve over HTTP. Pages may post JSON lines to `/__realin/log` with or without it ([the event sink](/docs/guide/run-folders#the-event-sink)) |
| `--runs-dir DIR` | `realin-runs` | Folder that holds run folders (`REALIN_RUNS_DIR`) |
| `--name NAME` | time, page and route | Run folder name |
| `--width`, `--height` | 1024, 768 | Viewport and screen size in pixels |
| `--exit-on-violation` | off | Stop at the first violation |
| `--bombadil PATH` | found | Bombadil binary: `REALIN_BOMBADIL`, then the project's `node_modules`, then `PATH` |
| `--chrome PATH` | found | Chrome binary: `REALIN_CHROME`, then `PATH` |
| `--json` | off | Print the run's outcome as one JSON line at the end |
| `-- ARGS` | none | Extra arguments for `bombadil browser test-external` |

## realin proxy

```text
realin proxy --upstream <HOST:PORT> [--input x11|wayland|cdp] [--display :N] [--eis-bus ADDRESS] [--listen ADDR] [--event-log FILE] [--page-events FILE]
```

Starts only the proxy, in front of a Chrome you started, until interrupted ([The proxy alone](/docs/guide/proxy)). `--display` is required with `x11`, `--eis-bus` with `wayland`.

## realin report

```text
realin report [--json] <RUNS>...
```

Summarises run folders as a table, or as a JSON array with `--json` ([Run folders and reports](/docs/guide/run-folders)).

## realin clicks

```text
realin clicks [--repeat 3] [--runs-dir DIR] [--name NAME] [--chrome PATH] [--json]
```

Measures within which gap and distance Chrome counts two X11 presses as one multi-click, by pressing pairs at set gaps and offsets on Xvfb (`--repeat` times each) and bracketing where counting stops ([What real input finds](/docs/guide/findings#when-chrome-counts-a-repeat)).

## Logging, environment and exit codes

Every command takes `--log` (`REALIN_LOG`), a log filter for realin's own messages on standard error, such as `info` (the default) or `realin=debug`.

| Variable | Used for |
| --- | --- |
| `REALIN_CHROME` | The Chrome binary |
| `REALIN_BOMBADIL` | The Bombadil binary |
| `REALIN_RUNS_DIR` | The runs folder |
| `REALIN_LOG` | The log filter |

| Exit code | Meaning |
| --- | --- |
| Bombadil's | `realin run` passes on Bombadil's exit code: 0 when no property was violated |
| 3 | The harness failed: a display, Chrome or the proxy did not start, or Bombadil could not be run |
| 64 | A value was refused, such as a time limit of `0s` or a display that is not local |

The TypeScript package exports the last two as `EXIT_HARNESS` and `EXIT_USAGE`.
