//! Measure when Chrome counts two presses as one multi-click on X11.
//!
//! [`measure`] starts the usual desktop (private Xvfb, headed Chrome) on a page of its own,
//! makes pairs of left clicks through XTest with a chosen gap and offset between the presses,
//! and reads back the `detail` the page saw on each `mousedown`. The second press was counted
//! when its `detail` is one more than the first's. The gap is also taken from the page's event
//! times, which Chrome derives from the X server's event times, so it is the gap Chrome
//! compared and not only the one asked for.
//!
//! The sweep: gaps in coarse steps at one point, then 1 ms steps across the boundary found,
//! then offsets along each axis at a short gap.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::harness::{Browser, Desktop, DesktopOptions, DisplayServer, check_run_dir_unused};
use crate::translate::{ScreenPoint, Step};
use crate::xinput::{Pointer, XTestPointer};

const PAGE: &str = r#"<!doctype html>
<html><head><meta charset="utf-8"><title>clicks</title>
<style>html, body { margin: 0; height: 100%; user-select: none; }</style></head>
<body>
<script>
  // Each left mousedown goes to the harness at once, numbered, with Chrome's event time.
  let seq = 0;
  const post = (body) => fetch("/__realin/log", { method: "POST", body: JSON.stringify(body), keepalive: true });
  document.addEventListener("mousedown", (e) => {
    if (e.button === 0) post({ seq: seq++, detail: e.detail, t: e.timeStamp, x: e.screenX, y: e.screenY });
  }, { capture: true });
  addEventListener("load", () => post({ ready: true }));
</script>
</body></html>
"#;

/// Coarse gaps of the first sweep, in ms.
const COARSE_GAPS: std::ops::RangeInclusive<u64> = 0..=1000;
const COARSE_STEP: u64 = 50;
/// Gap of the offset sweep: well inside any double-click interval.
const OFFSET_GAP_MS: u64 = 40;
/// Offsets of the offset sweep, along one axis at a time, in px.
const OFFSETS: std::ops::RangeInclusive<i32> = -6..=6;
/// Pause after each case. Presses in one X server millisecond share a timestamp, and Chrome
/// gives such a press the count of the one before wherever it lands (`ui/events/event.cc`,
/// `MouseEvent::GetRepeatCount`), so cases must not share one.
const BETWEEN_CASES: Duration = Duration::from_millis(30);
/// Where warm-up clicks go: away from every case's points.
const WARM_UP_POINT: ScreenPoint = (1000, 740);
/// Spacing of the points cases start from: far beyond any double-click distance, so no case
/// continues the one before.
const SPACING: i32 = 45;

/// One pair of presses: the gap between them and where the second lands from the first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Case {
    pub gap_ms: u64,
    pub dx: i32,
    pub dy: i32,
}

/// What the page saw for one [`Case`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Outcome {
    pub case: Case,
    /// The `detail` of the two `mousedown` events.
    pub details: (u32, u32),
    /// The second press continued the first's count.
    pub counted: bool,
    /// The gap between the presses by the page's event times, in ms.
    pub page_gap_ms: f64,
}

impl Outcome {
    /// Both presses had the same event time (Chrome's times are whole X server milliseconds).
    #[must_use]
    pub fn same_ms(&self) -> bool {
        self.page_gap_ms.abs() < 0.5
    }
}

/// The largest value seen counted and the smallest seen not counted.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Bracket {
    pub largest_counted: Option<f64>,
    pub smallest_not_counted: Option<f64>,
}

impl Bracket {
    /// Bracket `outcomes` by `value`.
    pub fn of<'a>(
        outcomes: impl IntoIterator<Item = &'a Outcome>,
        value: impl Fn(&Outcome) -> f64,
    ) -> Self {
        let mut bracket = Self {
            largest_counted: None,
            smallest_not_counted: None,
        };
        for o in outcomes {
            let v = value(o);
            if o.counted {
                bracket.largest_counted = Some(bracket.largest_counted.map_or(v, |m| m.max(v)));
            } else {
                bracket.smallest_not_counted =
                    Some(bracket.smallest_not_counted.map_or(v, |m| m.min(v)));
            }
        }
        bracket
    }

    /// Whether every counted value lies below every value not counted.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        match (self.largest_counted, self.smallest_not_counted) {
            (Some(c), Some(n)) => c < n,
            _ => true,
        }
    }
}

