//! A run's input events, each with the Bombadil action it belongs to.
//!
//! Three files of a run folder are joined:
//!
//! - `bombadil.log`: Bombadil's actions in order, each with its time since the test started.
//! - `input.jsonl`: the input events the proxy carried out. Bombadil prints an action when it
//!   picks it and only then sends its input (`strategy.rs` and `runner.rs` in Bombadil 0.8.1), and
//!   the harness writes a `kind: "action"` line into this file as each action line arrives, on
//!   the events' own clock. An event then belongs to the last action line above it.
//! - `trace.bin`: Bombadil's states. Action `i` was picked on state `i`, and state `i + 1` records
//!   it with the points it aimed at.
//!
//! Runs from before the action lines are joined by time instead (see [`Attribution`]).

use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::report;

/// How events were given their actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Attribution {
    /// From the action lines the harness wrote into `input.jsonl` as the run went: exact.
    Marked,
    /// From the action times in `bombadil.log`, for runs from before the action lines. The two
    /// clocks are lined up at the first action with input, so an event that came unusually soon
    /// after its action can be put on the one before.
    Estimated,
    /// There were no actions, or no events, to join.
    None,
}

/// One of Bombadil's actions.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Action {
    /// Position among the run's actions, from 0; also the trace state it was picked on.
    pub index: usize,
    /// Seconds since Bombadil's test started, by its clock.
    pub at_s: f64,
    /// The verb (`Clicking`), or a custom action's name with `()`.
    pub name: String,
    /// The action's line in `bombadil.log`, without its time.
    pub text: String,
    /// The points it aimed at, from the trace: a click's point, a scroll's origin, a drag's start
    /// and end.
    pub points: Vec<[f64; 2]>,
    /// The URL of the state it was picked on, from the trace.
    pub url: Option<String>,
    /// Properties violated in the state it led to, from the trace.
    pub violations: Vec<String>,
    /// How many input events belong to it.
    pub events: usize,
}

/// One input event the proxy carried out, as `input.jsonl` has it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    /// Position among the run's input events, from 0.
    pub seq: usize,
    /// The index of the action it belongs to.
    pub action: Option<usize>,
    /// Seconds since the proxy started.
    pub t: f64,
    /// The CDP method without its `Input.` domain: `dispatchMouseEvent`, `dispatchKeyEvent`,
    /// `insertText`.
    pub method: String,
    /// The CDP event type: `mouseMoved`, `mousePressed`, `rawKeyDown`, `char`, ...
    #[serde(rename = "type")]
    pub kind: Option<String>,
    /// The point in CSS pixels of the page, for mouse events.
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub button: Option<String>,
    pub click_count: Option<u64>,
    pub delta_x: Option<f64>,
    pub delta_y: Option<f64>,
    pub key: Option<String>,
    pub code: Option<String>,
    pub text: Option<String>,
    /// Where on the screen the input route put the pointer.
    pub screen_x: Option<f64>,
    pub screen_y: Option<f64>,
    /// The point asked for, when it was off the screen and moved onto it.
    pub clamped: Option<String>,
    /// Pointer or key steps the input route made for it.
    pub steps: Option<u64>,
    /// Whether the page saw it in time; `None` on the `cdp` route, which does not wait.
    pub delivered: Option<bool>,
    pub waited_ms: Option<f64>,
    /// A `char` event the input route had nothing to do for (its key press types the text).
    pub swallowed: bool,
    /// The text the input route typed, when it differs from the text asked for.
    pub inserted: Option<String>,
    /// Why the input route could not carry it out.
    pub error: Option<String>,
    /// Whether it went to Chrome over CDP instead.
    pub fell_back: bool,
}

/// A run's actions and events, joined.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunEvents {
    pub attribution: Attribution,
    pub actions: Vec<Action>,
    pub events: Vec<Event>,
}

/// The parts of a trace state's metadata used here.
#[derive(Deserialize)]
struct StateMeta {
    action: Option<Value>,
    #[serde(default)]
    state: StateInfo,
    #[serde(default)]
    violations: Vec<Violation>,
}

#[derive(Default, Deserialize)]
struct StateInfo {
    url: Option<String>,
}

