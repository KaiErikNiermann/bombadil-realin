/**
 * Spec for pages/rows.html: clicks and double-clicks on the rows, with the page's invariants
 * and Bombadil's default error properties. Run it once with each input route (`just demo`).
 */
import { always } from "@antithesishq/bombadil";
import { type ActionTemplate, actions, extract, getFingerprint, weighted } from "@antithesishq/bombadil/browser";

export { noUncaughtExceptions } from "@antithesishq/bombadil/browser/defaults/properties";

const rows = extract((s) =>
  [...(s.document.querySelector("#rows")?.children ?? [])].map((element) => {
    const r = element.getBoundingClientRect();
    return {
      fingerprint: getFingerprint(element),
      point: { x: Math.round(r.left + r.width / 2), y: Math.round(r.top + r.height / 2) },
      selected: element.classList.contains("selected"),
      editing: element.querySelector("input") !== null,
    };
  }),
);

export const fourRows = always(() => rows.current.length === 4);
export const atMostOneSelected = always(() => rows.current.filter((r) => r.selected).length <= 1);
export const atMostOneEditor = always(() => rows.current.filter((r) => r.editing).length <= 1);

const click = actions((): ActionTemplate[] =>
  rows.current.map((r) => ({ Click: { fingerprint: r.fingerprint, point: r.point } })),
);
const doubleClick = actions((): ActionTemplate[] =>
  rows.current.map((r) => ({ DoubleClick: { fingerprint: r.fingerprint, point: r.point } })),
);
const body = extract((s) => getFingerprint(s.document.body));
const background = actions((): ActionTemplate[] => [
  { Click: { fingerprint: body.current, point: { x: 700, y: 500 } } },
]);

export const rowActions = weighted([
  [50, click],
  [20, doubleClick],
  [10, background],
  [5, actions((): ActionTemplate[] => ["Wait"])],
]);
