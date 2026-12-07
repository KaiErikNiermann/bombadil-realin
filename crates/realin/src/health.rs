//! What went wrong in a run apart from the test itself: a dependency that exited, input that
//! could not be carried out, a run that tested nothing.
//!
//! Every part of a run records into one [`Problems`]; the run ends up in `run.json` with the list,
//! and a fatal problem makes `realin run` exit with the harness's code instead of Bombadil's.

use std::path::{Path, PathBuf};
use std::process::ExitStatus;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::Serialize;

/// Lines of a dependency's log quoted in an error.
const TAIL_LINES: usize = 8;

/// One thing that went wrong.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Problem {
    /// Which part failed: `chrome`, `xvfb`, `kwin`, `dbus`, `bombadil`, `input`, `proxy`,
    /// `pages` or `run`.
    pub source: String,
    pub message: String,
    /// Whether the run's result cannot be trusted because of it.
    pub fatal: bool,
    /// Seconds into the run when it was first seen.
    pub at_s: f64,
    /// How many times it was seen.
    pub count: u64,
    /// The log that says more, when there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub log: Option<PathBuf>,
}

/// The problems of one run, shared by the parts that find them.
#[derive(Debug, Clone)]
pub struct Problems {
    started: Instant,
    list: Arc<Mutex<Vec<Problem>>>,
}

impl Default for Problems {
    fn default() -> Self {
        Self {
            started: Instant::now(),
            list: Arc::default(),
        }
    }
}

impl Problems {
    /// Record a problem; the same source and message again only counts up.
    pub fn record(
        &self,
        source: &str,
        message: impl Into<String>,
        fatal: bool,
        log: Option<&Path>,
    ) {
        let message = message.into();
        let at_s = (self.started.elapsed().as_secs_f64() * 10.0).round() / 10.0;
        let mut list = self
            .list
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(seen) = list
            .iter_mut()
            .find(|p| p.source == source && p.message == message)
        {
            seen.count += 1;
            seen.fatal |= fatal;
            return;
        }
        list.push(Problem {
            source: source.to_owned(),
            message,
            fatal,
            at_s,
            count: 1,
            log: log.map(Path::to_path_buf),
        });
    }

    /// Every problem so far, in the order first seen.
    #[must_use]
    pub fn snapshot(&self) -> Vec<Problem> {
        self.list
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Whether any problem so far is fatal.
    #[must_use]
    pub fn any_fatal(&self) -> bool {
        self.snapshot().iter().any(|p| p.fatal)
    }
}

/// `exit code N` or `signal SIGSEGV`, for a message.
#[must_use]
pub fn describe_exit(status: ExitStatus) -> String {
    use std::os::unix::process::ExitStatusExt as _;
    match (status.code(), status.signal()) {
        (Some(code), _) => format!("exit code {code}"),
        (None, Some(signal)) => format!("signal {}", signal_name(signal)),
        (None, None) => "an unknown status".to_owned(),
    }
}

/// The usual name of a Linux signal number, such as `SIGSEGV` for 11.
#[must_use]
pub fn signal_name(signal: i32) -> String {
    let name = match signal {
        1 => "SIGHUP",
        2 => "SIGINT",
        3 => "SIGQUIT",
        4 => "SIGILL",
        5 => "SIGTRAP",
        6 => "SIGABRT",
        7 => "SIGBUS",
        8 => "SIGFPE",
        9 => "SIGKILL",
        11 => "SIGSEGV",
        13 => "SIGPIPE",
        14 => "SIGALRM",
        15 => "SIGTERM",
        _ => return format!("{signal}"),
    };
    name.to_owned()
}

/// The last lines of `log`, indented, or `None` when it is missing or empty.
#[must_use]
pub fn log_tail(log: &Path) -> Option<String> {
    let text = std::fs::read_to_string(log).ok()?;
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let tail = &lines[lines.len().saturating_sub(TAIL_LINES)..];
    if tail.is_empty() {
        return None;
    }
    Some(
        tail.iter()
            .map(|line| format!("  {line}"))
            .collect::<Vec<_>>()
            .join("\n"),
    )
}

/// `what` followed by the last lines of `log`, when it has any.
#[must_use]
pub fn with_log(what: &str, log: Option<&Path>) -> String {
    match log.and_then(|log| log_tail(log).map(|tail| (log, tail))) {
        Some((log, tail)) => format!("{what}; last lines of {}:\n{tail}", log.display()),
        None => what.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::process::ExitStatusExt as _;

    #[test]
    fn a_repeated_problem_counts_up_and_keeps_its_first_time() {
        let problems = Problems::default();
        problems.record("input", "lost", false, None);
        problems.record("input", "lost", true, None);
        problems.record("chrome", "exited", true, None);
        let list = problems.snapshot();
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].count, list[0].fatal), (2, true));
        assert!(problems.any_fatal());
    }

    #[test]
    fn exits_are_described_by_code_or_by_signal_name() {
        assert_eq!(describe_exit(ExitStatus::from_raw(1 << 8)), "exit code 1");
        assert_eq!(describe_exit(ExitStatus::from_raw(11)), "signal SIGSEGV");
        assert_eq!(describe_exit(ExitStatus::from_raw(64)), "signal 64");
    }

    #[test]
    fn a_log_is_quoted_by_its_last_lines_and_a_missing_one_is_left_out() {
        let dir = tempfile::tempdir().expect("temporary folder");
        let log = dir.path().join("x.log");
        let text = (1..=20).fold(String::new(), |text, n| text + &format!("line {n}\n\n"));
        std::fs::write(&log, text).expect("log");
        let message = with_log("X exited", Some(&log));
        assert!(
            message.contains("line 20") && message.contains("line 13"),
            "{message}"
        );
        assert!(!message.contains("line 12\n"), "{message}");
        assert_eq!(
            with_log("X exited", Some(&dir.path().join("none.log"))),
            "X exited"
        );
    }
}
