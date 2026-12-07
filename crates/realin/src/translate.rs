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

/// Translate one CDP mouse event, given where the pointer is and where the viewport sits.
///
/// # Errors
///
/// A point off the screen, a button X11 has no number for, or an absurd click count.
pub fn translate(
    params: &MouseEventParams,
    pointer: Option<ScreenPoint>,
    viewport_offset: (f64, f64),
) -> Result<Translation, TranslateError> {
    if params.kind == MouseEventType::MouseWheel {
        return Ok(Translation::Forward);
    }
    let screen = to_screen(params.x + viewport_offset.0, params.y + viewport_offset.1)?;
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
    Ok(Translation::Inject { screen, steps })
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
        );
        assert_eq!(steps(t.unwrap()), [Step::Move((120, 73)), Step::Press(1)]);
    }

    #[test]
    fn press_in_place_does_not_move() {
        let t = translate(
            &params(MouseEventType::MousePressed, None),
            Some((120, 73)),
            (0.0, 0.0),
        );
        assert_eq!(steps(t.unwrap()), [Step::Press(1)]);
    }

    #[test]
    fn click_count_two_becomes_a_whole_click_then_a_press() {
        let t = translate(
            &params(MouseEventType::MousePressed, Some(2)),
            Some((120, 73)),
            (0.0, 0.0),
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
        );
        assert_eq!(steps(t.unwrap()), [Step::Release(1)]);
    }

    #[test]
    fn offset_is_added_before_rounding() {
        let t = translate(
            &params(MouseEventType::MouseMoved, None),
            None,
            (10.0, 20.0),
        );
        assert_eq!(
            t.unwrap(),
            Translation::Inject {
                screen: (130, 93),
                steps: vec![Step::Move((130, 93))]
            }
        );
    }

    #[test]
    fn wheel_stays_on_cdp() {
        let t = translate(&params(MouseEventType::MouseWheel, None), None, (0.0, 0.0));
        assert_eq!(t.unwrap(), Translation::Forward);
    }

    #[test]
    fn rejects_negative_points_buttonless_presses_and_absurd_counts() {
        let mut p = params(MouseEventType::MousePressed, Some(1));
        p.x = -3.0;
        assert!(matches!(
            translate(&p, None, (0.0, 0.0)),
            Err(TranslateError::OffScreen(..))
        ));
        let mut p = params(MouseEventType::MousePressed, Some(1));
        p.button = MouseButton::None;
        assert_eq!(
            translate(&p, None, (0.0, 0.0)),
            Err(TranslateError::UnsupportedButton(MouseButton::None))
        );
        let p = params(MouseEventType::MousePressed, Some(9));
        assert_eq!(
            translate(&p, None, (0.0, 0.0)),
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
