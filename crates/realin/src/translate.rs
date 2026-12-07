//! Translation of CDP `Input.dispatchMouseEvent` parameters into pointer steps.
//!
//! CDP states the click count of every press; a window system has no such field and counts
//! presses that are close in time and place itself. A press with `clickCount` n is what a
//! person makes with n presses, so it becomes n - 1 whole clicks followed by the press.

use serde::Deserialize;

/// The `type` of a CDP mouse event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MouseEventType {
    MousePressed,
    MouseReleased,
    MouseMoved,
    MouseWheel,
}

/// A CDP mouse button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MouseButton {
    #[default]
    None,
    Left,
    Middle,
    Right,
    Back,
    Forward,
}

impl MouseButton {
    /// The X core protocol button number, if the button has one.
    #[must_use]
    pub fn x11_number(self) -> Option<u8> {
        match self {
            Self::None => None,
            Self::Left => Some(1),
            Self::Middle => Some(2),
            Self::Right => Some(3),
            Self::Back => Some(8),
            Self::Forward => Some(9),
        }
    }
}

/// The parameters of `Input.dispatchMouseEvent` this crate reads.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MouseEventParams {
    #[serde(rename = "type")]
    pub kind: MouseEventType,
    pub x: f64,
    pub y: f64,
    #[serde(default)]
    pub button: MouseButton,
    #[serde(default)]
    pub click_count: Option<u32>,
}

/// A screen position in pixels.
pub type ScreenPoint = (i32, i32);

/// The screen area a pointer can reach, in pixels: `x..x + width` by `y..y + height`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Bounds {
    /// The point inside the bounds nearest to `point`: where a real pointer pushed towards
    /// `point` stops.
    #[must_use]
    pub fn clamp(self, (x, y): ScreenPoint) -> ScreenPoint {
        let last = |start: i32, len: i32| start.saturating_add(len.max(1) - 1);
        (
            x.clamp(self.x, last(self.x, self.width)),
            y.clamp(self.y, last(self.y, self.height)),
        )
    }
}

/// One input operation; each makes the page receive exactly one DOM mouse or key event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Move(ScreenPoint),
    Press(u8),
    Release(u8),
    /// Press the key with this X keycode.
    KeyPress(u8),
    KeyRelease(u8),
}

impl Step {
    /// The DOM event type this step makes the page receive.
    #[must_use]
    pub fn dom_event(self) -> DomEvent {
        match self {
            Self::Move(_) => DomEvent::MouseMove,
            Self::Press(_) => DomEvent::MouseDown,
            Self::Release(_) => DomEvent::MouseUp,
            Self::KeyPress(_) => DomEvent::KeyDown,
            Self::KeyRelease(_) => DomEvent::KeyUp,
        }
    }
}

/// The DOM events the proxy waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DomEvent {
    MouseMove,
    MouseDown,
    MouseUp,
    KeyDown,
    KeyUp,
}

/// What to do with one CDP mouse event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Translation {
    /// Leave it on CDP: wheel events, whose pixel deltas have no exact button equivalent.
    Forward,
    /// Carry it out as these pointer steps, in order, ending with the pointer at `screen`.
    Inject {
        screen: ScreenPoint,
        steps: Vec<Step>,
        /// The point asked for, when it lay off the screen and `screen` is the nearest point
        /// on it. X11 clamps such a move to the screen itself, and EIS drops it.
        clamped: Option<ScreenPoint>,
    },
}

/// Why a CDP mouse event cannot be injected.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum TranslateError {
    #[error("point ({0}, {1}) is off the screen")]
    OffScreen(f64, f64),
    #[error("button {0:?} has no X11 equivalent")]
    UnsupportedButton(MouseButton),
    #[error("clickCount {0} is above {MAX_CLICK_COUNT}; no pointer can click that often in place")]
    ClickCount(u32),
}

/// The largest click count translated into presses.
pub const MAX_CLICK_COUNT: u32 = 8;

