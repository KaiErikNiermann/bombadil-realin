//! Translation of CDP key input into X key presses.
//!
//! CDP keyboard input states what a key event should look like (`key`, `code`, `text`) and
//! `Input.insertText` puts text in without any key event at all. A window system has only key
//! presses: the X server and the browser decide `key`, `code`, `keypress`, `beforeinput` and
//! `input` from the keycode pressed and the keyboard map. This module finds the keycode for a
//! key or a character in the X server's keymap; what has no key there stays on CDP.

use std::collections::HashMap;

use serde::Deserialize;

use crate::translate::Step;

/// An X keysym.
pub type Keysym = u32;

const XK_SHIFT_L: Keysym = 0xffe1;
const XK_RETURN: Keysym = 0xff0d;
const XK_TAB: Keysym = 0xff09;
/// Keysyms for Unicode characters outside Latin-1 are this plus the code point.
const UNICODE_KEYSYM_BASE: Keysym = 0x0100_0000;

/// Where a keysym is on the keyboard: its keycode, and whether it needs Shift.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyPlace {
    pub keycode: u8,
    pub shift: bool,
}

/// The X server's keyboard map, from keysym to the first place that types it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Keymap {
    places: HashMap<Keysym, KeyPlace>,
}

impl Keymap {
    /// Build the map from a `GetKeyboardMapping` reply: `per_keycode` keysyms for each keycode
    /// from `first_keycode` on. Level 0 is the key alone, level 1 with Shift; other levels need
    /// modifiers this map does not press, so they are left out.
    #[must_use]
    pub fn from_mapping(first_keycode: u8, per_keycode: u8, keysyms: &[Keysym]) -> Self {
        let mut places = HashMap::new();
        let per = usize::from(per_keycode.max(1));
        for (i, row) in keysyms.chunks(per).enumerate() {
            let Some(keycode) = u8::try_from(i)
                .ok()
                .and_then(|i| first_keycode.checked_add(i))
            else {
                break;
            };
            for (level, &keysym) in row.iter().take(2).enumerate() {
                if keysym == 0 {
                    continue;
                }
                let place = KeyPlace {
                    keycode,
                    shift: level == 1,
                };
                // Unshifted places win over shifted ones, then lower keycodes.
                places
                    .entry(keysym)
                    .and_modify(|p: &mut KeyPlace| {
                        if p.shift && !place.shift {
                            *p = place;
                        }
                    })
                    .or_insert(place);
            }
        }
        Self { places }
    }

    #[must_use]
    pub fn place(&self, keysym: Keysym) -> Option<KeyPlace> {
        self.places.get(&keysym).copied()
    }
}

/// The `type` of a CDP key event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum KeyEventType {
    KeyDown,
    RawKeyDown,
    KeyUp,
    Char,
}

/// The parameters of `Input.dispatchKeyEvent` this crate reads.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KeyEventParams {
    #[serde(rename = "type")]
    pub kind: KeyEventType,
    #[serde(default)]
    pub windows_virtual_key_code: Option<u32>,
    #[serde(default)]
    pub modifiers: Option<u32>,
}

/// What to do with one CDP key event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyTranslation {
    /// Leave it on CDP.
    Forward,
    /// Answer it without doing anything: the key press already made what it asks for.
    Swallow,
    /// Carry it out as these steps.
    Inject(Vec<Step>),
}

