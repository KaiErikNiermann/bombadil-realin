/**
 * Spec for pages/hold.html: a press held over the pad, a drag with pauses, hovers, and a native
 * drag of the draggable handle, all as
 * custom actions that ask realin for real input through `window.__realin`. Under Bombadil alone
 * (no realin) the actions throw, since there is nothing to ask.
 */
import { always } from "@antithesishq/bombadil";
import { type ActionTemplate, actions, extract, registerCustomAction, weighted } from "@antithesishq/bombadil/browser";
import type { RealinPage } from "../../packages/bombadil-realin/src/page.ts";
import { centre } from "./point.ts";

export { noConsoleErrors, noUncaughtExceptions } from "@antithesishq/bombadil/browser/defaults/properties";

const pad = extract((s) => {
  const element = s.document.querySelector("#pad");
  return element ? centre(element) : null;
});
const handle = extract((s) => {
  const element = s.document.querySelector("#handle");
  return element ? centre(element) : null;
});
const untrusted = extract((s) => s.document.documentElement.dataset.untrusted ?? "");

export const padShown = always(() => pad.current !== null);
export const onlyTrustedEvents = always(() => untrusted.current === "");

/** Press at (x0, y0), move to (x1, y1) in `steps`, hold still for `holdMs`, release. */
const holdDrag = registerCustomAction(
  "holdDrag",
  async (_document, window, x0: number, y0: number, x1: number, y1: number, steps: number, holdMs: number) => {
    const realin = Reflect.get(window, "__realin") as RealinPage | undefined;
    if (realin?.available() !== true) throw new Error("realin input is not available");
    await realin.press(x0, y0);
    for (let step = 1; step <= steps; step += 1) {
      await realin.move(x0 + ((x1 - x0) * step) / steps, y0 + ((y1 - y0) * step) / steps);
    }
    await new Promise((resolve) => {
      window.setTimeout(resolve, holdMs);
    });
    await realin.release(x1, y1);
  },
);

/** Move the pointer to (x, y) with no button held. */
const hover = registerCustomAction("hover", async (_document, window, x: number, y: number) => {
  const realin = Reflect.get(window, "__realin") as RealinPage | undefined;
  if (realin?.available() !== true) throw new Error("realin input is not available");
  await realin.move(x, y);
});

export const holdActions = weighted([
  [50, actions((): ActionTemplate[] => {
    const p = pad.current;
    return p ? [holdDrag(p.x - 100, p.y, p.x + 100, p.y + 40, 6, 300), holdDrag(p.x, p.y, p.x, p.y, 1, 600)] : [];
  })],
  [20, actions((): ActionTemplate[] => {
    const h = handle.current;
    return h ? [holdDrag(h.x, h.y, h.x + 200, h.y - 150, 6, 100)] : [];
  })],
  [40, actions((): ActionTemplate[] => {
    const p = pad.current;
    return p ? [hover(p.x - 150, p.y - 100), hover(p.x + 150, p.y + 100)] : [];
  })],
  [10, actions((): ActionTemplate[] => ["Wait"])],
]);