/// Translate one CDP mouse event, given where the pointer is, where the viewport sits and, if
/// known, the screen area the pointer can reach. A point outside that area is moved to the
/// nearest point inside it, as a real pointer pushed past the edge stops there.
///
/// # Errors
///
/// A point off the screen (with no bounds known), a button X11 has no number for, or an absurd
/// click count.
pub fn translate(
    params: &MouseEventParams,
    pointer: Option<ScreenPoint>,
    viewport_offset: (f64, f64),
    bounds: Option<Bounds>,
) -> Result<Translation, TranslateError> {
    if params.kind == MouseEventType::MouseWheel {
        return Ok(Translation::Forward);
    }
    let (x, y) = (params.x + viewport_offset.0, params.y + viewport_offset.1);
    let (screen, clamped) = match bounds {
        Some(bounds) if x.is_finite() && y.is_finite() => {
            let asked = to_point(x, y);
            let screen = bounds.clamp(asked);
            (screen, (screen != asked).then_some(asked))
        }
        _ => (to_screen(x, y)?, None),
    };
    let mut steps = Vec::new();
    if pointer != Some(screen) {
        steps.push(Step::Move(screen));
    }
    let button = || {
        params
            .button
            .x11_number()
            .ok_or(TranslateError::UnsupportedButton(params.button))
    };
    match params.kind {
        MouseEventType::MousePressed => {
            let button = button()?;
            let count = params.click_count.unwrap_or(1).max(1);
            if count > MAX_CLICK_COUNT {
                return Err(TranslateError::ClickCount(count));
            }
            for _ in 1..count {
                steps.extend([Step::Press(button), Step::Release(button)]);
            }
            steps.push(Step::Press(button));
        }
        MouseEventType::MouseReleased => steps.push(Step::Release(button()?)),
        MouseEventType::MouseMoved | MouseEventType::MouseWheel => {}
    }
    Ok(Translation::Inject {
        screen,
        steps,
        clamped,
    })
}

/// `(x, y)` rounded to whole pixels, saturating at the ends of `i32`.
fn to_point(x: f64, y: f64) -> ScreenPoint {
    // `as` saturates for finite values out of range, which is what is wanted here.
    #[allow(clippy::cast_possible_truncation)]
    (x.round() as i32, y.round() as i32)
}

