//! Fault injection: a dependency of `realin run` fails in one way, and the run must say so.
//!
//! The stubs (see `support`) stand in for Xvfb, Chrome, Bombadil, `kwin_wayland` and
//! `dbus-daemon`, so these tests need none of them installed.

mod support;

use std::time::Duration;

use support::{Sandbox, problems_from};

/// realin's exit code when the harness, not the test, failed.
const EXIT_HARNESS: i32 = 3;
/// Long enough for every stubbed run; far shorter than Chrome's 90 s start-up limit and the stub
/// Bombadil's sleep, so a run that waits for either instead of noticing the failure fails here.
const LIMIT: Duration = Duration::from_secs(40);

fn cdp_sandbox() -> Sandbox {
    Sandbox::with(&["Xvfb", "chrome", "bombadil"])
}

#[test]
fn an_xvfb_that_fails_at_start_is_reported_with_its_error() {
    let mut sandbox = cdp_sandbox();
    sandbox.set("STUB_XVFB", "fail");
    let out = sandbox.run("cdp", LIMIT);
    assert_eq!(out.code, Some(EXIT_HARNESS), "stderr:\n{}", out.stderr);
    assert!(
        out.stderr.contains("Xvfb exited"),
        "stderr:\n{}",
        out.stderr
    );
    assert!(
        out.stderr.contains("exit code 1"),
        "stderr:\n{}",
        out.stderr
    );
    assert!(
        out.stderr
            .contains("Cannot establish any listening sockets"),
        "stderr:\n{}",
        out.stderr
    );
}

#[test]
fn a_chrome_that_exits_at_start_fails_the_run_at_once_with_its_error() {
    let mut sandbox = cdp_sandbox();
    sandbox.set("STUB_CHROME", "fail");
    let out = sandbox.run("cdp", LIMIT);
    assert_eq!(out.code, Some(EXIT_HARNESS), "stderr:\n{}", out.stderr);
    assert!(
        out.stderr
            .contains("Chrome exited before opening its debugging port"),
        "stderr:\n{}",
        out.stderr
    );
    assert!(
        out.stderr.contains("exit code 127"),
        "stderr:\n{}",
        out.stderr
    );
    assert!(out.stderr.contains("libnss3.so"), "stderr:\n{}", out.stderr);
}

/// A dependency that dies during the run: the run stops Bombadil, fails, and names the culprit.
fn dies_mid_run(stub: &str, source: &str, name: &str) {
    let mut sandbox = cdp_sandbox();
    let mark = sandbox.path().join("bombadil-stopped");
    sandbox
        .set(stub, "die-after:2")
        .set("STUB_BOMBADIL_SLEEP", "120")
        .set("STUB_MARK", &mark.display().to_string());
    let out = sandbox.run("cdp", LIMIT);
    assert_eq!(out.code, Some(EXIT_HARNESS), "stderr:\n{}", out.stderr);
    assert!(
        out.stderr
            .contains(&format!("{name} exited during the run")),
        "stderr:\n{}",
        out.stderr
    );
    assert!(mark.exists(), "Bombadil was not stopped with SIGTERM");
    let run = sandbox.run_json();
    let problems = problems_from(&run, source);
    assert_eq!(problems.len(), 1, "run.json: {run:#}");
    assert_eq!(problems[0]["fatal"], true, "run.json: {run:#}");
    assert_eq!(run["failed"], true, "run.json: {run:#}");
}

#[test]
fn a_chrome_that_dies_during_the_run_stops_the_run_and_is_named() {
    dies_mid_run("STUB_CHROME", "chrome", "Chrome");
}

#[test]
fn an_xvfb_that_dies_during_the_run_stops_the_run_and_is_named() {
    dies_mid_run("STUB_XVFB", "xvfb", "Xvfb");
}

#[test]
fn a_bombadil_killed_by_a_signal_is_reported_by_the_signal() {
    let mut sandbox = cdp_sandbox();
    sandbox.set("STUB_BOMBADIL", "segv");
    let out = sandbox.run("cdp", LIMIT);
    assert_eq!(out.code, Some(EXIT_HARNESS), "stderr:\n{}", out.stderr);
    assert!(
        out.stderr.contains("Bombadil was killed by signal SIGSEGV"),
        "stderr:\n{}",
        out.stderr
    );
    let run = sandbox.run_json();
    assert_eq!(
        problems_from(&run, "bombadil").len(),
        1,
        "run.json: {run:#}"
    );
}

#[test]
fn a_run_with_no_actions_keeps_bombadils_code_and_warns() {
    let mut sandbox = cdp_sandbox();
    sandbox.set("STUB_BOMBADIL", "none");
    let out = sandbox.run("cdp", LIMIT);
    assert_eq!(out.code, Some(0), "stderr:\n{}", out.stderr);
    assert!(
        out.stderr.contains("Bombadil made no actions"),
        "stderr:\n{}",
        out.stderr
    );
    let run = sandbox.run_json();
    let problems = problems_from(&run, "bombadil");
    assert_eq!(problems.len(), 1, "run.json: {run:#}");
    assert_eq!(problems[0]["fatal"], false, "run.json: {run:#}");
    assert_eq!(run["failed"], false, "run.json: {run:#}");
}

#[test]
fn a_healthy_stub_run_reports_no_problems() {
    let sandbox = cdp_sandbox();
    let out = sandbox.run("cdp", LIMIT);
    assert_eq!(out.code, Some(0), "stderr:\n{}", out.stderr);
    let run = sandbox.run_json();
    assert_eq!(run["problems"], serde_json::json!([]), "run.json: {run:#}");
    assert_eq!(run["failed"], false, "run.json: {run:#}");
}

#[test]
fn a_kwin_that_exits_at_start_is_reported_with_its_log() {
    let sandbox = Sandbox::with(&["chrome", "bombadil", "kwin_wayland", "dbus-daemon"]);
    let out = sandbox.run("wayland", LIMIT);
    assert_eq!(out.code, Some(EXIT_HARNESS), "stderr:\n{}", out.stderr);
    assert!(
        out.stderr.contains("kwin_wayland exited during startup"),
        "stderr:\n{}",
        out.stderr
    );
    assert!(
        out.stderr.contains("exit code 1"),
        "stderr:\n{}",
        out.stderr
    );
    assert!(
        out.stderr.contains("Failed to create the virtual backend"),
        "stderr:\n{}",
        out.stderr
    );
}

#[test]
fn a_dbus_daemon_that_fails_is_reported_with_its_error() {
    let mut sandbox = Sandbox::with(&["chrome", "bombadil", "kwin_wayland", "dbus-daemon"]);
    sandbox.set("STUB_DBUS", "fail");
    let out = sandbox.run("wayland", LIMIT);
    assert_eq!(out.code, Some(EXIT_HARNESS), "stderr:\n{}", out.stderr);
    assert!(
        out.stderr.contains("dbus-daemon exited"),
        "stderr:\n{}",
        out.stderr
    );
    assert!(
        out.stderr.contains("Failed to start message bus"),
        "stderr:\n{}",
        out.stderr
    );
}

#[test]
fn a_missing_xvfb_is_named_with_what_to_install() {
    let sandbox = Sandbox::with(&["chrome", "bombadil"]);
    let out = sandbox.run("cdp", LIMIT);
    assert_eq!(out.code, Some(EXIT_HARNESS), "stderr:\n{}", out.stderr);
    assert!(
        out.stderr.contains("cannot start Xvfb"),
        "stderr:\n{}",
        out.stderr
    );
    assert!(
        out.stderr.contains("realin doctor"),
        "stderr:\n{}",
        out.stderr
    );
}
