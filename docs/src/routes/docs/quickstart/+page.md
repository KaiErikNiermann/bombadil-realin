---
title: Quickstart
description: Run a Bombadil specification with real input, from the command line or from TypeScript.
---

<script lang="ts">
  import Note from '#lib/components/Note.svelte';
</script>

# Quickstart

This page runs one Bombadil specification through the `x11` route: a private Xvfb display, headed Chrome on it, and realin's proxy turning Bombadil's mouse and key events into X server input. It assumes the [installation](/docs/installation) is done and a Bombadil specification exists, such as `tests/app.bombadil.ts`.

## From the command line

```bash
pnpm exec realin run http://localhost:5173/ tests/app.bombadil.ts --time-limit 2m
```

`realin run` starts Xvfb, Chrome and the proxy, runs `bombadil browser test-external` against them, and leaves a run folder under `realin-runs/`. It exits with Bombadil's code, so 0 means no property was violated. The route defaults to `x11`; `--input wayland` uses a nested KWin instead, and `--input cdp` runs the same harness with Bombadil's own CDP input, which is the comparison to make when a violation shows up only with real input.

To test static pages without a dev server, serve a folder and give a path under it:

```bash
pnpm exec realin run index.html tests/app.bombadil.ts --serve dist --time-limit 2m
```

## From TypeScript

```ts
import { run } from 'bombadil-realin';

const outcome = await run({
  url: 'http://localhost:5173/',
  spec: 'tests/app.bombadil.ts',
  input: 'x11',
  timeLimit: '2m',
  onOutput: (line) => {
    console.log(line);
  },
});

console.log(outcome.exitCode); // Bombadil's: 0 when no property was violated
console.log(outcome.summary.violations); // violation reports per property
console.log(outcome.runDir); // trace.bin, bombadil.log, input.jsonl, ...
```

`run` resolves with whatever Bombadil found, violations included, and rejects with a `RealinError` only when the harness could not run the test: a value it refused, a missing Chrome, a display that did not start.

## Reading the result

```bash
pnpm exec realin report realin-runs/*
```

prints one row per run folder: the input route, Bombadil's actions, violations per property, and, for pages that post their events, clicks by `event.detail` and how many injected events the page did not see. [Run folders and reports](/docs/guide/run-folders) explains each file and column.

<Note>

The repository's own demo shows the difference real input makes: `just demo 60s` runs a list page whose click handler fails on a triple click, through CDP and X11 input, and only the X11 run finds the bug. [What real input finds](/docs/guide/findings) has the numbers.

</Note>