fn to_screen(x: f64, y: f64) -> Result<ScreenPoint, TranslateError> {
    let (rx, ry) = (x.round(), y.round());
    let in_range = |v: f64| v.is_finite() && (0.0..=f64::from(i16::MAX)).contains(&v);
    if !(in_range(rx) && in_range(ry)) {
        return Err(TranslateError::OffScreen(x, y));
    }
    // In range of i16 by the check above, so the casts are exact.
    #[allow(clippy::cast_possible_truncation)]
    Ok((rx as i32, ry as i32))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(kind: MouseEventType, click_count: Option<u32>) -> MouseEventParams {
        MouseEventParams {
            kind,
            x: 120.4,
            y: 72.6,
            button: MouseButton::Left,
            click_count,
        }
    }

    fn steps(t: Translation) -> Vec<Step> {
        match t {
            Translation::Inject { steps, .. } => steps,
            Translation::Forward => panic!("expected injection"),
        }
    }

    #[test]
    fn press_moves_first_then_presses() {
        let t = translate(
            &params(MouseEventType::MousePressed, Some(1)),
            None,
            (0.0, 0.0),
            None,
        );
        assert_eq!(steps(t.unwrap()), [Step::Move((120, 73)), Step::Press(1)]);
    }

    #[test]
    fn press_in_place_does_not_move() {
        let t = translate(
            &params(MouseEventType::MousePressed, None),
            Some((120, 73)),
            (0.0, 0.0),
            None,
        );
        assert_eq!(steps(t.unwrap()), [Step::Press(1)]);
    }

    #[test]
    fn click_count_two_becomes_a_whole_click_then_a_press() {
        let t = translate(
            &params(MouseEventType::MousePressed, Some(2)),
            Some((120, 73)),
            (0.0, 0.0),
            None,
        );
        assert_eq!(
            steps(t.unwrap()),
            [Step::Press(1), Step::Release(1), Step::Press(1)]
        );
    }

    #[test]
    fn release_releases_once_whatever_the_count() {
        let t = translate(
            &params(MouseEventType::MouseReleased, Some(2)),
            Some((120, 73)),
            (0.0, 0.0),
            None,
        );
        assert_eq!(steps(t.unwrap()), [Step::Release(1)]);
    }

    #[test]
    fn offset_is_added_before_rounding() {
        let t = translate(
            &params(MouseEventType::MouseMoved, None),
            None,
            (10.0, 20.0),
            None,
        );
        assert_eq!(
            t.unwrap(),
            Translation::Inject {
                screen: (130, 93),
                steps: vec![Step::Move((130, 93))],
                clamped: None
            }
        );
    }

    const SCREEN: Bounds = Bounds {
        x: 0,
        y: 0,
        width: 1024,
        height: 768,
    };

    #[test]
    fn a_point_past_the_edge_moves_to_the_edge() {
        let mut p = params(MouseEventType::MouseMoved, None);
        p.x = 1044.7;
        p.y = -3.0;
        assert_eq!(
            translate(&p, Some((10, 10)), (0.0, 0.0), Some(SCREEN)).unwrap(),
            Translation::Inject {
                screen: (1023, 0),
                steps: vec![Step::Move((1023, 0))],
                clamped: Some((1045, -3)),
            }
        );
    }

    #[test]
    fn a_pointer_already_at_the_edge_does_not_move_again() {
        // Found by web-cards' Bombadil spec (2026-12-07): a drag aimed past the viewport moved
        // the pointer nowhere on Wayland, and each such move waited 2 s for an event that never
        // came. Pushed further past the edge, a real pointer stays where it is.
        let mut p = params(MouseEventType::MouseMoved, None);
        p.x = 1100.0;
        assert_eq!(
            steps(translate(&p, Some((1023, 73)), (0.0, 0.0), Some(SCREEN)).unwrap()),
            []
        );
        p.kind = MouseEventType::MouseReleased;
        assert_eq!(
            steps(translate(&p, Some((1023, 73)), (0.0, 0.0), Some(SCREEN)).unwrap()),
            [Step::Release(1)]
        );
    }

    #[test]
    fn a_point_on_the_screen_is_not_clamped() {
        let t = translate(
            &params(MouseEventType::MouseMoved, None),
            None,
            (0.0, 0.0),
            Some(SCREEN),
        );
        assert!(matches!(t, Ok(Translation::Inject { clamped: None, .. })));
    }

    #[test]
    fn wheel_stays_on_cdp() {
        let t = translate(
            &params(MouseEventType::MouseWheel, None),
            None,
            (0.0, 0.0),
            None,
        );
        assert_eq!(t.unwrap(), Translation::Forward);
    }

    #[test]
    fn rejects_negative_points_buttonless_presses_and_absurd_counts() {
        let mut p = params(MouseEventType::MousePressed, Some(1));
        p.x = -3.0;
        assert!(matches!(
            translate(&p, None, (0.0, 0.0), None),
            Err(TranslateError::OffScreen(..))
        ));
        let mut p = params(MouseEventType::MousePressed, Some(1));
        p.button = MouseButton::None;
        assert_eq!(
            translate(&p, None, (0.0, 0.0), None),
            Err(TranslateError::UnsupportedButton(MouseButton::None))
        );
        let p = params(MouseEventType::MousePressed, Some(9));
        assert_eq!(
            translate(&p, None, (0.0, 0.0), None),
            Err(TranslateError::ClickCount(9))
        );
    }

    #[test]
    fn parses_cdp_params_as_bombadil_sends_them() {
        let p: MouseEventParams = serde_json::from_str(
            r#"{"type":"mousePressed","x":304.0,"y":72.0,"button":"left","clickCount":2}"#,
        )
        .unwrap();
        assert_eq!(p.kind, MouseEventType::MousePressed);
        assert_eq!(p.click_count, Some(2));
        let p: MouseEventParams =
            serde_json::from_str(r#"{"type":"mouseMoved","x":1.0,"y":2.0}"#).unwrap();
        assert_eq!(p.button, MouseButton::None);
    }
}
