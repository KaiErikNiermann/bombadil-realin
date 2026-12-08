//! `realin doctor`: what each input route needs, whether it is there, and whether a run can
//! start.
//!
//! The static checks find each program, run it for its version and compare that with what
//! realin needs. The live probes then start each route's display, Chrome and input backend
//! for a moment, as a run would, in a folder that is kept when the probe fails.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use serde::Serialize;
use tokio::process::Command;

use crate::eis::EisPointer;
use crate::harness::{self, Browser, Desktop, DesktopOptions, DisplayServer};
use crate::health::describe_exit;
use crate::proxy::InputMode;
use crate::xinput::XTestPointer;

/// How long a program may take to print its version.
const VERSION_LIMIT: Duration = Duration::from_secs(10);

/// How long one live probe may take; Chrome's own start-up limit is longer, but a probe that
/// has not started by then would make every run wait as long.
const PROBE_LIMIT: Duration = Duration::from_secs(60);

/// The probe's window size; small, since nothing is drawn.
const PROBE_SIZE: (u16, u16) = (800, 600);

/// The first version-like number in a program's output, such as `156.0.8078.73`.
static VERSION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(\d+)\.(\d+)(?:\.(\d+))*\b").expect("version regex"));

/// What a check found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    /// Usable, with something to know.
    Warn,
    /// Not usable: the routes that need it are not ready.
    Fail,
    /// Not checked, because something it depends on failed or it was not asked for.
    Skip,
}

impl Status {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Fail => "fail",
            Self::Skip => "skip",
        }
    }
}

/// One dependency or probe.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    /// `chrome`, `bombadil`, `xvfb`, `kwin`, `dbus`, `runtime-dir`, or `probe:<route>`.
    pub name: String,
    pub status: Status,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    /// How the path was found: `option`, the variable's name (`REALIN_CHROME`), `lookup` (the
    /// project's package, then `PATH`) or `PATH`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub found_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// What realin needs of it.
    pub needs: String,
    /// What was found, or what went wrong.
    pub detail: String,
    /// The routes that need it.
    pub routes: Vec<InputMode>,
}

/// Whether one route can run.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Route {
    pub input: InputMode,
    pub ready: bool,
    /// The checks that keep it from being ready.
    pub blocked_by: Vec<String>,
}

/// Everything `realin doctor` found.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub checks: Vec<Check>,
    pub routes: Vec<Route>,
    /// Whether every checked route is ready.
    pub ready: bool,
}

/// What to check.
#[derive(Debug, Clone)]
pub struct Options {
    /// The routes to check.
    pub inputs: Vec<InputMode>,
    /// Whether to start each route for a moment.
    pub live: bool,
    pub chrome: Option<PathBuf>,
    pub bombadil: Option<PathBuf>,
    /// Where probe folders go.
    pub work_dir: PathBuf,
}

const ALL: [InputMode; 3] = [InputMode::Cdp, InputMode::X11, InputMode::Wayland];
const XVFB_ROUTES: [InputMode; 2] = [InputMode::Cdp, InputMode::X11];

/// Run every check `opts` asks for.
pub async fn run(opts: &Options) -> Report {
    let mut checks = vec![
        check_chrome(opts.chrome.as_deref()).await,
        check_bombadil(opts.bombadil.as_deref()).await,
    ];
    let wants = |routes: &[InputMode]| routes.iter().any(|r| opts.inputs.contains(r));
    if wants(&XVFB_ROUTES) {
        checks.push(check_found("xvfb", "Xvfb", &XVFB_ROUTES));
    }
    if wants(&[InputMode::Wayland]) {
        checks.push(check_kwin().await);
        checks.push(check_dbus().await);
        checks.push(check_runtime_dir());
    }
    if opts.live {
        for &input in ALL.iter().filter(|i| opts.inputs.contains(i)) {
            let probe = probe(input, &checks, opts).await;
            checks.push(probe);
        }
    }
    let routes: Vec<Route> = ALL
        .iter()
        .filter(|i| opts.inputs.contains(i))
        .map(|&input| {
            let blocked_by: Vec<String> = checks
                .iter()
                .filter(|c| c.routes.contains(&input) && c.status == Status::Fail)
                .map(|c| c.name.clone())
                .collect();
            Route {
                input,
                ready: blocked_by.is_empty(),
                blocked_by,
            }
        })
        .collect();
    Report {
        ready: routes.iter().all(|r| r.ready),
        checks,
        routes,
    }
}

