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

Runs a Bombadil test on headed Chrome, or Firefox with `--browser firefox`, on a private display, through the proxy.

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
| `--browser` | `chrome` | `chrome` or `firefox` ([Firefox](#firefox)) |
| `--firefox PATH` | found | Firefox binary, with `--browser firefox`: `REALIN_FIREFOX`, then `PATH` |
| `--json` | off | Print the run's outcome as one JSON line at the end |
| `-- ARGS` | none | Extra arguments for `bombadil browser test-external` (`bombadil bidi test-external` with Firefox) |

### Firefox

With `--browser firefox`, realin starts Firefox with its own profile in the run folder (`profile/`, with Bombadil's preferences in `user.js`) and puts a WebDriver BiDi proxy in front of it instead of the CDP one. Bombadil talks to it through `bombadil bidi test-external`, which is on Bombadil's `bidi` branch and in no Bombadil release yet, so `--bombadil` (or `REALIN_BOMBADIL`) has to name a Bombadil built from that branch. The proxy carries out `input.performActions` with one mouse or one keyboard source as real input on the run's input route, types the text Bombadil inserts with `document.execCommand("insertText")` as key presses (characters the keymap has no key for go in as Bombadil sent them, noted as `inserted`), and passes everything else (wheel input, several sources at once, moves relative to an element, and `--input cdp`) to Firefox over BiDi, noted as `forwarded` in `input.jsonl`. Firefox's own output goes to `firefox.log`.

What differs from Chrome in these runs: in a 30-second run of `examples/specs/keys.ts` on X11, the page did not see the key release after 9 of 23 Tab presses (undelivered in `input.jsonl`), probably because Tab moved the focus out of the page. Each of those was followed by a click, and the page saw the click.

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

## realin events

```text
realin events [--format table|csv|json|jsonl] <RUN>
```

Lists a run's input events, each with the Bombadil action it belongs to ([Events by action](/docs/guide/run-folders#events-by-action)).

## realin view

```text
realin view [--out DIR] <RUN>
```

Writes a page for looking through a run, action by action: each action's screenshot with its pointer path, presses and releases drawn over it, a timeline and its events ([The run view](/docs/guide/run-folders#the-run-view)). It goes into `view/` in the run folder unless `--out` names another folder, and prints the page's path.

## realin doctor

```text
realin doctor [--input x11|wayland|cdp]... [--no-live] [--chrome PATH] [--bombadil PATH] [--json]
```

Checks what each input route needs, then starts each route for a moment, and prints one row per check and whether each route is ready. Without `--input` it checks all three routes.

| Check | Routes | Fails when |
| --- | --- | --- |
| `chrome` | all | no Chrome is found (as `realin run` looks for it), or `--version` does not run |
| `bombadil` | all | no Bombadil is found, `--version` does not run, or it is older than 0.8; a version after 0.8 is a warning, since realin was written against 0.8 |
| `xvfb` | `x11`, `cdp` | `Xvfb` is not on `PATH` (Xvfb has no version option, so only the probe shows it starts) |
| `kwin` | `wayland` | `kwin_wayland` is not on `PATH`, does not run, or is older than 6.1, which has no EIS interface |
| `dbus` | `wayland` | `dbus-daemon` is not on `PATH` or does not run |
| `runtime-dir` | `wayland` | `XDG_RUNTIME_DIR` is unset, not a folder, or another user's; open permissions are a warning |
| `probe:<route>` | that route | the display, Chrome or the input backend (XTest on Xvfb, EIS on a nested KWin) does not start within 60 s, started the way a run starts them |

A probe runs in a folder under the temporary folder, which is removed when the probe passes and kept, with the logs a run folder would have, when it fails; its path is in the row. A probe whose route already failed a check is skipped. `--no-live` leaves out the probes. Each check is `ok`, `warn`, `fail` or `skip`, and a route is ready when none of its checks failed. `--json` prints the checks, the routes and `ready` as one JSON object. The exit code is 0 when every checked route is ready and 1 otherwise.

## realin clicks

```text
realin clicks [--repeat 3] [--runs-dir DIR] [--name NAME] [--chrome PATH] [--json]
```

Measures within which gap and distance Chrome counts two X11 presses as one multi-click, by pressing pairs at set gaps and offsets on Xvfb (`--repeat` times each) and bracketing where counting stops ([What real input finds](/docs/guide/findings#when-chrome-counts-a-repeat)).

## Logging, environment and exit codes

Every command takes `--log` (`REALIN_LOG`), a log filter for realin's own messages on standard error, such as `info` (the default) or `realin=debug`. At the end of a run, `realin run` also prints each of the run's [problems](/docs/guide/run-folders#problems) there, as `error:` when it is fatal and `warning:` when it is not.

| Variable | Used for |
| --- | --- |
| `REALIN_CHROME` | The Chrome binary |
| `REALIN_FIREFOX` | The Firefox binary |
| `REALIN_BOMBADIL` | The Bombadil binary |
| `REALIN_RUNS_DIR` | The runs folder |
| `REALIN_LOG` | The log filter |

| Exit code | Meaning |
| --- | --- |
| Bombadil's | `realin run` passes on Bombadil's exit code: 0 when no property was violated |
| 1 | `realin doctor`: a checked route is not ready |
| 3 | The harness failed: a display, Chrome or the proxy did not start, Bombadil could not be run, or a fatal problem during the run makes its result untrustworthy ([Problems](/docs/guide/run-folders#problems)) |
| 64 | A value was refused, such as a time limit of `0s` or a display that is not local |

The TypeScript package exports the last two as `EXIT_HARNESS` and `EXIT_USAGE`.