/// The measured thresholds and every case behind them.
#[derive(Debug, Clone, Serialize)]
pub struct ClickReport {
    /// By the page's gap, for presses at one point in different milliseconds.
    pub interval_ms: Bracket,
    /// Pairs at one point whose presses had the same event time, and how many of those counted.
    pub same_ms_pairs: usize,
    pub same_ms_counted: usize,
    /// By `|dx|` with `dy = 0`, at a short gap.
    pub distance_x_px: Bracket,
    /// By `|dy|` with `dx = 0`, at a short gap.
    pub distance_y_px: Bracket,
    pub outcomes: Vec<Outcome>,
}

impl ClickReport {
    /// Bracket `outcomes` into thresholds.
    #[must_use]
    pub fn from_outcomes(outcomes: Vec<Outcome>) -> Self {
        let at_one_point = || outcomes.iter().filter(|o| o.case.dx == 0 && o.case.dy == 0);
        let short = |o: &&Outcome| o.case.gap_ms == OFFSET_GAP_MS;
        Self {
            interval_ms: Bracket::of(at_one_point().filter(|o| !o.same_ms()), |o| o.page_gap_ms),
            same_ms_pairs: at_one_point().filter(|o| o.same_ms()).count(),
            same_ms_counted: at_one_point().filter(|o| o.same_ms() && o.counted).count(),
            distance_x_px: Bracket::of(
                outcomes.iter().filter(short).filter(|o| o.case.dy == 0),
                |o| f64::from(o.case.dx.abs()),
            ),
            distance_y_px: Bracket::of(
                outcomes.iter().filter(short).filter(|o| o.case.dx == 0),
                |o| f64::from(o.case.dy.abs()),
            ),
            outcomes,
        }
    }
}

/// What [`measure`] needs.
#[derive(Debug, Clone)]
pub struct ClickOptions {
    pub run_dir: PathBuf,
    pub chrome: PathBuf,
    /// How often each case is made.
    pub repeat: usize,
}

#[derive(Deserialize)]
struct PageDown {
    seq: u64,
    detail: u32,
    t: f64,
}

/// Start the desktop, sweep gaps and offsets, and bracket the thresholds.
///
/// # Errors
///
/// The desktop does not start, the page does not load, or the page does not report every press.
pub async fn measure(opts: &ClickOptions) -> Result<ClickReport> {
    check_run_dir_unused(&opts.run_dir)?;
    let pages = opts.run_dir.join("page");
    tokio::fs::create_dir_all(&pages)
        .await
        .with_context(|| format!("cannot create {}", pages.display()))?;
    tokio::fs::write(pages.join("clicks.html"), PAGE).await?;
    let desktop = Desktop::start(&DesktopOptions {
        run_dir: &opts.run_dir,
        width: 1024,
        height: 768,
        browser: &Browser::Chrome(opts.chrome.clone()),
        serve: Some(&pages),
        start_url: Some("clicks.html"),
        server: DisplayServer::Xvfb,
    })
    .await?;
    let result = sweep(&desktop, opts).await;
    desktop.stop().await;
    let report = ClickReport::from_outcomes(result?);
    tokio::fs::write(
        opts.run_dir.join("clicks.json"),
        serde_json::to_vec_pretty(&report)?,
    )
    .await?;
    Ok(report)
}

/// The pointer, the page's log and the presses made so far.
struct Session {
    pointer: XTestPointer,
    log: PathBuf,
    /// Presses the page reported before the first case (warm-up clicks).
    base: usize,
    outcomes: Vec<Outcome>,
}