#[derive(Deserialize)]
struct Violation {
    name: String,
}

/// One line of `input.jsonl`, as far as it is read here.
#[derive(Deserialize)]
struct LogLine {
    kind: Option<String>,
    #[serde(default)]
    t: f64,
    index: Option<usize>,
    method: Option<String>,
    #[serde(default)]
    params: Value,
    screen: Option<[f64; 2]>,
    clamped: Option<[f64; 2]>,
    steps: Option<u64>,
    delivered: Option<bool>,
    waited_ms: Option<f64>,
    #[serde(default)]
    swallowed: bool,
    inserted: Option<String>,
    error: Option<String>,
    #[serde(default)]
    fell_back: bool,
}

/// Read and join a run folder's actions and events.
///
/// # Errors
///
/// `bombadil.log` cannot be read, or a line of `input.jsonl` is not JSON. A missing
/// `input.jsonl` or `trace.bin` leaves out what they hold; a trace that cannot be read is
/// reported as a warning.
pub fn load(run_dir: &Path) -> Result<RunEvents> {
    let log = run_dir.join("bombadil.log");
    let log =
        std::fs::read_to_string(&log).with_context(|| format!("cannot read {}", log.display()))?;
    let mut actions: Vec<Action> = log
        .lines()
        .filter_map(report::parse_action)
        .enumerate()
        .map(|(index, a)| Action {
            index,
            at_s: a.at_s,
            name: a.name,
            text: a.text.to_owned(),
            points: Vec::new(),
            url: None,
            violations: Vec::new(),
            events: 0,
        })
        .collect();
    add_trace(&run_dir.join("trace.bin"), &mut actions);

    let (mut events, marks) = read_input(&run_dir.join("input.jsonl"))?;
    let attribution = if events.is_empty() || actions.is_empty() {
        Attribution::None
    } else if marks {
        Attribution::Marked
    } else {
        estimate(&actions, &mut events);
        Attribution::Estimated
    };
    for event in &events {
        if let Some(action) = event.action.and_then(|i| actions.get_mut(i)) {
            action.events += 1;
        }
    }
    Ok(RunEvents {
        attribution,
        actions,
        events,
    })
}

/// Give each action its points, URL and violations from the trace, when there is one.
fn add_trace(path: &Path, actions: &mut [Action]) {
    if !path.exists() {
        return;
    }
    let states = match bombadil_trace::open_trace::<StateMeta>(path) {
        Ok(reader) => reader.without_payloads(),
        Err(err) => {
            tracing::warn!("cannot read {}: {err:#}", path.display());
            return;
        }
    };
    for state in states {
        let mut state = match state {
            Ok(state) => state,
            Err(err) => {
                tracing::warn!("{} ends early: {err:#}", path.display());
                return;
            }
        };
        // State i is the one action i was picked on; state i + 1 records the action and what
        // it led to.
        if let Some(action) = actions.get_mut(state.index) {
            action.url = state.metadata.state.url.take();
        }
        if let Some(action) = state.index.checked_sub(1).and_then(|i| actions.get_mut(i)) {
            action.points = state
                .metadata
                .action
                .as_ref()
                .map(points_of)
                .unwrap_or_default();
            action.violations = state
                .metadata
                .violations
                .into_iter()
                .map(|v| v.name)
                .collect();
        }
    }
}

/// The points an action in the trace aimed at, such as `{"Click": {"point": {"x", "y"}}}`.
fn points_of(action: &Value) -> Vec<[f64; 2]> {
    let Some(fields) = action
        .as_object()
        .and_then(|a| a.values().next())
        .and_then(Value::as_object)
    else {
        return Vec::new();
    };
    ["point", "origin", "from", "to"]
        .iter()
        .filter_map(|name| {
            let p = fields.get(*name)?;
            Some([p.get("x")?.as_f64()?, p.get("y")?.as_f64()?])
        })
        .collect()
}

