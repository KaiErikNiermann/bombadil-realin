//! What the CDP and WebDriver BiDi proxies share to carry out input on the window system.
//!
//! Both proxies turn a client's input into [`Step`]s, press them on the run's [`Pointer`] one at
//! a time, and after each step wait until the page's probe ([`PROBE_SOURCE`]) has counted the DOM
//! event it makes. Only how the probe is read differs between the protocols, so that is the
//! [`Probe`] trait.

use std::fs::File;
use std::future::Future;
use std::io::{BufWriter, Write as _};
use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use tracing::{info, warn};

use crate::translate::{DomEvent, ScreenPoint, Step};
use crate::xinput::Pointer;

/// Installed in every document the proxies inject into. It counts trusted mouse and key events
/// by type, so a proxy can tell when an injected event has reached the page, and keeps the last
/// mouse event's client coordinates for calibration. `doc` changes on navigation.
pub const PROBE_SOURCE: &str = include_str!("probe.js");

/// How long a proxy waits for the page to see an injected event.
pub const WAIT_TIMEOUT: Duration = Duration::from_secs(2);
const POLL_INTERVAL: Duration = Duration::from_millis(5);
const CALIBRATION_POINT: ScreenPoint = (37, 41);
/// Least time between two presses. The X server stamps events in whole milliseconds, and
/// Chrome gives a press with the same timestamp as the one before that press's click count,
/// wherever it lands (Chromium `ui/events/event.cc`, `MouseEvent::GetRepeatCount`), so two
/// presses in one millisecond make no double click. 2 ms keeps them apart on a 1 ms clock.
pub(crate) const MIN_PRESS_GAP: Duration = Duration::from_millis(2);

/// Keeps presses at least [`MIN_PRESS_GAP`] apart.
#[derive(Debug, Default)]
pub(crate) struct PressPacer {
    last: Option<Instant>,
}

impl PressPacer {
    /// How long to wait at `now` before the next press.
    pub(crate) fn wait_before(&self, now: Instant) -> Duration {
        self.last.map_or(Duration::ZERO, |last| {
            MIN_PRESS_GAP.saturating_sub(now - last)
        })
    }

    pub(crate) fn pressed(&mut self, at: Instant) {
        self.last = Some(at);
    }
}

/// The pointer and the time of its last press.
pub(crate) struct PacedPointer {
    pub(crate) pointer: Box<dyn Pointer>,
    pub(crate) pacer: PressPacer,
}

impl PacedPointer {
    pub(crate) fn new(pointer: Box<dyn Pointer>) -> Self {
        Self {
            pointer,
            pacer: PressPacer::default(),
        }
    }
}

/// The page-side counters read back from `window.__realinSeen`.
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct Seen {
    pub(crate) doc: String,
    pub(crate) mousemove: u64,
    pub(crate) mousedown: u64,
    pub(crate) mouseup: u64,
    #[serde(default)]
    pub(crate) keydown: u64,
    #[serde(default)]
    pub(crate) keyup: u64,
    pub(crate) x: f64,
    pub(crate) y: f64,
}

impl Seen {
    fn count(&self, event: DomEvent) -> u64 {
        match event {
            DomEvent::MouseMove => self.mousemove,
            DomEvent::MouseDown => self.mousedown,
            DomEvent::MouseUp => self.mouseup,
            DomEvent::KeyDown => self.keydown,
            DomEvent::KeyUp => self.keyup,
        }
    }
}

pub(crate) struct Waited {
    pub(crate) seen: Option<Seen>,
    pub(crate) delivered: bool,
}

/// Reads the probe's counters in one page: `None` when the page has no probe.
pub(crate) trait Probe: Sync {
    fn seen(&self) -> impl Future<Output = Result<Option<Seen>>> + Send;
}

