---
title: Real input from custom actions
description: Let a Bombadil custom action press, hold, drag and hover with real input through window.__realin.
---

<script lang="ts">
  import Note from '#lib/components/Note.svelte';
</script>

# Real input from custom actions

Bombadil 0.8.1's built-in actions have no hover, no press that is held, and no move without a press: `MouseDrag` presses, moves in even steps and releases at once. Specifications that need those gestures write them as custom actions (`registerCustomAction`), which run in the page and dispatch synthetic events. Synthetic events have `isTrusted: false`, take no pointer capture, are not counted by the platform, and never pass through realin. In web-cards, the first project run through realin, 245 of 383 actions in a two-minute run were such custom gestures.

For those, realin puts `window.__realin` in every page it runs. A custom action calls it instead of dispatching events, and realin carries each call out on the run's route like any of Bombadil's own events: XTest with `x11`, EIS with `wayland`, `Input.dispatchMouseEvent` with `cdp`, so the specification stays comparable across routes.

## The API

| Call | Does |
| --- | --- |
| `available()` | `true` when the page can reach realin; `false` (or no `__realin` at all) under Bombadil alone |
| `move(x, y)` | Moves the pointer, with whatever buttons are held: a hover, or a step of a drag |
| `press(x, y, button?)` | Presses a button (default `left`) at the point; it stays held until `release` |
| `release(x, y, button?)` | Releases the button at the point |

Coordinates are the page's client coordinates, as Bombadil's own actions take them. Each call returns a promise that resolves once realin has carried the event out, with whether the page saw it (`false` when it did not arrive within 2 s), so a sequence of awaited calls keeps its order and its timing. Holding still is waiting between calls. `RealinPage` in the npm package is the type of `window.__realin`.

## A held drag

```ts notwoslash
import { registerCustomAction } from '@antithesishq/bombadil/browser';
import type { RealinPage } from 'bombadil-realin';

/** Press at (x0, y0), drag to (x1, y1), hold still for holdMs, release. */
export const holdDrag = registerCustomAction(
  'holdDrag',
  async (document, window, x0: number, y0: number, x1: number, y1: number, holdMs: number) => {
    const realin = Reflect.get(window, '__realin') as RealinPage | undefined;
    if (realin?.available() === true) {
      await realin.press(x0, y0);
      for (let step = 1; step <= 6; step += 1) {
        await realin.move(x0 + ((x1 - x0) * step) / 6, y0 + ((y1 - y0) * step) / 6);
      }
      await new Promise((resolve) => window.setTimeout(resolve, holdMs));
      await realin.release(x1, y1);
      return;
    }
    // Under Bombadil alone: the synthetic version the specification had before.
    const target = document.elementFromPoint(x0, y0) ?? document.body;
    target.dispatchEvent(new PointerEvent('pointerdown', { clientX: x0, clientY: y0, bubbles: true }));
    // ...
  },
);
```

The type import is erased when Bombadil bundles the specification, so it adds nothing at run time. With the fallback kept, one specification runs under Bombadil's own headless runner and under realin; without it, a missing `__realin` should throw, so a run that silently used synthetic events cannot pass for a real-input run.

`examples/specs/hold.ts` in the repository is a full specification that presses, holds, drags and hovers only through `__realin`, and its end-to-end test checks that every pointer event the page saw was trusted, on the `x11` and `cdp` routes.

## How it works

The proxy registers a CDP binding, `__realinBinding`, in every page session as the session first appears, along with the probe that defines `__realin`. A call becomes a `Runtime.bindingCalled` event on the proxy's connection to Chrome; the proxy takes it out of the stream before Bombadil sees it, queues it with Bombadil's own input events (so the two never interleave out of order), carries it out, and resolves the page's promise with `Runtime.evaluate`.

<Note>

Any script in the page can call `__realin`, the page under test included, so a page can move the pointer of its own Chrome on the run's private display. Only mouse events are taken this way; keys are not.

</Note>