fn check(name: &str, needs: &str, routes: &[InputMode]) -> Check {
    Check {
        name: name.to_owned(),
        status: Status::Ok,
        path: None,
        found_by: None,
        version: None,
        needs: needs.to_owned(),
        detail: String::new(),
        routes: routes.to_vec(),
    }
}

impl Check {
    fn fail(mut self, detail: impl Into<String>) -> Self {
        self.status = Status::Fail;
        self.detail = detail.into();
        self
    }

    fn warn(mut self, detail: impl Into<String>) -> Self {
        self.status = Status::Warn;
        self.detail = detail.into();
        self
    }
}

/// Where a program was found: the option, the variable, or a lookup on `PATH`.
fn locate(
    given: Option<&Path>,
    variable: &str,
    lookup: impl FnOnce() -> anyhow::Result<PathBuf>,
) -> anyhow::Result<(PathBuf, String)> {
    if let Some(path) = given {
        return Ok((path.to_path_buf(), "option".to_owned()));
    }
    let by = if std::env::var_os(variable).is_some() {
        variable.to_owned()
    } else {
        "lookup".to_owned()
    };
    lookup().map(|path| (path, by))
}

/// What a program's version means for realin.
enum Verdict {
    Ok(String),
    Warn(String),
    Fail(String),
}

/// Record where `found` points, run it with `--version` and let `judge` decide what the
/// version means (given the version and its numbers). The check fails when the program was not
/// found or did not print a version.
async fn check_program(
    mut c: Check,
    found: anyhow::Result<(PathBuf, String)>,
    judge: impl FnOnce(&str, &[u64]) -> Verdict,
) -> Check {
    let (path, by) = match found {
        Ok(found) => found,
        Err(err) => return c.fail(format!("{err:#}")),
    };
    (c.path, c.found_by) = (Some(path.clone()), Some(by));
    let version = match version_of(&path, "--version").await {
        Ok(version) => version,
        Err(err) => return c.fail(err),
    };
    c.version = Some(version.clone());
    let Some(numbers) = parse_version(&version) else {
        return c.warn(format!("cannot read a version from {version:?}"));
    };
    match judge(&version, &numbers) {
        Verdict::Ok(detail) => {
            c.detail = detail;
            c
        }
        Verdict::Warn(detail) => c.warn(detail),
        Verdict::Fail(detail) => c.fail(detail),
    }
}

/// `program` on `PATH`, or an error that says what to install.
fn on_path(program: &str, install: &str) -> anyhow::Result<(PathBuf, String)> {
    which::which(program)
        .map(|path| (path, "PATH".to_owned()))
        .map_err(|_| anyhow::anyhow!("{program} is not on PATH; install {install}"))
}

async fn check_chrome(given: Option<&Path>) -> Check {
    let c = check("chrome", "Chrome or Chromium that runs", &ALL);
    let found = locate(given, "REALIN_CHROME", harness::find_chrome);
    check_program(c, found, |version, _| {
        Verdict::Ok(format!("runs ({version})"))
    })
    .await
}

async fn check_bombadil(given: Option<&Path>) -> Check {
    let c = check("bombadil", "Bombadil 0.8.x", &ALL);
    let found = locate(given, "REALIN_BOMBADIL", harness::find_bombadil);
    check_program(c, found, |version, numbers| match numbers {
        [0, 8, ..] => Verdict::Ok(format!("Bombadil {version}")),
        [0, minor, ..] if *minor < 8 => Verdict::Fail(format!(
            "Bombadil {version} is older than 0.8, which realin needs (its package's peer dependency is ^0.8.1)"
        )),
        _ => Verdict::Warn(format!(
            "Bombadil {version} is newer than 0.8, the version realin was written and run against; a 0.x minor release may change how it drives Chrome"
        )),
    })
    .await
}

/// A program realin finds on `PATH` and whose version it cannot read (Xvfb has no version
/// option).
fn check_found(name: &str, program: &str, routes: &[InputMode]) -> Check {
    let mut c = check(name, &format!("{program} on PATH"), routes);
    match which::which(program) {
        Ok(path) => {
            c.path = Some(path);
            c.found_by = Some("PATH".to_owned());
            c.detail =
                format!("found; {program} reports no version, so the live probe checks it starts");
            c
        }
        Err(err) => c.fail(format!("{program} is not on PATH ({err})")),
    }
}

