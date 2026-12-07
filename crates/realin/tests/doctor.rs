//! `realin doctor` against stub dependencies: each check reports what is missing, too old or
//! broken, and the exit code says whether every checked route is ready.

mod support;

use std::time::Duration;

use serde_json::Value;
use support::Sandbox;

const LIMIT: Duration = Duration::from_secs(60);

/// `realin doctor --json ARGS` with the stub Chrome; the exit code and the parsed report.
fn doctor(sandbox: &Sandbox, args: &[&str]) -> (Option<i32>, Value) {
    let chrome = sandbox.bin("chrome").display().to_string();
    let mut all = vec!["doctor", "--json", "--chrome", &chrome];
    all.extend_from_slice(args);
    let out = sandbox.realin(&all, LIMIT);
    let report = serde_json::from_str(&out.stdout)
        .unwrap_or_else(|err| panic!("doctor printed no JSON ({err}); stderr:\n{}", out.stderr));
    (out.code, report)
}

fn check<'a>(report: &'a Value, name: &str) -> &'a Value {
    report["checks"]
        .as_array()
        .and_then(|checks| checks.iter().find(|c| c["name"] == name))
        .unwrap_or_else(|| panic!("no check {name} in {report:#}"))
}

fn route<'a>(report: &'a Value, input: &str) -> &'a Value {
    report["routes"]
        .as_array()
        .and_then(|routes| routes.iter().find(|r| r["input"] == input))
        .unwrap_or_else(|| panic!("no route {input} in {report:#}"))
}

fn all_stubs() -> Sandbox {
    Sandbox::with(&["Xvfb", "chrome", "bombadil", "kwin_wayland", "dbus-daemon"])
}

#[test]
fn nothing_installed_fails_every_route_and_names_what_is_missing() {
    let sandbox = Sandbox::with(&[]);
    let out = sandbox.realin(&["doctor", "--json", "--no-live"], LIMIT);
    assert_eq!(out.code, Some(1), "stderr:\n{}", out.stderr);
    let report: Value = serde_json::from_str(&out.stdout).expect("JSON report");
    for name in ["chrome", "bombadil", "xvfb", "kwin", "dbus"] {
        assert_eq!(check(&report, name)["status"], "fail", "{name}: {report:#}");
    }
    for input in ["cdp", "x11", "wayland"] {
        assert_eq!(route(&report, input)["ready"], false, "{report:#}");
    }
    assert!(
        check(&report, "xvfb")["detail"]
            .as_str()
            .is_some_and(|d| d.contains("Xvfb is not on PATH")),
        "{report:#}"
    );
}

#[test]
fn supported_versions_make_every_route_ready_without_a_warning() {
    let sandbox = all_stubs();
    let (code, report) = doctor(&sandbox, &["--no-live"]);
    assert_eq!(code, Some(0), "{report:#}");
    assert_eq!(report["ready"], true, "{report:#}");
    assert_eq!(check(&report, "bombadil")["version"], "0.8.1", "{report:#}");
    assert_eq!(check(&report, "kwin")["version"], "6.8.2", "{report:#}");
    assert_eq!(
        check(&report, "chrome")["version"],
        "156.0.8078.73",
        "{report:#}"
    );
    let noisy: Vec<&Value> = report["checks"]
        .as_array()
        .expect("checks")
        .iter()
        .filter(|c| c["status"] != "ok")
        .collect();
    assert!(noisy.is_empty(), "{noisy:#?}");
}

#[test]
fn a_bombadil_older_than_0_8_fails_every_route() {
    let mut sandbox = all_stubs();
    sandbox.set("STUB_BOMBADIL_VERSION", "0.7.2");
    let (code, report) = doctor(&sandbox, &["--no-live"]);
    assert_eq!(code, Some(1), "{report:#}");
    let bombadil = check(&report, "bombadil");
    assert_eq!(bombadil["status"], "fail", "{report:#}");
    assert!(
        bombadil["detail"]
            .as_str()
            .is_some_and(|d| d.contains("older than 0.8")),
        "{report:#}"
    );
    assert_eq!(
        route(&report, "x11")["blockedBy"],
        serde_json::json!(["bombadil"])
    );
}