async fn sweep(desktop: &Desktop, opts: &ClickOptions) -> Result<Vec<Outcome>> {
    let log = opts.run_dir.join("page-events.jsonl");
    wait_for(&log, Duration::from_secs(20), |text| {
        text.contains(r#""ready":true"#)
    })
    .await
    .context("the click page did not load")?;
    let display = desktop
        .display()
        .context("the clicks desktop runs on Xvfb")?;
    let pointer = XTestPointer::connect(display, desktop.cookie())?;
    let mut session = Session {
        pointer,
        log,
        base: 0,
        outcomes: Vec::new(),
    };
    session.warm_up().await?;

    let at_one_point = |gap_ms| Case {
        gap_ms,
        dx: 0,
        dy: 0,
    };
    let coarse = COARSE_GAPS
        .step_by(usize::try_from(COARSE_STEP)?)
        .map(at_one_point);
    let found = session.run(repeated(coarse, opts.repeat)).await?;
    let bracket = Bracket::of(found.iter().filter(|o| !o.same_ms()), |o| o.page_gap_ms);
    // 1 ms steps from half a coarse step below the boundary to half a step above it.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (low, high) = match (bracket.largest_counted, bracket.smallest_not_counted) {
        (Some(c), Some(n)) => (
            (c.max(0.0) as u64).saturating_sub(COARSE_STEP / 2),
            n as u64 + COARSE_STEP / 2,
        ),
        _ => bail!("the coarse sweep found no boundary: {bracket:?}"),
    };
    session
        .run(repeated((low..=high).map(at_one_point), opts.repeat))
        .await?;

    let offsets = OFFSETS.flat_map(|d| {
        [
            Case {
                gap_ms: OFFSET_GAP_MS,
                dx: d,
                dy: 0,
            },
            Case {
                gap_ms: OFFSET_GAP_MS,
                dx: 0,
                dy: d,
            },
        ]
    });
    session.run(repeated(offsets, opts.repeat)).await?;
    Ok(session.outcomes)
}

impl Session {
    /// Click away from the cases until the page reports a press: a page that has loaded may
    /// still miss the first presses (19 in one run) while Chrome's window becomes ready.
    async fn warm_up(&mut self) -> Result<()> {
        for _ in 0..100 {
            self.pointer.apply(Step::Move(WARM_UP_POINT))?;
            self.pointer.apply(Step::Press(1))?;
            self.pointer.apply(Step::Release(1))?;
            tokio::time::sleep(Duration::from_millis(100)).await;
            let text = tokio::fs::read_to_string(&self.log)
                .await
                .unwrap_or_default();
            let seen = downs(&text)?.len();
            if seen > 0 {
                // Let late reports of the warm-up arrive, then count them all.
                tokio::time::sleep(Duration::from_millis(600)).await;
                let text = tokio::fs::read_to_string(&self.log)
                    .await
                    .unwrap_or_default();
                self.base = downs(&text)?.len();
                return Ok(());
            }
        }
        bail!("the click page saw none of 100 warm-up clicks")
    }

    /// Make `cases`, then pair the presses the page reported for them.
    async fn run(&mut self, cases: Vec<Case>) -> Result<Vec<Outcome>> {
        let first = self.outcomes.len();
        for (i, case) in cases.iter().enumerate() {
            let (x, y) = origin(first + i);
            self.pointer.apply(Step::Move((x, y)))?;
            self.pointer.apply(Step::Press(1))?;
            self.pointer.apply(Step::Release(1))?;
            // Blocking sleeps: the gap is what is measured, so no other task may lengthen it.
            std::thread::sleep(Duration::from_millis(case.gap_ms));
            if case.dx != 0 || case.dy != 0 {
                self.pointer.apply(Step::Move((x + case.dx, y + case.dy)))?;
            }
            self.pointer.apply(Step::Press(1))?;
            self.pointer.apply(Step::Release(1))?;
            std::thread::sleep(BETWEEN_CASES);
        }
        let (from, to) = (self.base + 2 * first, self.base + 2 * (first + cases.len()));
        let text = wait_for(&self.log, Duration::from_secs(20), |text| {
            downs(text).is_ok_and(|d| d.len() >= to)
        })
        .await
        .with_context(|| format!("the page did not report {to} presses"))?;
        let made = pair(&downs(&text)?[from..to], &cases)?;
        self.outcomes.extend_from_slice(&made);
        Ok(made)
    }
}

fn repeated(cases: impl Iterator<Item = Case>, repeat: usize) -> Vec<Case> {
    cases
        .flat_map(|c| std::iter::repeat_n(c, repeat.max(1)))
        .collect()
}