async fn check_kwin() -> Check {
    let c = check("kwin", "kwin_wayland 6.1 or later", &[InputMode::Wayland]);
    let found = on_path("kwin_wayland", "KWin 6.1 or later");
    check_program(c, found, |version, numbers| match numbers {
        [major, minor, ..] if (*major, *minor) >= (6, 1) => Verdict::Ok(format!("KWin {version}")),
        _ => Verdict::Fail(format!(
            "KWin {version} has no EIS interface (org.kde.KWin.EIS.RemoteDesktop), which KWin 6.1 introduced"
        )),
    })
    .await
}

async fn check_dbus() -> Check {
    let c = check("dbus", "dbus-daemon that runs", &[InputMode::Wayland]);
    let found = on_path("dbus-daemon", "D-Bus");
    check_program(c, found, |version, _| {
        Verdict::Ok(format!("D-Bus {version}"))
    })
    .await
}

fn check_runtime_dir() -> Check {
    use std::os::unix::fs::MetadataExt as _;
    let mut c = check(
        "runtime-dir",
        "XDG_RUNTIME_DIR: a folder only this user can use",
        &[InputMode::Wayland],
    );
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from) else {
        return c.fail("XDG_RUNTIME_DIR is not set; KWin puts its socket there");
    };
    c.path = Some(dir.clone());
    match std::fs::metadata(&dir) {
        Err(err) => c.fail(format!("cannot read {}: {err}", dir.display())),
        Ok(meta) if !meta.is_dir() => c.fail(format!("{} is not a folder", dir.display())),
        Ok(meta) if meta.uid() != rustix::process::getuid().as_raw() => {
            c.fail(format!("{} belongs to another user", dir.display()))
        }
        Ok(meta) if meta.mode() & 0o077 != 0 => c.warn(format!(
            "{} has mode {:o}; other users can reach KWin's socket in it",
            dir.display(),
            meta.mode() & 0o777
        )),
        Ok(_) => {
            "set, owned by this user, mode 700".clone_into(&mut c.detail);
            c
        }
    }
}

/// The numbers of the first version in `text`: `[156, 0, 8078, 73]`.
#[must_use]
pub fn parse_version(text: &str) -> Option<Vec<u64>> {
    let found = VERSION.find(text)?;
    found.as_str().split('.').map(|n| n.parse().ok()).collect()
}