/// The input events of `input.jsonl`, joined to the action lines in it, and whether it has any.
fn read_input(path: &Path) -> Result<(Vec<Event>, bool)> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok((Vec::new(), false)),
        Err(err) => return Err(err).with_context(|| format!("cannot read {}", path.display())),
    };
    let mut events = Vec::new();
    let mut action = None;
    let mut marks = false;
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let line: LogLine = serde_json::from_str(line)
            .with_context(|| format!("bad line in {}: {line}", path.display()))?;
        match line.kind.as_deref() {
            Some("action") => {
                marks = true;
                action = line.index;
            }
            // `bidi` lines carry the CDP event each BiDi action amounts to, in the same fields.
            Some("cdp" | "bidi") => {
                let event = event_of(events.len(), action, line);
                events.push(event);
            }
            _ => {}
        }
    }
    Ok((events, marks))
}

fn event_of(seq: usize, action: Option<usize>, line: LogLine) -> Event {
    let p = &line.params;
    let text = |name: &str| p.get(name).and_then(Value::as_str).map(str::to_owned);
    let number = |name: &str| p.get(name).and_then(Value::as_f64);
    let method = line.method.unwrap_or_default();
    Event {
        seq,
        action,
        t: line.t,
        method: method
            .strip_prefix("Input.")
            .map_or_else(|| method.clone(), str::to_owned),
        kind: text("type"),
        x: number("x"),
        y: number("y"),
        button: text("button"),
        click_count: p.get("clickCount").and_then(Value::as_u64),
        delta_x: number("deltaX"),
        delta_y: number("deltaY"),
        key: text("key"),
        code: text("code"),
        text: text("text"),
        screen_x: line.screen.map(|s| s[0]),
        screen_y: line.screen.map(|s| s[1]),
        clamped: line.clamped.map(|[x, y]| format!("{x}, {y}")),
        steps: line.steps,
        delivered: line.delivered,
        waited_ms: line.waited_ms,
        swallowed: line.swallowed,
        inserted: line.inserted,
        error: line.error,
        fell_back: line.fell_back,
    }
}

/// Join events to actions by time, for a run without action lines.
///
/// The proxy's clock starts at some unknown time against Bombadil's: `t = at_s + offset`, up to
/// the few milliseconds each action takes to reach the proxy. An event goes to the last action
/// that started at or before it. The offset is searched for around the one that lines the first
/// event up with the first action that sends input, and the offset kept is the middle of the
/// widest run of offsets under which the most actions look right (see [`fits`]).
fn estimate(actions: &[Action], events: &mut [Event]) {
    // Offsets tried, from 100 ms before the first guess to 20 ms after it, 0.5 ms apart.
    const STEP_S: f64 = 5e-4;
    const BEFORE: i32 = 200;
    const AFTER: i32 = 40;
    let Some(first) = actions.iter().find(|a| sends_input(&a.name)) else {
        return;
    };
    let starts: Vec<f64> = actions.iter().map(|a| a.at_s).collect();
    let guess = events[0].t - first.at_s;
    let scores: Vec<(f64, usize)> = (-BEFORE..=AFTER)
        .map(|k| {
            let offset = guess + f64::from(k) * STEP_S;
            assign(&starts, offset, events);
            (offset, fits(actions, events))
        })
        .collect();
    let best = scores.iter().map(|&(_, s)| s).max().unwrap_or(0);
    // The widest run of best offsets; its middle is the furthest from both kinds of mistake.
    let mut widest = (0, 0);
    let mut i = 0;
    while i < scores.len() {
        if scores[i].1 == best {
            let j = scores[i..].iter().take_while(|&&(_, s)| s == best).count();
            if j > widest.1 - widest.0 {
                widest = (i, i + j);
            }
            i += j;
        } else {
            i += 1;
        }
    }
    assign(&starts, scores[(widest.0 + widest.1 - 1) / 2].0, events);
}

fn assign(starts: &[f64], offset: f64, events: &mut [Event]) {
    for e in events {
        let n = starts.partition_point(|s| s + offset <= e.t);
        e.action = n.checked_sub(1);
    }
}

/// Whether a built-in action sends input through the proxy; the others (going back, waiting,
/// custom actions that run in the page) send none.
fn sends_input(name: &str) -> bool {
    starts_with(name).is_some()
}