/// The point the `index`th case starts from.
fn origin(index: usize) -> ScreenPoint {
    let (columns, rows) = (20, 14);
    let i = i32::try_from(index % (columns * rows)).unwrap_or(0);
    let columns = i32::try_from(columns).unwrap_or(1);
    (60 + (i % columns) * SPACING, 60 + (i / columns) * SPACING)
}

/// The page's `mousedown` reports, in the order they happened.
fn downs(log: &str) -> Result<Vec<PageDown>> {
    let mut downs: Vec<PageDown> = log
        .lines()
        .filter(|l| l.contains(r#""seq""#))
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    downs.sort_by_key(|d| d.seq);
    Ok(downs)
}

fn pair(downs: &[PageDown], cases: &[Case]) -> Result<Vec<Outcome>> {
    if downs.len() != 2 * cases.len() {
        bail!("{} presses reported for {} cases", downs.len(), cases.len());
    }
    Ok(cases
        .iter()
        .zip(downs.as_chunks::<2>().0)
        .map(|(&case, [first, second])| Outcome {
            case,
            details: (first.detail, second.detail),
            counted: second.detail == first.detail + 1,
            page_gap_ms: second.t - first.t,
        })
        .collect())
}

/// Read `path` until `done` holds for its text, or fail after `within`.
async fn wait_for(path: &Path, within: Duration, done: impl Fn(&str) -> bool) -> Result<String> {
    let deadline = tokio::time::Instant::now() + within;
    loop {
        let text = tokio::fs::read_to_string(path).await.unwrap_or_default();
        if done(&text) {
            return Ok(text);
        }
        if tokio::time::Instant::now() > deadline {
            bail!("gave up on {} after {within:?}", path.display());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(gap_ms: u64, dx: i32, counted: bool) -> Outcome {
        Outcome {
            case: Case { gap_ms, dx, dy: 0 },
            details: (1, if counted { 2 } else { 1 }),
            counted,
            #[allow(clippy::cast_precision_loss)]
            page_gap_ms: gap_ms as f64,
        }
    }

    #[test]
    fn brackets_split_counted_from_not_counted() {
        let report = ClickReport::from_outcomes(vec![
            outcome(100, 0, true),
            outcome(499, 0, true),
            outcome(501, 0, false),
            outcome(OFFSET_GAP_MS, 2, true),
            outcome(OFFSET_GAP_MS, -3, false),
        ]);
        assert_eq!(report.interval_ms.largest_counted, Some(499.0));
        assert_eq!(report.interval_ms.smallest_not_counted, Some(501.0));
        assert_eq!(report.distance_x_px.largest_counted, Some(2.0));
        assert_eq!(report.distance_x_px.smallest_not_counted, Some(3.0));
        assert!(report.interval_ms.is_clean());
    }

    #[test]
    fn an_overlap_is_not_clean() {
        let b = Bracket::of(&[outcome(400, 0, false), outcome(450, 0, true)], |o| {
            o.page_gap_ms
        });
        assert!(!b.is_clean());
    }

    #[test]
    fn presses_pair_in_page_order_and_a_missing_one_is_an_error() {
        let log = r#"{"ready":true}
{"seq":1,"detail":2,"t":130.0,"x":0,"y":0}
{"seq":0,"detail":1,"t":100.0,"x":0,"y":0}
"#;
        let downs = downs(log).unwrap();
        let case = Case {
            gap_ms: 30,
            dx: 0,
            dy: 0,
        };
        let made = pair(&downs, &[case]).unwrap();
        assert!(made[0].counted);
        assert!((made[0].page_gap_ms - 30.0).abs() < f64::EPSILON);
        assert!(pair(&downs[..1], &[case]).is_err());
    }

    #[test]
    fn case_origins_are_far_apart() {
        let points: Vec<_> = (0..300).map(origin).collect();
        for w in points.windows(2) {
            let (a, b) = (w[0], w[1]);
            assert!(
                (a.0 - b.0).abs() >= SPACING || (a.1 - b.1).abs() >= SPACING,
                "{a:?} {b:?}"
            );
        }
    }
}