/// Run `path ARG` and return the version it prints: the first version-like number on stdout,
/// else on stderr. A program that fails to run, exits non-zero or prints no version is an
/// error that says how, with its last line of error output.
async fn version_of(path: &Path, arg: &str) -> Result<String, String> {
    let child = Command::new(path)
        .arg(arg)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output();
    let out = match tokio::time::timeout(VERSION_LIMIT, child).await {
        Err(_) => {
            return Err(format!(
                "`{} {arg}` did not finish within {} s",
                path.display(),
                VERSION_LIMIT.as_secs()
            ));
        }
        Ok(Err(err)) => return Err(format!("cannot run {}: {err}", path.display())),
        Ok(Ok(out)) => out,
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let last_error = stderr.lines().rfind(|l| !l.trim().is_empty()).unwrap_or("");
    if !out.status.success() {
        return Err(format!(
            "`{} {arg}` failed ({}): {last_error}",
            path.display(),
            describe_exit(out.status)
        ));
    }
    stdout
        .lines()
        .chain(stderr.lines())
        .find_map(|line| VERSION.find(line).map(|m| m.as_str().to_owned()))
        .ok_or_else(|| format!("`{} {arg}` printed no version", path.display()))
}

/// Start `input`'s display, Chrome and input backend for a moment.
async fn probe(input: InputMode, checks: &[Check], opts: &Options) -> Check {
    let name = format!("probe:{}", input.as_str());
    let mut c = check(
        &name,
        "the display, Chrome and the input backend start",
        &[input],
    );
    let blocked: Vec<&str> = checks
        .iter()
        .filter(|c| c.routes.contains(&input) && c.status == Status::Fail)
        .map(|c| c.name.as_str())
        .collect();
    let chrome = checks
        .iter()
        .find(|c| c.name == "chrome")
        .and_then(|c| c.path.clone());
    let (false, Some(chrome)) = (!blocked.is_empty(), chrome) else {
        c.status = Status::Skip;
        c.detail = format!("not started: {} failed", blocked.join(", "));
        return c;
    };
    // A fresh folder with a random name, created owner-only and refused if the name exists,
    // so nothing another user prepares in a shared temporary folder can take the cookie or
    // Chrome's profile.
    // tempfile's folders are mode 777 less the umask unless told otherwise (3.27 `lib.rs`).
    let made = tempfile::Builder::new()
        .prefix(&format!("realin-doctor-{}-", input.as_str()))
        .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
        .tempdir_in(&opts.work_dir);
    let folder = match made {
        Ok(folder) => folder,
        Err(err) => {
            return c.fail(format!(
                "cannot create a probe folder in {}: {err}",
                opts.work_dir.display()
            ));
        }
    };
    let started = std::time::Instant::now();
    let result =
        tokio::time::timeout(PROBE_LIMIT, start_route(input, &chrome, folder.path())).await;
    if matches!(result, Ok(Ok(()))) {
        c.detail = format!("started in {:.1} s", started.elapsed().as_secs_f64());
        return c;
    }
    let dir = folder.keep();
    c.path = Some(dir.clone());
    match result {
        Ok(Err(err)) => c.fail(format!("{err:#}; logs kept in {}", dir.display())),
        _ => c.fail(format!(
            "did not start within {} s; logs kept in {}",
            PROBE_LIMIT.as_secs(),
            dir.display()
        )),
    }
}

async fn start_route(input: InputMode, chrome: &Path, dir: &Path) -> anyhow::Result<()> {
    let desktop = Desktop::start(&DesktopOptions {
        run_dir: dir,
        width: PROBE_SIZE.0,
        height: PROBE_SIZE.1,
        browser: &Browser::Chrome(chrome.to_owned()),
        serve: None,
        start_url: None,
        server: DisplayServer::for_input(input),
    })
    .await?;
    let backend = async {
        match input {
            InputMode::Cdp => Ok(()),
            InputMode::X11 => {
                let display = desktop.display().unwrap_or_default().to_owned();
                XTestPointer::connect(&display, desktop.cookie()).map(drop)
            }
            InputMode::Wayland => {
                let bus = desktop.eis_bus().unwrap_or_default().to_owned();
                EisPointer::connect(&bus).await.map(drop)
            }
        }
    }
    .await;
    desktop.stop().await;
    backend
}

/// The report as a table, one row per check, then one line per route.
#[must_use]
pub fn table(report: &Report) -> String {
    let mut table = comfy_table::Table::new();
    table.load_style(comfy_table::presets::UTF8_FULL_CONDENSED);
    table.set_content_arrangement(comfy_table::ContentArrangement::Dynamic);
    table.set_header(["check", "status", "version", "path", "needs", "detail"]);
    for c in &report.checks {
        let path = match (&c.path, &c.found_by) {
            (Some(path), Some(by)) => format!("{} ({by})", path.display()),
            (Some(path), None) => path.display().to_string(),
            (None, _) => String::new(),
        };
        table.add_row([
            c.name.clone(),
            c.status.as_str().to_owned(),
            c.version.clone().unwrap_or_default(),
            path,
            c.needs.clone(),
            c.detail.clone(),
        ]);
    }
    let routes: Vec<String> = report
        .routes
        .iter()
        .map(|r| {
            if r.ready {
                format!("{}: ready", r.input.as_str())
            } else {
                format!(
                    "{}: not ready ({})",
                    r.input.as_str(),
                    r.blocked_by.join(", ")
                )
            }
        })
        .collect();
    format!("{table}\n{}", routes.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_read_from_the_first_version_like_word() {
        assert_eq!(
            parse_version("Google Chrome 156.0.8078.73 "),
            Some(vec![156, 0, 8078, 73])
        );
        assert_eq!(parse_version("kwin 6.8.2"), Some(vec![6, 8, 2]));
        assert_eq!(parse_version("bombadil 0.8.1"), Some(vec![0, 8, 1]));
        assert_eq!(parse_version("no version"), None);
    }
}
