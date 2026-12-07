//! Summaries of run folders: the actions Bombadil took, violations, and click counts.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use anyhow::{Context, Result};
use regex::Regex;
use serde::{Deserialize, Serialize};

static ACTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^\d\d:\d\d\.\d+ (Clicking|Double-clicking|Dragging|Waiting|Typing|Pressing|Scrolling)",
    )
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
        if let Some(m) = ACTION.captures(line) {
            *summary.actions.entry(m[1].to_owned()).or_default() += 1;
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
             {\"kind\":\"cdp\",\"mode\":\"x11\",\"delivered\":false}\n",
        )
        .unwrap();
        let s = summarise(dir.path()).unwrap();
        assert_eq!(
            s.actions,
            BTreeMap::from([("Clicking".into(), 2), ("Double-clicking".into(), 1)])
        );
        assert_eq!(
            s.violations,
            BTreeMap::from([("noUncaughtExceptions".into(), 1)])
        );
        assert_eq!(s.click_details, BTreeMap::from([(1, 1), (3, 1)]));
        assert_eq!((s.dblclicks, s.undelivered), (1, 1));
        assert_eq!(s.input.as_deref(), Some("x11"));
    }

    #[test]
    fn a_folder_without_bombadil_log_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(summarise(dir.path()).is_err());
    }
}
