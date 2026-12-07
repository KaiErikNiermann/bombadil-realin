//! Summaries of run folders: the actions Bombadil took, violations, and click counts.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{Context, Result};
use regex::Regex;
use serde::{Deserialize, Serialize};

/// An action line of Bombadil 0.8.1's log: the time since the test started, as
/// `bombadil-schema`'s `format_duration` writes it (`mm:ss.mmm`, with `hh:` in front from the
/// first hour on), then a built-in action's verb, as its `render.rs` prints it (both scroll
/// directions count as `Scrolling`), or a custom action's `name(arguments)`.
static ACTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^(?:(\d\d):)?(\d\d):(\d\d\.\d+) ((?:(Going back|Going forward|Reloading page|",
        r"Waiting|Double-clicking|Clicking|Typing|Pressing|Scrolling|Setting file input|",
        r"Dragging|Setting viewport)|([A-Za-z_$][\w$]*)\().*)$",
    ))
    .expect("valid regex")
});
static VIOLATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\w+) was violated:").expect("valid regex"));

/// One run folder's summary.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSummary {
    pub name: String,
    /// `cdp` or `x11`, from the proxy's event log; `None` if it logged no mouse event.
    pub input: Option<String>,
    /// Bombadil actions by the verb its log prints (`Clicking`, `Double-clicking`, ...).
    pub actions: BTreeMap<String, u64>,
    /// Violation reports per property.
    pub violations: BTreeMap<String, u64>,
    /// `click` events the page reported, by `event.detail`.
    pub click_details: BTreeMap<u64, u64>,
    /// `dblclick` events the page reported.
    pub dblclicks: u64,
    /// Injected mouse events the page did not see in time.
    pub undelivered: u64,
    /// Events that could not be carried out on the input route and went to Chrome over CDP.
    pub fell_back: u64,
}

#[derive(Deserialize)]
struct PageBatch {
    events: Vec<PageEvent>,
}

#[derive(Deserialize)]
struct PageEvent {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    detail: u64,
}

#[derive(Deserialize)]
struct InputEvent {
    mode: Option<String>,
    delivered: Option<bool>,
    #[serde(default)]
    fell_back: bool,
}

/// One action line of Bombadil's log.
#[derive(Debug, Clone, PartialEq)]
pub struct ActionLine<'a> {
    /// Seconds since the test started, by Bombadil's clock.
    pub at_s: f64,
    /// The line without its time, such as `Clicking <li> (x: 200.0, y: 176.0)`.
    pub text: &'a str,
    /// The verb (`Clicking`), or a custom action's name with `()` (`holdDrag()`).
    pub name: String,
}

/// The action on `line` from Bombadil's output, if it is an action line.
#[must_use]
pub fn parse_action(line: &str) -> Option<ActionLine<'_>> {
    let m = ACTION.captures(line)?;
    let number = |i: usize| m.get(i).map_or(Ok(0.0), |g| g.as_str().parse::<f64>());
    let at_s = number(1).ok()? * 3600.0 + number(2).ok()? * 60.0 + number(3).ok()?;
    // A custom action runs in the page, so its input never passes through realin; the `()`
    // marks it as one in the report.
    let name = match (m.get(5), m.get(6)) {
        (Some(verb), _) => verb.as_str().to_owned(),
        (None, Some(custom)) => format!("{}()", custom.as_str()),
        (None, None) => unreachable!("the regex matches one of its two groups"),
    };
    Some(ActionLine {
        at_s,
        text: m.get(4).map_or("", |g| g.as_str()),
        name,
    })
}

/// Summarise one run folder.
///
/// # Errors
///
/// `bombadil.log` is missing or a JSON line does not parse.
pub fn summarise(run_dir: &Path) -> Result<RunSummary> {
    let mut summary = RunSummary {
        name: run_dir
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
        ..RunSummary::default()
    };
    let log = run_dir.join("bombadil.log");
    let log =
        std::fs::read_to_string(&log).with_context(|| format!("cannot read {}", log.display()))?;
    for line in log.lines() {
        if let Some(action) = parse_action(line) {
            *summary.actions.entry(action.name).or_default() += 1;
        } else if let Some(m) = VIOLATION.captures(line) {
            *summary.violations.entry(m[1].to_owned()).or_default() += 1;
        }
    }
    for line in read_lines(&run_dir.join("page-events.jsonl"))? {
        let batch: PageBatch =
            serde_json::from_str(&line).with_context(|| format!("bad page event line: {line}"))?;
        for event in batch.events {
            match event.kind.as_str() {
                "click" => *summary.click_details.entry(event.detail).or_default() += 1,
                "dblclick" => summary.dblclicks += 1,
                _ => {}
            }
        }
    }
    for line in read_lines(&run_dir.join("input.jsonl"))? {
        let event: InputEvent =
            serde_json::from_str(&line).with_context(|| format!("bad input event line: {line}"))?;
        if event.mode.is_some() {
            summary.input = event.mode;
        }
        summary.undelivered += u64::from(event.delivered == Some(false));
        summary.fell_back += u64::from(event.fell_back);
    }
    Ok(summary)
}

