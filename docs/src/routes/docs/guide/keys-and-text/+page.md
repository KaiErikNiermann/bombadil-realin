---
title: Keys and text
description: How key presses and typed text are carried out, and what a page sees differently from CDP typing.
---

# Keys and text

## How keys are pressed

On the `x11` and `wayland` routes the proxy carries out Bombadil's `Input.dispatchKeyEvent` and `Input.insertText` itself (`crates/realin/src/keys.rs`):

- A key event's Windows virtual key code is looked up in the display's keymap (the X server's keymap on `x11`, the xkb keymap KWin sends on `wayland`). Its key down and key up become a key press and release.
- The `char` event that follows a key down is answered without doing anything, since the key press already typed the character.
- `insertText` (Bombadil's `TypeText`) is typed character by character, with Shift held for characters the keymap has only on the shifted level. A line break is an Enter press.
- Characters the keymap has no key for (`é` and `€` on Xvfb's default US map) are inserted over CDP, and so are key events with modifiers. Bombadil's `PressKey` has no modifiers, so this only matters for a custom action.

## What the page sees

The key probe (`examples/pages/keys.html`, `just probe-keys`) logs every `keydown`, `keypress`, `keyup`, `beforeinput` and `input` a text field gets. In one 40 s run per route, every event was trusted and the proxy saw the page receive every injected key:

| Input | `keydown` | Shift `keydown` | `input` | `insertText` data |
| --- | --- | --- | --- | --- |
| CDP | 801 | 0 | 1142 | 1 character: 639, 2-5 characters: 297, empty: 42 |
| X11 | 2158 | 274 | 1700 | 1 character: 1539, 2: 47 (characters with no key, inserted over CDP) |

On the `wayland` route a 40 s run gave 1300 `keydown`s, 120 of them Shift, none undelivered.

Over CDP, `TypeText` reaches the page as `beforeinput` and `input` with the whole string and no key events, so a page that listens for keys (shortcuts, typeahead, a key-driven editor) never sees typing. With real input each character is a key press with its own `keydown` and `keyup`, capitals come with a Shift press, and a line break is an Enter key press: in a single-line `<input>` it types nothing, as for a person, while CDP's `insertText` handed the page the line break (21 of them in this run) for value sanitising to remove.

## Not covered

- No input method runs, so composition (`isComposing`, `compositionstart`) is not exercised.
- Keys are pressed and released without a hold, so there is no key repeat.
- Characters outside the keymap and modified key events go over CDP and arrive without key events.