/// Poll the page until it has counted one more `event` than `before`.
pub(crate) async fn wait(
    probe: &impl Probe,
    before: Option<Seen>,
    event: DomEvent,
) -> Result<Waited> {
    let deadline = Instant::now() + WAIT_TIMEOUT;
    loop {
        let now = probe.seen().await?;
        let done = match (&before, &now) {
            // Navigated, or no probe to ask: nothing left to wait for.
            (None, _) | (_, None) => true,
            (Some(b), Some(n)) => n.doc != b.doc || n.count(event) > b.count(event),
        };
        if done {
            return Ok(Waited {
                seen: now,
                delivered: true,
            });
        }
        if Instant::now() > deadline {
            warn!(?event, "timed out waiting for the page to see the event");
            return Ok(Waited {
                seen: now,
                delivered: false,
            });
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

/// Carry out `steps` one at a time, each once the page has seen the one before. Returns whether
/// the page saw them all.
pub(crate) async fn inject(
    probe: &impl Probe,
    pointer: &mut PacedPointer,
    steps: &[Step],
) -> Result<bool> {
    let mut delivered = true;
    let mut before = probe.seen().await?;
    for step in steps {
        let press = matches!(step, Step::Press(_));
        if press {
            let wait = pointer.pacer.wait_before(Instant::now());
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
        }
        pointer.pointer.apply(*step)?;
        if press {
            pointer.pacer.pressed(Instant::now());
        }
        let waited = wait(probe, before, step.dom_event()).await?;
        delivered &= waited.delivered;
        before = waited.seen;
    }
    Ok(delivered)
}

/// Find the screen offset of the page's viewport from one injected pointer move, writing what
/// was seen to `log`. Without a move seen, the viewport is taken to be at the screen's origin.
pub(crate) async fn calibrate(
    probe: &impl Probe,
    pointer: &mut PacedPointer,
    log: &EventLog,
) -> Result<(f64, f64)> {
    let (cx, cy) = CALIBRATION_POINT;
    let target = if pointer.pointer.position() == Some(CALIBRATION_POINT) {
        (cx + 1, cy)
    } else {
        CALIBRATION_POINT
    };
    let before = probe.seen().await?;
    pointer.pointer.apply(Step::Move(target))?;
    let after = wait(probe, before.clone(), DomEvent::MouseMove).await?;
    let offset = match (before, after.seen) {
        (Some(b), Some(a)) if a.doc == b.doc && a.mousemove > b.mousemove => {
            log.write(json!({
                "kind": "calibration", "screen": [target.0, target.1], "client": [a.x, a.y],
            }));
            (f64::from(target.0) - a.x, f64::from(target.1) - a.y)
        }
        _ => {
            warn!("calibration saw no mousemove; assuming the viewport is at screen (0, 0)");
            (0.0, 0.0)
        }
    };
    info!(?offset, "calibrated viewport offset");
    Ok(offset)
}

/// Milliseconds since `started`, to a tenth, for `waited_ms` in `input.jsonl`.
pub(crate) fn waited_ms(started: Instant) -> f64 {
    (started.elapsed().as_secs_f64() * 1e4).round() / 10.0
}

/// Appends one JSON object per line, with seconds since the log was opened as `t`; clones write
/// to the same file on the same clock.
#[derive(Clone)]
pub(crate) struct EventLog {
    t0: Instant,
    file: Option<Arc<StdMutex<BufWriter<File>>>>,
}

impl EventLog {
    pub(crate) fn open(path: Option<&PathBuf>) -> Result<Self> {
        let file = open_append(path, "event log")?;
        Ok(Self {
            t0: Instant::now(),
            file: file.map(|f| Arc::new(StdMutex::new(BufWriter::new(f)))),
        })
    }

    pub(crate) fn write(&self, mut event: Value) {
        let Some(file) = &self.file else { return };
        if let Some(obj) = event.as_object_mut() {
            let t = (self.t0.elapsed().as_secs_f64() * 1e4).round() / 1e4;
            obj.insert("t".into(), json!(t));
        }
        let mut file = file.lock().unwrap_or_else(PoisonError::into_inner);
        if let Err(err) = writeln!(file, "{event}").and_then(|()| file.flush()) {
            warn!(%err, "cannot write the event log");
        }
    }

    /// A line for one of Bombadil's actions, on the same clock as the input events, so the
    /// events that follow it can be told apart from the next action's. `index` counts actions
    /// from 0 and `line` is the action's line in Bombadil's output.
    pub(crate) fn note_action(&self, index: usize, line: &str) {
        self.write(json!({ "kind": "action", "index": index, "line": line }));
    }
}

/// Open `path` for appending, if there is one; `what` names it in the error.
pub(crate) fn open_append(path: Option<&PathBuf>, what: &str) -> Result<Option<File>> {
    path.map(|p| {
        File::options()
            .create(true)
            .append(true)
            .open(p)
            .with_context(|| format!("cannot open {what} {}", p.display()))
    })
    .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presses_wait_until_the_gap_since_the_last_one_has_passed() {
        let mut pacer = PressPacer::default();
        let t0 = Instant::now();
        assert_eq!(pacer.wait_before(t0), Duration::ZERO);
        pacer.pressed(t0);
        assert_eq!(pacer.wait_before(t0), MIN_PRESS_GAP);
        assert_eq!(
            pacer.wait_before(t0 + Duration::from_micros(500)),
            Duration::from_micros(1500)
        );
        assert_eq!(pacer.wait_before(t0 + MIN_PRESS_GAP), Duration::ZERO);
        assert_eq!(
            pacer.wait_before(t0 + Duration::from_secs(1)),
            Duration::ZERO
        );
    }
}