fn read_lines(path: &PathBuf) -> Result<Vec<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(text
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(str::to_owned)
            .collect()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(err) => Err(err).with_context(|| format!("cannot read {}", path.display())),
    }
}

/// Render summaries as a text table, one row per run.
#[must_use]
pub fn table(summaries: &[RunSummary]) -> String {
    fn fmt<K: std::fmt::Display>(map: &BTreeMap<K, u64>) -> String {
        if map.is_empty() {
            return "none".into();
        }
        map.iter()
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
            .join(", ")
    }
    let mut table = comfy_table::Table::new();
    table.load_style(comfy_table::presets::UTF8_FULL_CONDENSED);
    table.set_header([
        "run",
        "input",
        "actions",
        "violations",
        "clicks by detail",
        "dblclick",
        "undelivered",
        "fell back to CDP",
    ]);
    for s in summaries {
        table.add_row([
            s.name.clone(),
            s.input.clone().unwrap_or_else(|| "?".into()),
            fmt(&s.actions),
            fmt(&s.violations),
            fmt(&s.click_details),
            s.dblclicks.to_string(),
            s.undelivered.to_string(),
            s.fell_back.to_string(),
        ]);
    }
    table.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarises_a_run_folder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("bombadil.log"),
            "00:00.199 Double-clicking <li> (x: 200.0, y: 176.0)\n\
             00:00.275 Clicking <li> (x: 200.0, y: 176.0)\n\
             00:00.290 Going back\n\
             00:00.295 holdDrag(475, 352, 466, 692, 6, 400, false)\n\
             00:00.300 settle()\n\
             \n\
             noUncaughtExceptions was violated:\n\
             00:00.310 Clicking <li> (x: 200.0, y: 120.0)\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("page-events.jsonl"),
            "{\"events\":[{\"type\":\"click\",\"detail\":1},{\"type\":\"click\",\"detail\":3}]}\n\
             {\"events\":[{\"type\":\"dblclick\",\"detail\":2},{\"type\":\"mousedown\",\"detail\":1}]}\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("input.jsonl"),
            "{\"kind\":\"calibration\"}\n\
             {\"kind\":\"cdp\",\"mode\":\"x11\",\"delivered\":true}\n\
             {\"kind\":\"cdp\",\"mode\":\"x11\",\"delivered\":false}\n\
             {\"kind\":\"cdp\",\"mode\":\"x11\",\"error\":\"lost\",\"fell_back\":true}\n",
        )
        .unwrap();
        let s = summarise(dir.path()).unwrap();
        assert_eq!(
            s.actions,
            BTreeMap::from([
                ("Clicking".into(), 2),
                ("Double-clicking".into(), 1),
                ("Going back".into(), 1),
                ("holdDrag()".into(), 1),
                ("settle()".into(), 1),
            ])
        );
        assert_eq!(
            s.violations,
            BTreeMap::from([("noUncaughtExceptions".into(), 1)])
        );
        assert_eq!(s.click_details, BTreeMap::from([(1, 1), (3, 1)]));
        assert_eq!((s.dblclicks, s.undelivered, s.fell_back), (1, 1, 1));
        assert_eq!(s.input.as_deref(), Some("x11"));
    }

    #[test]
    fn actions_after_the_first_hour_are_counted() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("bombadil.log"),
            "59:59.990 Clicking <li> (x: 1.0, y: 2.0)\n01:00:00.004 Typing \"a\"\n",
        )
        .unwrap();
        let s = summarise(dir.path()).unwrap();
        assert_eq!(
            s.actions,
            BTreeMap::from([("Clicking".into(), 1), ("Typing".into(), 1)])
        );
    }

    #[test]
    fn an_action_line_gives_its_time_text_and_name() {
        let a = parse_action("01:02:03.250 holdDrag(1, 2)").unwrap();
        assert_eq!(
            (a.at_s, a.text, a.name.as_str()),
            (3723.25, "holdDrag(1, 2)", "holdDrag()")
        );
        let a = parse_action("00:01.500 Pressing a (code: 65)").unwrap();
        assert_eq!((a.at_s, a.name.as_str()), (1.5, "Pressing"));
        assert_eq!(parse_action("noUncaughtExceptions was violated:"), None);
    }

    #[test]
    fn a_folder_without_bombadil_log_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(summarise(dir.path()).is_err());
    }
}