/// The event types an action's input starts with.
fn starts_with(name: &str) -> Option<&'static [&'static str]> {
    match name {
        "Clicking" | "Double-clicking" | "Dragging" => Some(&["mouseMoved", "mousePressed"]),
        "Scrolling" => Some(&["mouseMoved", "mouseWheel"]),
        "Pressing" => Some(&["rawKeyDown", "keyDown"]),
        // Text is typed with `Input.insertText` (no type), or key by key.
        "Typing" => Some(&["", "rawKeyDown", "keyDown", "char"]),
        _ => None,
    }
}

/// The most mouse button presses and key presses an action's input has.
fn presses_at_most(name: &str) -> (usize, usize) {
    match name {
        "Clicking" | "Dragging" => (1, 0),
        "Double-clicking" => (2, 0),
        "Pressing" => (0, 1),
        "Typing" => (0, usize::MAX),
        _ => (0, 0),
    }
}

/// How many actions look right with the events as assigned: an action that sends input has
/// events, they start as that action's input does and have no more presses than it makes, and
/// an action that sends none has none.
fn fits(actions: &[Action], events: &[Event]) -> usize {
    // Per action: its first event, mouse presses and key presses.
    let mut seen: Vec<(Option<&Event>, usize, usize)> = vec![(None, 0, 0); actions.len()];
    for e in events {
        let Some(slot) = e.action.and_then(|i| seen.get_mut(i)) else {
            continue;
        };
        slot.0.get_or_insert(e);
        match e.kind.as_deref() {
            Some("mousePressed") => slot.1 += 1,
            Some("rawKeyDown" | "keyDown") => slot.2 += 1,
            _ => {}
        }
    }
    actions
        .iter()
        .zip(seen)
        .filter(|(a, (first, mouse, keys))| {
            let (most_mouse, most_keys) = presses_at_most(&a.name);
            let starts_right = match (starts_with(&a.name), first) {
                (Some(types), Some(e)) => types.contains(&e.kind.as_deref().unwrap_or("")),
                (None, None) => true,
                _ => false,
            };
            starts_right && *mouse <= most_mouse && *keys <= most_keys
        })
        .count()
}

/// The columns of [`Event`] as a CSV or table row, with the action's line beside its index.
#[must_use]
pub fn columns() -> [&'static str; 14] {
    [
        "action",
        "action_text",
        "seq",
        "t",
        "method",
        "type",
        "x",
        "y",
        "detail",
        "screen",
        "steps",
        "delivered",
        "waited_ms",
        "notes",
    ]
}

