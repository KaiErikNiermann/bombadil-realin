/**
 * Spec for pages/canvas.html: drags and clicks on a WebGL2 canvas that cancels the mouse's
 * pointerdown. It fails on a console error, which the page logs when WebGL2 is missing.
 */
import { always } from "@antithesishq/bombadil";
import { type ActionTemplate, actions, extract, getFingerprint, weighted } from "@antithesishq/bombadil/browser";
import { centre } from "./point.ts";

export { noConsoleErrors, noUncaughtExceptions } from "@antithesishq/bombadil/browser/defaults/properties";

const board = extract((s) => {
  const element = s.document.querySelector("#board");
  return element ? { fingerprint: getFingerprint(element), point: centre(element) } : null;
});

export const boardShown = always(() => board.current !== null);

const drags = actions((): ActionTemplate[] => {
  const b = board.current;
  return b
    ? [{ MouseDrag: { from: b.point, to: { x: b.point.x + 120, y: b.point.y + 60 }, steps: 8, delayMillis: 20 } }]
    : [];
});
const clicks = actions((): ActionTemplate[] => {
  const b = board.current;
  return b ? [{ Click: { fingerprint: b.fingerprint, point: b.point } }] : [];
});

export const canvasActions = weighted([
  [60, drags],
  [30, clicks],
  [10, actions((): ActionTemplate[] => ["Wait"])],
]);
