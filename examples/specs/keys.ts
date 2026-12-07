/**
 * Key probe spec: focuses the fields on pages/keys.html, presses keys and types text, so the
 * page's event log shows what each input route delivers. It checks nothing about the page
 * beyond the defaults.
 */
import { always } from "@antithesishq/bombadil";
import { type ActionTemplate, actions, extract, getFingerprint, weighted } from "@antithesishq/bombadil/browser";
import { centre } from "./point.ts";

const fields = extract((s) =>
  [...s.document.querySelectorAll("input, textarea")].map((element) => {
    return {
      fingerprint: getFingerprint(element),
      point: centre(element),
      focused: s.document.activeElement === element,
    };
  }),
);
const isFocused = () => fields.current.some((f) => f.focused);

// Letters, digits, Enter, Space, Backspace, Tab, the arrows and Escape.
const codes = [65, 66, 90, 48, 55, 13, 32, 8, 9, 37, 39, 27, 191, 186];

const focus = actions((): ActionTemplate[] =>
  fields.current.map((f) => ({ Click: { fingerprint: f.fingerprint, point: f.point } })),
);
const keys = actions((): ActionTemplate[] => (isFocused() ? codes.map((code) => ({ PressKey: { code } })) : []));
const text = actions((): ActionTemplate[] =>
  // Lowercase, capitals (Shift on X11), punctuation, a line break, and characters a US keymap lacks.
  isFocused() ? ["[a-z ]{1,8}", "[A-Z][a-z]{1,4}", "[!?#]{1,3}", "x\ny", "[éü€]{1,2}"].map((r) => ({ TypeText: { text: { Regexp: r } } })) : [],
);

export const keyActions = weighted([
  [20, focus],
  [50, keys],
  [30, text],
]);

export const pageLoaded = always(() => fields.current.length === 2);
