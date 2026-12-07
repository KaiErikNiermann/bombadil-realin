/**
 * Probe spec: clicks, double-clicks and drags on pages/probe.html so the page's event log
 * shows what each input route delivers. It checks nothing about the page beyond the defaults.
 */
import { always } from "@antithesishq/bombadil";
import { type ActionTemplate, actions, extract, getFingerprint, weighted } from "@antithesishq/bombadil/browser";

const targets = extract((s) =>
  [...s.document.querySelectorAll("button, #box")].map((element) => {
    const r = element.getBoundingClientRect();
    return {
      id: element.id,
      fingerprint: getFingerprint(element),
      point: { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) },
    };
  }),
);

const clicks = actions((): ActionTemplate[] =>
  targets.current.filter((t) => t.id !== "box").map((t) => ({ Click: { fingerprint: t.fingerprint, point: t.point } })),
);
const doubleClicks = actions((): ActionTemplate[] =>
  targets.current.map((t) => ({ DoubleClick: { fingerprint: t.fingerprint, point: t.point } })),
);
const drags = actions((): ActionTemplate[] => {
  const box = targets.current.find((t) => t.id === "box");
  return box
    ? [{ MouseDrag: { from: box.point, to: { x: box.point.x + 60, y: box.point.y + 40 }, steps: 5, delayMillis: 20 } }]
    : [];
});

export const probeActions = weighted([
  [50, clicks],
  [15, doubleClicks],
  [15, drags],
  [5, actions((): ActionTemplate[] => ["Wait"])],
]);

export const pageLoaded = always(() => targets.current.length === 6);