#[test]
fn a_bombadil_newer_than_0_8_is_a_warning_and_not_a_failure() {
    let mut sandbox = all_stubs();
    sandbox.set("STUB_BOMBADIL_VERSION", "0.9.0");
    let (code, report) = doctor(&sandbox, &["--no-live"]);
    assert_eq!(code, Some(0), "{report:#}");
    assert_eq!(check(&report, "bombadil")["status"], "warn", "{report:#}");
}

#[test]
fn a_kwin_without_eis_blocks_only_the_wayland_route() {
    let mut sandbox = all_stubs();
    sandbox.set("STUB_KWIN_VERSION", "6.0.5");
    let (code, report) = doctor(&sandbox, &["--no-live"]);
    assert_eq!(code, Some(1), "{report:#}");
    assert_eq!(check(&report, "kwin")["status"], "fail", "{report:#}");
    assert_eq!(
        route(&report, "wayland")["blockedBy"],
        serde_json::json!(["kwin"])
    );
    assert_eq!(route(&report, "x11")["ready"], true, "{report:#}");
    let (code, report) = doctor(&sandbox, &["--no-live", "--input", "x11"]);
    assert_eq!(code, Some(0), "{report:#}");
    assert!(
        report["checks"]
            .as_array()
            .expect("checks")
            .iter()
            .all(|c| c["name"] != "kwin"),
        "an x11-only check looked at KWin: {report:#}"
    );
}

#[test]
fn a_chrome_that_cannot_run_is_reported_with_its_error() {
    let mut sandbox = all_stubs();
    sandbox.set("STUB_CHROME", "fail");
    let (code, report) = doctor(&sandbox, &["--no-live"]);
    assert_eq!(code, Some(1), "{report:#}");
    let detail = check(&report, "chrome")["detail"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    assert!(
        detail.contains("exit code 127") && detail.contains("libnss3.so"),
        "{detail}"
    );
}

#[test]
fn live_probes_start_cdp_and_keep_the_logs_of_an_x11_probe_that_fails() {
    let sandbox = all_stubs();
    let (code, report) = doctor(&sandbox, &["--input", "cdp", "--input", "x11"]);
    assert_eq!(code, Some(1), "{report:#}");
    assert_eq!(check(&report, "probe:cdp")["status"], "ok", "{report:#}");
    assert_eq!(route(&report, "cdp")["ready"], true, "{report:#}");
    let x11 = check(&report, "probe:x11");
    assert_eq!(x11["status"], "fail", "{report:#}");
    assert!(
        x11["detail"]
            .as_str()
            .is_some_and(|d| d.contains("cannot open X display")),
        "{report:#}"
    );
    let kept = std::path::Path::new(x11["path"].as_str().expect("the kept folder"));
    let mode = std::os::unix::fs::PermissionsExt::mode(
        &kept.metadata().expect("kept folder").permissions(),
    );
    assert_eq!(mode & 0o777, 0o700, "{} is not owner-only", kept.display());
    assert!(
        kept.join("chrome.log").is_file(),
        "{} was not kept",
        kept.display()
    );
    assert!(
        kept.join("xvfb.log").is_file(),
        "{} has no xvfb.log",
        kept.display()
    );
}

#[test]
fn a_probe_is_skipped_when_a_dependency_it_needs_failed() {
    let mut sandbox = all_stubs();
    sandbox.set("STUB_KWIN_VERSION", "6.0.5");
    let (code, report) = doctor(&sandbox, &["--input", "wayland"]);
    assert_eq!(code, Some(1), "{report:#}");
    let probe = check(&report, "probe:wayland");
    assert_eq!(probe["status"], "skip", "{report:#}");
    assert!(
        probe["detail"]
            .as_str()
            .is_some_and(|d| d.contains("kwin failed")),
        "{report:#}"
    );
}