/// The keysym a Windows virtual key code stands for, as Bombadil sends them (letters as their
/// lowercase keysym: the key, not a shifted character).
#[must_use]
pub fn virtual_key_keysym(code: u32) -> Option<Keysym> {
    Some(match code {
        8 => 0xff08,                        // BackSpace
        9 => XK_TAB,                        // Tab
        13 => XK_RETURN,                    // Return
        16 => XK_SHIFT_L,                   // Shift_L
        17 => 0xffe3,                       // Control_L
        18 => 0xffe9,                       // Alt_L
        19 => 0xff13,                       // Pause
        20 => 0xffe5,                       // Caps_Lock
        27 => 0xff1b,                       // Escape
        32 => 0x20,                         // space
        33 => 0xff55,                       // Prior (Page Up)
        34 => 0xff56,                       // Next (Page Down)
        35 => 0xff57,                       // End
        36 => 0xff50,                       // Home
        37 => 0xff51,                       // Left
        38 => 0xff52,                       // Up
        39 => 0xff53,                       // Right
        40 => 0xff54,                       // Down
        45 => 0xff63,                       // Insert
        46 => 0xffff,                       // Delete
        48..=57 => code,                    // 0-9
        65..=90 => code + 0x20,             // a-z
        112..=123 => 0xffbe + (code - 112), // F1-F12
        186 => 0x3b,                        // semicolon
        187 => 0x3d,                        // equal
        188 => 0x2c,                        // comma
        189 => 0x2d,                        // minus
        190 => 0x2e,                        // period
        191 => 0x2f,                        // slash
        192 => 0x60,                        // grave
        219 => 0x5b,                        // bracketleft
        220 => 0x5c,                        // backslash
        221 => 0x5d,                        // bracketright
        222 => 0x27,                        // apostrophe
        _ => return None,
    })
}

/// The keysym that types `c`: Return and Tab for line breaks and tabs, as a person types them.
#[must_use]
pub fn char_keysym(c: char) -> Keysym {
    match c {
        '\n' | '\r' => XK_RETURN,
        '\t' => XK_TAB,
        c if u32::from(c) <= 0xff => u32::from(c),
        c => UNICODE_KEYSYM_BASE + u32::from(c),
    }
}

/// Translate one `Input.dispatchKeyEvent`.
///
/// A key down presses the key and a key up releases it. A `char` event is what a key down
/// types, which the X key press already typed, so it is answered without doing anything. Events
/// with modifiers, keys with no virtual key code, and keys the keymap has only with Shift stay
/// on CDP: their state would have to be held across events.
#[must_use]
pub fn translate_key(params: &KeyEventParams, keymap: &Keymap) -> KeyTranslation {
    if params.modifiers.unwrap_or(0) != 0 {
        return KeyTranslation::Forward;
    }
    let place = params
        .windows_virtual_key_code
        .and_then(virtual_key_keysym)
        .and_then(|keysym| keymap.place(keysym))
        .filter(|place| !place.shift);
    let Some(place) = place else {
        return KeyTranslation::Forward;
    };
    match params.kind {
        KeyEventType::KeyDown | KeyEventType::RawKeyDown => {
            KeyTranslation::Inject(vec![Step::KeyPress(place.keycode)])
        }
        KeyEventType::KeyUp => KeyTranslation::Inject(vec![Step::KeyRelease(place.keycode)]),
        KeyEventType::Char => KeyTranslation::Swallow,
    }
}

/// The key a WebDriver key action's `value` names, with its keysym: one of WebDriver's code
/// points for keys that type nothing (as Bombadil's BiDi driver sends them), or the one
/// character the key types. Characters are named by themselves.
#[must_use]
pub fn webdriver_key(value: &str) -> Option<(&str, Keysym)> {
    let mut chars = value.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    Some(match c {
        '\u{E003}' => ("Backspace", 0xff08),
        '\u{E004}' => ("Tab", XK_TAB),
        '\u{E006}' | '\u{E007}' => ("Enter", XK_RETURN),
        '\u{E008}' => ("Shift", XK_SHIFT_L),
        '\u{E009}' => ("Control", 0xffe3),
        '\u{E00A}' => ("Alt", 0xffe9),
        '\u{E00B}' => ("Pause", 0xff13),
        '\u{E00C}' => ("Escape", 0xff1b),
        '\u{E00D}' => (" ", 0x20),
        '\u{E00E}' => ("PageUp", 0xff55),
        '\u{E00F}' => ("PageDown", 0xff56),
        '\u{E010}' => ("End", 0xff57),
        '\u{E011}' => ("Home", 0xff50),
        '\u{E012}' => ("ArrowLeft", 0xff51),
        '\u{E013}' => ("ArrowUp", 0xff52),
        '\u{E014}' => ("ArrowRight", 0xff53),
        '\u{E015}' => ("ArrowDown", 0xff54),
        '\u{E016}' => ("Insert", 0xff63),
        '\u{E017}' => ("Delete", 0xffff),
        '\u{E031}'..='\u{E03C}' => {
            const F_KEYS: [&str; 12] = [
                "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
            ];
            let n = u32::from(c) - 0xE031;
            (F_KEYS[n as usize], 0xffbe + n)
        }
        '\u{E03D}' => ("Meta", 0xffeb),
        // The rest of WebDriver's private-use range: keys this map has no keysym for.
        '\u{E000}'..='\u{F8FF}' => return None,
        _ => (value, char_keysym(c)),
    })
}