/// One event as the cells of [`columns`].
#[must_use]
pub fn row(event: &Event, actions: &[Action]) -> [String; 14] {
    let show = |v: Option<String>| v.unwrap_or_default();
    let num = |v: Option<f64>| v.map(|v| v.to_string()).unwrap_or_default();
    let action = event.action.and_then(|i| actions.get(i));
    let detail = [
        event.button.clone(),
        event.click_count.map(|c| format!("clickCount {c}")),
        event.key.as_ref().map(|k| format!("key {k:?}")),
        event.text.as_ref().map(|t| format!("text {t:?}")),
        event
            .delta_x
            .zip(event.delta_y)
            .map(|(x, y)| format!("delta {x}, {y}")),
    ];
    let notes = [
        event.clamped.as_ref().map(|c| format!("clamped from {c}")),
        event.swallowed.then(|| "swallowed".to_owned()),
        event.inserted.as_ref().map(|t| format!("inserted {t:?}")),
        event.fell_back.then(|| "fell back".to_owned()),
        event.error.as_ref().map(|e| format!("error: {e}")),
    ];
    let join = |parts: &[Option<String>]| {
        parts
            .iter()
            .flatten()
            .cloned()
            .collect::<Vec<_>>()
            .join("; ")
    };
    [
        event.action.map(|i| i.to_string()).unwrap_or_default(),
        action.map(|a| a.text.clone()).unwrap_or_default(),
        event.seq.to_string(),
        event.t.to_string(),
        event.method.clone(),
        show(event.kind.clone()),
        num(event.x),
        num(event.y),
        join(&detail),
        event
            .screen_x
            .zip(event.screen_y)
            .map(|(x, y)| format!("{x}, {y}"))
            .unwrap_or_default(),
        event.steps.map(|s| s.to_string()).unwrap_or_default(),
        event.delivered.map(|d| d.to_string()).unwrap_or_default(),
        num(event.waited_ms),
        join(&notes),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "00:00.000 Clicking <li> (x: 10.0, y: 20.0)\n\
                       00:00.050 Waiting\n\
                       00:00.100 Pressing a (code: 65)\n";

    fn cdp(t: f64, method: &str, params: &str) -> String {
        format!(
            "{{\"kind\":\"cdp\",\"mode\":\"x11\",\"t\":{t},\"method\":\"Input.{method}\",\"params\":{params},\"delivered\":true,\"waited_ms\":1.5}}\n"
        )
    }

    fn mark(t: f64, index: usize) -> String {
        format!("{{\"kind\":\"action\",\"t\":{t},\"index\":{index},\"line\":\"x\"}}\n")
    }

    fn events_of(input: &str) -> RunEvents {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("bombadil.log"), LOG).unwrap();
        std::fs::write(dir.path().join("input.jsonl"), input).unwrap();
        load(dir.path()).unwrap()
    }

    fn input(marks: bool) -> String {
        let m = |t, i| if marks { mark(t, i) } else { String::new() };
        [
            "{\"kind\":\"calibration\",\"t\":1.0}\n".to_owned(),
            m(2.0, 0),
            cdp(
                2.003,
                "dispatchMouseEvent",
                r#"{"type":"mousePressed","x":10.0,"y":20.0,"button":"left","clickCount":1}"#,
            ),
            cdp(
                2.004,
                "dispatchMouseEvent",
                r#"{"type":"mouseReleased","x":10.0,"y":20.0,"button":"left","clickCount":1}"#,
            ),
            m(2.05, 1),
            m(2.1, 2),
            cdp(
                2.105,
                "dispatchKeyEvent",
                r#"{"type":"rawKeyDown","key":"a","code":"KeyA"}"#,
            ),
            cdp(
                2.106,
                "dispatchKeyEvent",
                r#"{"type":"keyUp","key":"a","code":"KeyA"}"#,
            ),
        ]
        .concat()
    }

    #[test]
    fn events_belong_to_the_action_line_above_them() {
        let run = events_of(&input(true));
        assert_eq!(run.attribution, Attribution::Marked);
        let owners: Vec<_> = run.events.iter().map(|e| e.action).collect();
        assert_eq!(owners, [Some(0), Some(0), Some(2), Some(2)]);
        let counts: Vec<_> = run.actions.iter().map(|a| a.events).collect();
        assert_eq!(counts, [2, 0, 2]);
        let e = &run.events[0];
        assert_eq!(
            (e.method.as_str(), e.kind.as_deref(), e.x, e.click_count),
            (
                "dispatchMouseEvent",
                Some("mousePressed"),
                Some(10.0),
                Some(1)
            )
        );
    }

    #[test]
    fn a_run_without_action_lines_is_joined_by_time() {
        let run = events_of(&input(false));
        assert_eq!(run.attribution, Attribution::Estimated);
        let owners: Vec<_> = run.events.iter().map(|e| e.action).collect();
        assert_eq!(owners, [Some(0), Some(0), Some(2), Some(2)]);
    }

    #[test]
    fn trace_actions_give_their_points() {
        let click =
            serde_json::json!({"Click": {"fingerprint": {}, "point": {"x": 1.0, "y": 2.0}}});
        let drag = serde_json::json!({"MouseDrag": {"from": {"x": 1.0, "y": 2.0}, "to": {"x": 3.0, "y": 4.0}, "steps": 8, "delay_millis": 20}});
        assert_eq!(points_of(&click), [[1.0, 2.0]]);
        assert_eq!(points_of(&drag), [[1.0, 2.0], [3.0, 4.0]]);
        assert_eq!(points_of(&serde_json::json!("Wait")), [] as [[f64; 2]; 0]);
    }

    #[test]
    fn a_row_names_the_action_and_the_event() {
        let run = events_of(&input(true));
        let cells = row(&run.events[2], &run.actions);
        assert_eq!(cells[0], "2");
        assert_eq!(cells[1], "Pressing a (code: 65)");
        assert_eq!(cells[8], "key \"a\"");
        assert_eq!(cells[11], "true");
    }
}
