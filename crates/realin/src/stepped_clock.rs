//! Test fixture: run one test while its wall clock jumps.
//!
//! [`run_test`] runs a named test of this crate's test binary again, in a child process with
//! libfaketime preloaded, and while it runs moves the child's wall clock (`CLOCK_REALTIME`) by
//! an hour every [`STEP_EVERY`]: once only back, once only ahead, so the clock never reads the
//! same offset twice. The monotonic clock is left alone (`FAKETIME_DONT_FAKE_MONOTONIC`), as on
//! a machine whose clock NTP or a person sets while a run is going. A deadline taken from the
//! wall clock then never comes (back) or comes at once (ahead); one taken from `Instant` or
//! Tokio's timers does not notice.
//!
//! Needs libfaketime: `REALIN_LIBFAKETIME` names the library, otherwise the usual install path
//! is used. Without it the tests that use the fixture fail, rather than pass without checking.

use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Stdio},
    thread,
    time::{Duration, Instant},
};

/// How often the wall clock jumps.
pub const STEP_EVERY: Duration = Duration::from_millis(250);
/// How far it jumps each time, in seconds.
pub const STEP_SECS: i64 = 3600;
/// Longest a stepped test may take before it counts as hung.
const CHILD_LIMIT: Duration = Duration::from_secs(30);
/// libfaketime's thread-safe build; this crate's tests run Tokio's multi-thread runtime.
const DEFAULT_LIBRARY: &str = "/usr/lib/faketime/libfaketimeMT.so.1";

/// Which way the wall clock keeps jumping.
#[derive(Debug, Clone, Copy)]
pub enum Drift {
    Back,
    Ahead,
}

impl Drift {
    fn sign(self) -> i64 {
        match self {
            Self::Back => -1,
            Self::Ahead => 1,
        }
    }
}

fn library() -> PathBuf {
    let path = std::env::var_os("REALIN_LIBFAKETIME")
        .map_or_else(|| PathBuf::from(DEFAULT_LIBRARY), PathBuf::from);
    assert!(
        path.is_file(),
        "{} is missing: install libfaketime (Arch: pacman -S libfaketime, Debian: apt install \
         libfaketime) or set REALIN_LIBFAKETIME to the library",
        path.display()
    );
    path
}

/// Write `offset` for libfaketime to read, replacing the file whole so it never reads half.
fn set_offset(file: &Path, offset: i64) {
    let next = file.with_extension("next");
    std::fs::write(&next, format!("{offset:+}\n")).unwrap();
    std::fs::rename(&next, file).unwrap();
}

/// Run the test named `test` (its full path, `module::tests::name`) twice, under a wall clock
/// drifting back and then ahead, and panic unless exactly that test ran and passed each time.
pub fn run_test(test: &str) {
    for drift in [Drift::Back, Drift::Ahead] {
        run_test_drifting(test, drift);
    }
}

/// Kills the child when dropped, so a panic in the fixture does not leave it running.
struct KillOnDrop(Child);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

fn run_test_drifting(test: &str, drift: Drift) {
    let library = library();
    let dir = tempfile::tempdir().unwrap();
    let offsets = dir.path().join("faketime.rc");
    set_offset(&offsets, 0);
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([test, "--exact", "--include-ignored", "--test-threads=1"])
        .env("LD_PRELOAD", &library)
        .env("FAKETIME_TIMESTAMP_FILE", &offsets)
        .env("FAKETIME_NO_CACHE", "1")
        .env("FAKETIME_DONT_FAKE_MONOTONIC", "1")
        .env("REALIN_STEPPED_CLOCK", format!("{drift:?}"))
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut child = KillOnDrop(child);
    let started = Instant::now();
    let mut steps = 0;
    let status = loop {
        if let Some(status) = child.0.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > CHILD_LIMIT {
            drop(child);
            panic!(
                "{test} did not finish within {CHILD_LIMIT:?} under a stepping wall clock ({drift:?})"
            );
        }
        thread::sleep(STEP_EVERY);
        steps += 1;
        set_offset(&offsets, drift.sign() * STEP_SECS * steps);
    };
    let mut out = String::new();
    child
        .0
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    child
        .0
        .stderr
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    // A name that matches nothing runs 0 tests and exits 0, so count what ran.
    assert!(
        status.success() && out.contains("test result: ok. 1 passed"),
        "{test} under a stepping wall clock ({drift:?}, {steps} steps): {status}\n{out}"
    );
}

/// Whether this process is a child [`run_test`] started.
#[must_use]
pub fn in_child() -> bool {
    std::env::var_os("REALIN_STEPPED_CLOCK").is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Wall time minus monotonic time, in seconds: moves only when the wall clock jumps.
    fn wall_minus_monotonic(start: Instant) -> f64 {
        let wall = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs_f64();
        wall - start.elapsed().as_secs_f64()
    }

    #[test]
    #[ignore = "run by stepped_clock::run_test"]
    fn probe_sees_the_wall_clock_jump_and_the_monotonic_clock_run_on() {
        assert!(in_child(), "run this through the fixture");
        let start = Instant::now();
        let (mut low, mut high) = (f64::MAX, f64::MIN);
        while start.elapsed() < STEP_EVERY * 5 {
            let offset = wall_minus_monotonic(start);
            low = low.min(offset);
            high = high.max(offset);
            thread::sleep(Duration::from_millis(10));
        }
        // At least three jumps of an hour in the four step periods the probe watched.
        let spread = high - low;
        assert!(
            spread > 3.0 * 3600.0 - 100.0,
            "wall clock spread {spread:.0} s"
        );
    }

    #[test]
    fn the_fixture_steps_the_wall_clock_of_the_test_it_runs() {
        run_test(
            "stepped_clock::tests::probe_sees_the_wall_clock_jump_and_the_monotonic_clock_run_on",
        );
    }

    #[test]
    #[should_panic(expected = "under a stepping wall clock")]
    fn a_test_name_that_matches_nothing_fails_the_fixture() {
        run_test("stepped_clock::tests::no_such_test");
    }
}