/// The steps for one WebDriver `keyDown` (`down`) or `keyUp` of `value`. A character the keymap
/// has only with Shift is typed with Shift around it: pressed before the key goes down and
/// released after it comes up. `None` when the keymap has no key for it.
#[must_use]
pub fn translate_key_action(value: &str, down: bool, keymap: &Keymap) -> Option<Vec<Step>> {
    let (_, keysym) = webdriver_key(value)?;
    let place = keymap.place(keysym)?;
    let shift = if place.shift {
        Some(keymap.place(XK_SHIFT_L).filter(|s| !s.shift)?.keycode)
    } else {
        None
    };
    Some(match (down, shift) {
        (true, None) => vec![Step::KeyPress(place.keycode)],
        (false, None) => vec![Step::KeyRelease(place.keycode)],
        (true, Some(shift)) => vec![Step::KeyPress(shift), Step::KeyPress(place.keycode)],
        (false, Some(shift)) => vec![Step::KeyRelease(place.keycode), Step::KeyRelease(shift)],
    })
}

/// One run of text to put in: typed as keys, or inserted over CDP where the keymap has no key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextPiece {
    Keys(Vec<Step>),
    Insert(String),
}

/// Translate `Input.insertText` into key presses, character by character.
#[must_use]
pub fn translate_text(text: &str, keymap: &Keymap) -> Vec<TextPiece> {
    let shift = keymap.place(XK_SHIFT_L).filter(|p| !p.shift);
    let mut pieces: Vec<TextPiece> = Vec::new();
    for c in text.chars() {
        let keys = keymap.place(char_keysym(c)).and_then(|place| {
            if place.shift {
                shift.map(|s| {
                    vec![
                        Step::KeyPress(s.keycode),
                        Step::KeyPress(place.keycode),
                        Step::KeyRelease(place.keycode),
                        Step::KeyRelease(s.keycode),
                    ]
                })
            } else {
                Some(vec![
                    Step::KeyPress(place.keycode),
                    Step::KeyRelease(place.keycode),
                ])
            }
        });
        match (keys, pieces.last_mut()) {
            (Some(steps), Some(TextPiece::Keys(last))) => last.extend(steps),
            (Some(steps), _) => pieces.push(TextPiece::Keys(steps)),
            (None, Some(TextPiece::Insert(last))) => last.push(c),
            (None, _) => pieces.push(TextPiece::Insert(c.to_string())),
        }
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A slice of a US layout: keycode 38 a/A, 10 1/!, 36 Return, 23 Tab, 50 `Shift_L`.
    fn us() -> Keymap {
        let per = 2;
        let mut keysyms = vec![0; usize::from(per) * 60];
        let mut put = |keycode: usize, syms: [Keysym; 2]| {
            let at = (keycode - 8) * usize::from(per);
            keysyms[at..at + 2].copy_from_slice(&syms);
        };
        put(38, [0x61, 0x41]);
        put(10, [0x31, 0x21]);
        put(36, [XK_RETURN, 0]);
        put(23, [XK_TAB, 0xfe20]);
        put(50, [XK_SHIFT_L, 0]);
        put(22, [0xff08, 0]);
        Keymap::from_mapping(8, per, &keysyms)
    }

    fn key(kind: KeyEventType, code: u32) -> KeyEventParams {
        KeyEventParams {
            kind,
            windows_virtual_key_code: Some(code),
            modifiers: None,
        }
    }

    #[test]
    fn the_keymap_prefers_the_unshifted_place() {
        let map = us();
        assert_eq!(
            map.place(0x61),
            Some(KeyPlace {
                keycode: 38,
                shift: false
            })
        );
        assert_eq!(
            map.place(0x41),
            Some(KeyPlace {
                keycode: 38,
                shift: true
            })
        );
        assert_eq!(map.place(0xe9), None);
    }

    #[test]
    fn a_key_press_is_a_press_a_char_and_a_release() {
        let map = us();
        assert_eq!(
            translate_key(&key(KeyEventType::RawKeyDown, 65), &map),
            KeyTranslation::Inject(vec![Step::KeyPress(38)])
        );
        assert_eq!(
            translate_key(&key(KeyEventType::Char, 65), &map),
            KeyTranslation::Swallow
        );
        assert_eq!(
            translate_key(&key(KeyEventType::KeyUp, 65), &map),
            KeyTranslation::Inject(vec![Step::KeyRelease(38)])
        );
    }

    #[test]
    fn unknown_keys_and_modified_keys_stay_on_cdp() {
        let map = us();
        // Escape is not in this keymap; 255 is no virtual key at all.
        assert_eq!(
            translate_key(&key(KeyEventType::KeyDown, 27), &map),
            KeyTranslation::Forward
        );
        assert_eq!(
            translate_key(&key(KeyEventType::KeyDown, 255), &map),
            KeyTranslation::Forward
        );
        // Its char event goes with it, so the page still gets the text.
        assert_eq!(
            translate_key(&key(KeyEventType::Char, 27), &map),
            KeyTranslation::Forward
        );
        let mut ctrl_a = key(KeyEventType::KeyDown, 65);
        ctrl_a.modifiers = Some(2);
        assert_eq!(translate_key(&ctrl_a, &map), KeyTranslation::Forward);
    }

    #[test]
    fn text_is_typed_with_shift_where_needed_and_the_rest_inserted() {
        let map = us();
        assert_eq!(
            translate_text("aA\né1", &map),
            vec![
                TextPiece::Keys(vec![
                    Step::KeyPress(38),
                    Step::KeyRelease(38),
                    Step::KeyPress(50),
                    Step::KeyPress(38),
                    Step::KeyRelease(38),
                    Step::KeyRelease(50),
                    Step::KeyPress(36),
                    Step::KeyRelease(36),
                ]),
                TextPiece::Insert("é".into()),
                TextPiece::Keys(vec![Step::KeyPress(10), Step::KeyRelease(10)]),
            ]
        );
    }

    #[test]
    fn webdriver_key_values_become_presses_with_shift_where_needed() {
        let map = us();
        let backspace = map.place(0xff08).unwrap().keycode;
        assert_eq!(
            translate_key_action("\u{E003}", true, &map),
            Some(vec![Step::KeyPress(backspace)])
        );
        let a = map.place(u32::from('a')).unwrap().keycode;
        let shift = map.place(XK_SHIFT_L).unwrap().keycode;
        assert_eq!(
            translate_key_action("A", true, &map),
            Some(vec![Step::KeyPress(shift), Step::KeyPress(a)])
        );
        assert_eq!(
            translate_key_action("A", false, &map),
            Some(vec![Step::KeyRelease(a), Step::KeyRelease(shift)])
        );
        assert_eq!(webdriver_key("\u{E031}"), Some(("F1", 0xffbe)));
        assert_eq!(webdriver_key("\u{E05D}"), None);
        assert_eq!(webdriver_key("ab"), None);
        assert_eq!(translate_key_action("\u{2603}", true, &map), None);
    }

    #[test]
    fn keysyms_follow_the_x_conventions() {
        assert_eq!(char_keysym('a'), 0x61);
        assert_eq!(char_keysym('é'), 0xe9);
        assert_eq!(char_keysym('€'), 0x0100_20ac);
        assert_eq!(char_keysym('\n'), XK_RETURN);
        assert_eq!(virtual_key_keysym(65), Some(0x61));
        assert_eq!(virtual_key_keysym(113), Some(0xffbf));
        assert_eq!(virtual_key_keysym(7), None);
    }

    #[test]
    fn parses_cdp_key_params_as_bombadil_sends_them() {
        let p: KeyEventParams = serde_json::from_str(
            r#"{"type":"rawKeyDown","windowsVirtualKeyCode":65,"code":"a","key":"a"}"#,
        )
        .unwrap();
        assert_eq!(p, key(KeyEventType::RawKeyDown, 65));
    }
}
