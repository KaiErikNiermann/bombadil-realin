//! One Bombadil test against headed Chrome on a private Xvfb display, through the proxy.
//!
//! Both input modes use the same display, browser, proxy and spec; they differ only in
//! whether mouse events reach Chrome over CDP or through the X server. A run writes
//! `bombadil.log`, `trace.bin`, `input.jsonl`, `chrome.log`, `run.json` and, when pages post
//! to the event sink, `page-events.jsonl` into its run folder, and each started program's
//! error output into its own log (`xvfb.log`, `kwin.log`, `dbus.log`).
//!
//! While Bombadil runs, the harness watches Chrome, the display server and the proxy; when one
//! of them exits, it records the problem in `run.json`, stops Bombadil and fails the run.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::post;
use serde::Serialize;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::process::{Child, Command};
use tower_http::services::ServeDir;
use tracing::{info, warn};

use crate::bidi;
use crate::health::{Problem, Problems, describe_exit, signal_name, with_log};
use crate::options::TimeLimit;
use crate::proxy::{self, InputMode, ProxyConfig};
use crate::report::{self, RunSummary};
use crate::xinput::XCookie;

/// The path pages post JSON lines to, when the harness serves them.
pub const EVENT_SINK_PATH: &str = "/__realin/log";

/// Everything one run needs.
#[derive(Debug, Clone)]
pub struct RunOptions {
    /// An absolute URL, or with `serve`, a path under the served folder.
    pub url: String,
    /// A folder to serve over HTTP for the test, with the event sink.
    pub serve: Option<PathBuf>,
    pub spec: PathBuf,
    pub input: InputMode,
    pub time_limit: TimeLimit,
    pub run_dir: PathBuf,
    pub width: u16,
    pub height: u16,
    pub exit_on_violation: bool,
    pub bombadil: PathBuf,
    pub browser: Browser,
    /// Passed to `bombadil browser test-external` (`bombadil bidi test-external` for Firefox)
    /// before the URL and spec.
    pub bombadil_args: Vec<String>,
}

/// The browser a run drives, with its binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Browser {
    /// Chrome or Chromium, over CDP through [`proxy`].
    Chrome(PathBuf),
    /// Firefox, over WebDriver BiDi through [`bidi`]; needs a Bombadil with `bidi test-external`
    /// (not in a release yet).
    Firefox(PathBuf),
}

impl Browser {
    /// The browser's name in `run.json` and messages.
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::Chrome(_) => "chrome",
            Self::Firefox(_) => "firefox",
        }
    }
}

/// What a run left behind, also written to `run.json` in the run folder.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunOutcome {
    pub run_dir: PathBuf,
    /// `chrome` or `firefox`.
    pub browser: &'static str,
    pub input: InputMode,
    pub url: String,
    pub spec: PathBuf,
    /// Bombadil's exit code (128 plus the signal's number when a signal ended it).
    pub exit_code: i32,
    pub duration_s: f64,
    pub summary: RunSummary,
    /// Whether a fatal problem makes the result untrustworthy; `realin run` then exits 3.
    pub failed: bool,
    /// What went wrong apart from the test itself, in the order first seen.
    pub problems: Vec<Problem>,
}

/// How long Chrome may take to open its debugging port.
///
/// Measured on GitHub's 4-vCPU Ubuntu runners, three cold Chromes started at once took 2.7 to
/// 34.7 s (six runners); a 20 s limit failed the e2e test on one of them.
const CHROME_START_LIMIT: Duration = Duration::from_secs(90);

/// How often the harness checks that Chrome, the display server and the proxy still run.
const WATCH_INTERVAL: Duration = Duration::from_millis(200);

/// How long a stopped program may take to exit after SIGTERM before it is killed.
const STOP_GRACE: Duration = Duration::from_secs(5);

/// Points a failure to start a dependency at the command that lists them all.
const DOCTOR_HINT: &str = "`realin doctor` checks what each input route needs";

/// Find a Chrome or Chromium binary: `REALIN_CHROME`, then the usual names on `PATH`.
///
/// # Errors
///
/// None is installed.
pub fn find_chrome() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("REALIN_CHROME") {
        return Ok(path.into());
    }
    [
        "google-chrome-stable",
        "google-chrome",
        "chromium",
        "chromium-browser",
    ]
    .into_iter()
    .find_map(|name| which::which(name).ok())
    .context("no Chrome or Chromium found on PATH; set REALIN_CHROME or pass --chrome")
}

/// Find a Firefox binary: `REALIN_FIREFOX`, then `firefox` on `PATH`.
///
/// # Errors
///
/// None is installed.
pub fn find_firefox() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("REALIN_FIREFOX") {
        return Ok(path.into());
    }
    which::which("firefox")
        .context("no Firefox found on PATH; set REALIN_FIREFOX or pass --firefox")
}

/// Find Bombadil's native binary: `REALIN_BOMBADIL`, then the npm package in the current
/// project (see [`find_in_project`]), then `bombadil` on `PATH`.
///
/// # Errors
///
/// None is found, or the project's copy is not safe to run.
pub fn find_bombadil() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("REALIN_BOMBADIL") {
        return Ok(path.into());
    }
    let package_binary = Path::new("node_modules/@antithesishq/bombadil/binaries")
        .join(format!("bombadil-linux-{}", bombadil_arch()));
    if let Some(found) = find_in_project(&std::env::current_dir()?, &package_binary) {
        return check_safe_to_run(&found, rustix::process::getuid().as_raw());
    }
    which::which("bombadil").context(
        "no Bombadil found: install @antithesishq/bombadil, set REALIN_BOMBADIL or pass --bombadil",
    )
}

/// Look for `relative` under the project that `start` is in: the nearest folder at or
/// above `start` with a `package.json`. Folders above that root, which may be writable by
/// others, are never searched, and outside any project nothing is found.
#[must_use]
pub fn find_in_project(start: &Path, relative: &Path) -> Option<PathBuf> {
    let root = start
        .ancestors()
        .find(|dir| dir.join("package.json").is_file())?;
    // node_modules may sit in a folder between `start` and the root (a workspace package).
    start
        .ancestors()
        .take_while(|dir| dir.starts_with(root))
        .map(|dir| dir.join(relative))
        .find(|candidate| candidate.is_file())
}

/// Resolve `path` through its symlinks and refuse it unless no other user can have planted
/// it or swap it between this check and its execution (see [`check_chain`], from `/`).
///
/// # Errors
///
/// The path cannot be resolved, or the file or a folder above it fails the check.
pub fn check_safe_to_run(path: &Path, uid: u32) -> Result<PathBuf> {
    let real = std::fs::canonicalize(path)
        .with_context(|| format!("cannot resolve {}", path.display()))?;
    check_chain(&real, Path::new("/"), uid)?;
    Ok(real)
}

/// Check the folders from `top` down to `real` and `real` itself: each must belong to `uid`
/// or root and be writable by nobody else. The walk ends early at the first folder that
/// only its owner can enter (no execute bit for group or others, such as a home folder
/// with mode 700): nobody else can reach anything below it.
///
/// # Errors
///
/// An item fails the check or cannot be read.
pub fn check_chain(real: &Path, top: &Path, uid: u32) -> Result<()> {
    use std::os::unix::fs::MetadataExt as _;
    let chain: Vec<&Path> = real
        .ancestors()
        .take_while(|p| p.starts_with(top))
        .collect();
    for item in chain.into_iter().rev() {
        let meta =
            std::fs::metadata(item).with_context(|| format!("cannot read {}", item.display()))?;
        let refuse = if meta.uid() != uid && meta.uid() != 0 {
            "is owned by another user"
        } else if meta.mode() & 0o022 != 0 {
            "is writable by group or others"
        } else if meta.is_dir() && meta.mode() & 0o011 == 0 {
            return Ok(());
        } else {
            continue;
        };
        bail!(
            "{} (on the path of {}) {refuse}; refusing to run it (set REALIN_BOMBADIL to override)",
            item.display(),
            real.display()
        );
    }
    Ok(())
}

fn bombadil_arch() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    }
}

/// Run one test and return Bombadil's exit code with the run's summary and problems.
///
/// A dependency that exits during the run, or real input that cannot be carried out, is a
/// fatal problem: Bombadil is stopped and the outcome is marked failed.
///
/// # Errors
///
/// Xvfb, Chrome, the servers or Bombadil could not be started.
pub async fn run(opts: &RunOptions) -> Result<RunOutcome> {
    check_run_dir_unused(&opts.run_dir)?;
    tokio::fs::create_dir_all(&opts.run_dir)
        .await
        .with_context(|| format!("cannot create run folder {}", opts.run_dir.display()))?;
    let started = Instant::now();
    let problems = Problems::default();

    let mut desktop = Desktop::start(&DesktopOptions {
        run_dir: &opts.run_dir,
        width: opts.width,
        height: opts.height,
        browser: &opts.browser,
        serve: opts.serve.as_deref(),
        start_url: None,
        server: DisplayServer::for_input(opts.input),
    })
    .await?;
    let result = async {
        let url = resolve_url(&opts.url, desktop.pages_addr())?;
        let config = ProxyConfig {
                upstream: SocketAddr::from((Ipv4Addr::LOCALHOST, desktop.browser_port)),
                mode: opts.input,
                display: desktop.display().map(str::to_owned),
                event_log: Some(opts.run_dir.join("input.jsonl")),
                cookie: desktop.cookie().cloned(),
                eis_bus: desktop.eis_bus().map(str::to_owned),
                page_events: Some(opts.run_dir.join("page-events.jsonl")),
                problems: problems.clone(),
            };
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let proxy = match opts.browser {
            Browser::Chrome(_) => proxy::start(config, listener).await?,
            Browser::Firefox(_) => bidi::start(config, listener).await?,
        };
        info!(screen = %desktop.describe(), input = opts.input.as_str(), run_dir = %opts.run_dir.display(), "starting bombadil");
        let (stop_tx, stop_rx) = tokio::sync::oneshot::channel();
        let mut stop_tx = Some(stop_tx);
        let proxy_url = proxy.url();
        let mut actions = 0;
        let bombadil = run_bombadil(opts, &url, &proxy_url, stop_rx, |line| {
            if report::parse_action(line).is_some() {
                proxy.note_action(actions, line);
                actions += 1;
            }
        });
        let mut bombadil = Box::pin(bombadil);
        let mut watch = tokio::time::interval(WATCH_INTERVAL);
        let end = loop {
            tokio::select! {
                end = &mut bombadil => break end,
                _ = watch.tick() => {
                    for (source, message, log) in desktop.exited() {
                        problems.record(source, message, true, log.as_deref());
                    }
                    if proxy.finished() {
                        problems.record("proxy", "the proxy stopped during the run", true, None);
                    }
                    if problems.any_fatal() && let Some(tx) = stop_tx.take() {
                        warn!("stopping Bombadil: the run can no longer be trusted");
                        let _ = tx.send(());
                    }
                }
            }
        };
        drop(bombadil);
        proxy.shutdown().await;
        Ok::<_, anyhow::Error>((end?, url))
    }
    .await;
    desktop.stop().await;
    let (end, url) = result?;
    note_bombadil_end(&problems, end.status, end.stopped);

    let summary = report::summarise(&opts.run_dir)?;
    note_summary(&problems, &summary);
    let problems = problems.snapshot();
    let outcome = RunOutcome {
        run_dir: opts.run_dir.clone(),
        browser: opts.browser.name(),
        input: opts.input,
        url,
        spec: opts.spec.clone(),
        exit_code: exit_code_of(end.status),
        duration_s: (started.elapsed().as_secs_f64() * 10.0).round() / 10.0,
        summary,
        failed: problems.iter().any(|p| p.fatal),
        problems,
    };
    tokio::fs::write(
        opts.run_dir.join("run.json"),
        serde_json::to_vec_pretty(&outcome)?,
    )
    .await?;
    Ok(outcome)
}

/// Bombadil's exit code, or 128 plus the signal's number when a signal ended it, as shells do.
fn exit_code_of(status: ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt as _;
    status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0))
}

/// Record how Bombadil ended when that was not by itself and with a code.
fn note_bombadil_end(problems: &Problems, status: ExitStatus, stopped: bool) {
    use std::os::unix::process::ExitStatusExt as _;
    if stopped {
        problems.record(
            "bombadil",
            "Bombadil was stopped early because of the problems above",
            false,
            None,
        );
    } else if let Some(signal) = status.signal() {
        problems.record(
            "bombadil",
            format!("Bombadil was killed by signal {}", signal_name(signal)),
            true,
            None,
        );
    }
}

/// Record what the run's summary shows went wrong: no actions, events the page did not see.
fn note_summary(problems: &Problems, summary: &RunSummary) {
    if summary.actions.values().sum::<u64>() == 0 {
        problems.record(
            "bombadil",
            "Bombadil made no actions in the run, so it tested nothing; see bombadil.log",
            false,
            None,
        );
    }
    if summary.undelivered > 0 {
        problems.record(
            "input",
            format!(
                "{} injected events were not seen by the page within {} s; see `delivered` in input.jsonl",
                summary.undelivered,
                proxy::WAIT_TIMEOUT.as_secs()
            ),
            false,
            None,
        );
    }
}

/// Refuse a run folder that already holds files: the event logs are appended to, so a
/// second run in the same folder would mix its counts with the first's.
///
/// # Errors
///
/// The folder exists and is not empty, or cannot be read.
pub fn check_run_dir_unused(run_dir: &Path) -> Result<()> {
    match std::fs::read_dir(run_dir) {
        Ok(mut entries) => {
            if entries.next().is_some() {
                bail!(
                    "run folder {} already holds a run; pass another --name or delete it",
                    run_dir.display()
                );
            }
            Ok(())
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err).with_context(|| format!("cannot read {}", run_dir.display())),
    }
}

/// Resolve the start URL against the page server, when there is one.
///
/// # Errors
///
/// A relative URL with nothing serving it.
pub fn resolve_url(url: &str, pages: Option<SocketAddr>) -> Result<String> {
    if url.contains("://") {
        return Ok(url.to_owned());
    }
    match pages {
        Some(addr) => Ok(format!("http://{addr}/{}", url.trim_start_matches('/'))),
        None => bail!("{url:?} is not an absolute URL; give one, or --serve a folder it is in"),
    }
}

fn free_port() -> Result<u16> {
    Ok(std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?
        .local_addr()?
        .port())
}

/// A child process in its own process group, stopped as a group.
struct Group {
    child: Child,
    /// The program's name in messages, such as `Xvfb`.
    name: &'static str,
    /// The part of the run it is in `run.json`, such as `xvfb`.
    source: &'static str,
    /// Where its error output goes.
    log: Option<PathBuf>,
}

impl Group {
    fn new(child: Child, name: &'static str, source: &'static str, log: Option<PathBuf>) -> Self {
        Self {
            child,
            name,
            source,
            log,
        }
    }

    /// How it exited, once it has.
    fn exited(&mut self) -> Option<ExitStatus> {
        self.child.try_wait().ok().flatten()
    }

    /// `NAME WHAT (STATUS)`, with the last lines of its log.
    fn failure(&self, what: &str, status: ExitStatus) -> String {
        with_log(
            &format!("{} {what} ({})", self.name, describe_exit(status)),
            self.log.as_deref(),
        )
    }

    async fn stop(&mut self) {
        if self.child.try_wait().ok().flatten().is_some() {
            return;
        }
        let pid = self
            .child
            .id()
            .and_then(|id| i32::try_from(id).ok())
            .and_then(rustix::process::Pid::from_raw);
        if let Some(pid) = pid {
            let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::TERM);
            if tokio::time::timeout(Duration::from_secs(5), self.child.wait())
                .await
                .is_ok()
            {
                return;
            }
            warn!(name = self.name, "did not stop on SIGTERM; killing it");
            let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
        }
        let _ = self.child.kill().await;
    }
}

/// Which display server a [`Desktop`] runs Chrome on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DisplayServer {
    /// Xvfb, for CDP and XTest input.
    Xvfb,
    /// A nested KWin on a virtual output, for EIS input.
    Kwin,
}

impl DisplayServer {
    /// The display server an input mode needs: KWin for `wayland`, Xvfb otherwise.
    #[must_use]
    pub fn for_input(input: InputMode) -> Self {
        match input {
            InputMode::Wayland => Self::Kwin,
            InputMode::Cdp | InputMode::X11 => Self::Xvfb,
        }
    }
}

/// What a [`Desktop`] starts.
pub(crate) struct DesktopOptions<'a> {
    pub run_dir: &'a Path,
    pub width: u16,
    pub height: u16,
    pub browser: &'a Browser,
    /// A folder to serve, with the event sink, into `page-events.jsonl` in the run folder.
    pub serve: Option<&'a Path>,
    /// The page Chrome opens, a path under `serve` or an absolute URL (default: a blank page).
    pub start_url: Option<&'a str>,
    pub server: DisplayServer,
}

/// The screen Chrome draws on.
#[allow(clippy::large_enum_variant, reason = "one per run")]
enum Screen {
    /// Without an auth file Xvfb lets every local user read the screen and inject input, so
    /// the display takes a random cookie from an owner-only file in the run folder.
    X11 {
        xvfb: Xvfb,
        cookie: XCookie,
    },
    Wayland(NestedKwin),
}

impl Screen {
    async fn start(opts: &DesktopOptions<'_>) -> Result<Self> {
        match opts.server {
            DisplayServer::Xvfb => {
                let cookie = XCookie::generate()?;
                let authority = opts.run_dir.join("xauthority");
                cookie.write_authority(&authority)?;
                let xvfb = Xvfb::start(
                    opts.width,
                    opts.height,
                    &authority,
                    &opts.run_dir.join("xvfb.log"),
                )
                .await?;
                Ok(Self::X11 { xvfb, cookie })
            }
            DisplayServer::Kwin => Ok(Self::Wayland(
                NestedKwin::start(opts.width, opts.height, opts.run_dir).await?,
            )),
        }
    }

    async fn stop(&mut self) {
        match self {
            Self::X11 { xvfb, .. } => xvfb.stop().await,
            Self::Wayland(kwin) => kwin.stop().await,
        }
    }
}

/// A private display, an optional page server and headed Chrome on that display.
pub(crate) struct Desktop {
    /// The browser's remote debugging port: CDP for Chrome, BiDi for Firefox.
    pub browser_port: u16,
    screen: Screen,
    pages: Option<Pages>,
    browser: BrowserProcess,
}

impl Desktop {
    pub async fn start(opts: &DesktopOptions<'_>) -> Result<Self> {
        let mut screen = Screen::start(opts).await?;
        let rest = async {
            let pages = match opts.serve {
                Some(dir) => Some(serve_pages(dir, &opts.run_dir.join("page-events.jsonl")).await?),
                None => None,
            };
            let chrome = async {
                let url = match opts.start_url {
                    Some(url) => resolve_url(url, pages.as_ref().map(|p| p.addr))?,
                    None => "about:blank".to_owned(),
                };
                let port = free_port()?;
                let chrome = match opts.browser {
                    Browser::Chrome(path) => {
                        BrowserProcess::start_chrome(opts, path, &screen, port, &url).await?
                    }
                    Browser::Firefox(path) => {
                        BrowserProcess::start_firefox(opts, path, &screen, port, &url).await?
                    }
                };
                Ok::<_, anyhow::Error>((chrome, port))
            }
            .await;
            match chrome {
                Ok((chrome, port)) => Ok((pages, chrome, port)),
                Err(err) => {
                    if let Some(pages) = pages {
                        pages.task.abort();
                    }
                    Err(err)
                }
            }
        }
        .await;
        match rest {
            Ok((pages, browser, browser_port)) => Ok(Self {
                browser_port,
                screen,
                pages,
                browser,
            }),
            Err(err) => {
                screen.stop().await;
                Err(err)
            }
        }
    }

    /// The X display, on Xvfb.
    pub fn display(&self) -> Option<&str> {
        match &self.screen {
            Screen::X11 { xvfb, .. } => Some(&xvfb.display),
            Screen::Wayland(_) => None,
        }
    }

    /// The X display's cookie, on Xvfb.
    pub fn cookie(&self) -> Option<&XCookie> {
        match &self.screen {
            Screen::X11 { cookie, .. } => Some(cookie),
            Screen::Wayland(_) => None,
        }
    }

    /// The compositor's D-Bus address, on KWin.
    pub fn eis_bus(&self) -> Option<&str> {
        match &self.screen {
            Screen::X11 { .. } => None,
            Screen::Wayland(kwin) => Some(&kwin.bus_address),
        }
    }

    /// The display or socket, for logs.
    pub fn describe(&self) -> String {
        match &self.screen {
            Screen::X11 { xvfb, .. } => format!("X11 {}", xvfb.display),
            Screen::Wayland(kwin) => format!("Wayland {}", kwin.socket),
        }
    }

    /// The page server's address, when the desktop serves a folder.
    pub fn pages_addr(&self) -> Option<SocketAddr> {
        self.pages.as_ref().map(|p| p.addr)
    }

    /// The programs that have exited, each as its source, a message and its log. Every one of
    /// them should run until the desktop is stopped.
    pub fn exited(&mut self) -> Vec<(&'static str, String, Option<PathBuf>)> {
        let mut groups: Vec<&mut Group> = vec![&mut self.browser.group];
        match &mut self.screen {
            Screen::X11 { xvfb, .. } => groups.push(&mut xvfb.group),
            Screen::Wayland(kwin) => groups.extend([&mut kwin.kwin, &mut kwin.dbus]),
        }
        let mut gone: Vec<_> = groups
            .into_iter()
            .filter_map(|group| {
                let status = group.exited()?;
                Some((
                    group.source,
                    group.failure("exited during the run", status),
                    group.log.clone(),
                ))
            })
            .collect();
        if self.pages.as_ref().is_some_and(|p| p.task.is_finished()) {
            gone.push((
                "pages",
                "the page server stopped during the run".to_owned(),
                None,
            ));
        }
        gone
    }

    pub async fn stop(mut self) {
        self.browser.stop().await;
        if let Some(pages) = self.pages.take() {
            pages.task.abort();
        }
        self.screen.stop().await;
    }
}

/// A nested KWin on a virtual output, on a D-Bus session daemon of its own.
///
/// KWin registers its global shortcuts on the session bus it starts on; on the desktop session's
/// bus, a nested KWin that exits marks the desktop's shortcuts inactive. Its own daemon also
/// keeps its EIS interface away from other programs on the desktop session's bus.
struct NestedKwin {
    dbus: Group,
    kwin: Group,
    bus_address: String,
    socket: String,
    runtime_dir: PathBuf,
}

impl NestedKwin {
    async fn start(width: u16, height: u16, run_dir: &Path) -> Result<Self> {
        let runtime_dir = PathBuf::from(
            std::env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set")?,
        );
        let mut dbus = spawn_dbus_daemon(&run_dir.join("dbus.log"))?;
        let bus_address = match read_first_line(&mut dbus, "its bus address").await {
            Ok(address) => address,
            Err(err) => {
                dbus.stop().await;
                return Err(err);
            }
        };
        let socket = format!("realin-{}-{}", std::process::id(), free_port()?);
        let log_path = run_dir.join("kwin.log");
        let log = std::fs::File::create(&log_path)?;
        let child = Command::new("kwin_wayland")
            .args([
                "--virtual",
                "--no-lockscreen",
                "--no-global-shortcuts",
                "--no-kactivities",
            ])
            .arg("--socket")
            .arg(&socket)
            .arg("--width")
            .arg(width.to_string())
            .arg("--height")
            .arg(height.to_string())
            .env("DBUS_SESSION_BUS_ADDRESS", &bus_address)
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env_remove("DISPLAY")
            .stdout(Stdio::null())
            .stderr(Stdio::from(log))
            .process_group(0)
            .kill_on_drop(true)
            .spawn();
        let child = match child {
            Ok(child) => child,
            Err(err) => {
                dbus.stop().await;
                return Err(anyhow::Error::new(err).context(format!(
                    "cannot start kwin_wayland; is KWin installed? ({DOCTOR_HINT})"
                )));
            }
        };
        let mut kwin = Self {
            dbus,
            kwin: Group::new(child, "kwin_wayland", "kwin", Some(log_path)),
            bus_address,
            socket,
            runtime_dir,
        };
        if let Err(err) = kwin.wait_ready().await {
            kwin.stop().await;
            return Err(err);
        }
        Ok(kwin)
    }

    /// Wait until the Wayland socket exists and KWin has its name on the bus.
    async fn wait_ready(&mut self) -> Result<()> {
        let socket = self.runtime_dir.join(&self.socket);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        loop {
            if socket.exists() {
                let bus = zbus::connection::Builder::address(self.bus_address.as_str())
                    .build()
                    .await?;
                let reply = bus
                    .call_method(
                        Some("org.freedesktop.DBus"),
                        "/org/freedesktop/DBus",
                        Some("org.freedesktop.DBus"),
                        "NameHasOwner",
                        &("org.kde.KWin",),
                    )
                    .await?;
                if reply.body().deserialize::<bool>()? {
                    return Ok(());
                }
            }
            if let Some(status) = self.kwin.exited() {
                bail!(self.kwin.failure("exited during startup", status));
            }
            if let Some(status) = self.dbus.exited() {
                bail!(self.dbus.failure("exited while KWin started", status));
            }
            if tokio::time::Instant::now() > deadline {
                bail!("kwin_wayland did not come up within 20 s");
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    async fn stop(&mut self) {
        self.kwin.stop().await;
        self.dbus.stop().await;
        for name in [self.socket.clone(), format!("{}.lock", self.socket)] {
            let _ = std::fs::remove_file(self.runtime_dir.join(name));
        }
    }
}

/// Start `command` (the program `what`) in its own process group, with stdout piped and its
/// error output into `log`.
/// Start `command` in its own process group, with its error output in a new file at `log` and
/// its standard output to `stdout`.
fn spawn_logged(command: &mut Command, what: &str, log: &Path, stdout: Stdio) -> Result<Child> {
    let log_file =
        std::fs::File::create(log).with_context(|| format!("cannot create {}", log.display()))?;
    command
        .stdout(stdout)
        .stderr(Stdio::from(log_file))
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("cannot start {what}; is it installed? ({DOCTOR_HINT})"))
}

fn spawn_dbus_daemon(log: &Path) -> Result<Group> {
    let child = spawn_logged(
        Command::new("dbus-daemon").args([
            "--session",
            "--nofork",
            "--nopidfile",
            "--print-address=1",
        ]),
        "dbus-daemon",
        log,
        Stdio::piped(),
    )?;
    Ok(Group::new(
        child,
        "dbus-daemon",
        "dbus",
        Some(log.to_path_buf()),
    ))
}

/// How long a program may take to write the first line realin reads from it.
const FIRST_LINE_LIMIT: Duration = Duration::from_secs(10);

/// The first line a child writes to stdout (`what` it reports there, for messages), within
/// [`FIRST_LINE_LIMIT`]. When it exits instead, the error says how, with its log's last lines.
async fn read_first_line(group: &mut Group, what: &str) -> Result<String> {
    let stdout = group.child.stdout.take().context("no stdout")?;
    let line = tokio::time::timeout(FIRST_LINE_LIMIT, async {
        BufReader::new(stdout).lines().next_line().await
    })
    .await;
    if let Ok(Ok(Some(line))) = &line
        && !line.trim().is_empty()
    {
        return Ok(line.trim().to_owned());
    }
    // Closed stdout usually means it exited; give it a moment to be reaped.
    if let Ok(Ok(status)) = tokio::time::timeout(Duration::from_secs(2), group.child.wait()).await {
        bail!(group.failure(&format!("exited before reporting {what}"), status));
    }
    bail!(with_log(
        &format!(
            "{} did not report {what} within {} s",
            group.name,
            FIRST_LINE_LIMIT.as_secs()
        ),
        group.log.as_deref()
    ))
}

struct Xvfb {
    group: Group,
    display: String,
}

impl Xvfb {
    async fn start(width: u16, height: u16, authority: &Path, log: &Path) -> Result<Self> {
        let child = spawn_logged(
            Command::new("Xvfb")
                .args(["-displayfd", "1", "-screen", "0"])
                .arg(format!("{width}x{height}x24"))
                .args(["-nolisten", "tcp", "+extension", "XTEST", "-auth"])
                .arg(authority),
            "Xvfb",
            log,
            Stdio::piped(),
        )?;
        let mut group = Group::new(child, "Xvfb", "xvfb", Some(log.to_path_buf()));
        match read_first_line(&mut group, "its display").await {
            Ok(n) => Ok(Self {
                group,
                display: format!(":{n}"),
            }),
            Err(err) => {
                group.stop().await;
                Err(err)
            }
        }
    }

    async fn stop(&mut self) {
        self.group.stop().await;
    }
}

/// Preferences for Firefox's profile: Bombadil's own for the Firefox it starts
/// (`lib/bombadil-bidi/src/launch.rs` on its `bidi` branch), no first-run pages, and no desktop
/// portals, which the nested KWin's session bus cannot start.
const FIREFOX_PREFERENCES: &str = r#"user_pref("general.smoothScroll", false);
user_pref("layout.frame_rate", 1000);
user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("browser.startup.homepage_override.mstone", "ignore");
user_pref("datareporting.policy.dataSubmissionEnabled", false);
user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);
user_pref("app.update.auto", false);
user_pref("browser.sessionstore.resume_from_crash", false);
user_pref("browser.aboutwelcome.enabled", false);
user_pref("widget.use-xdg-desktop-portal.settings", 0);
user_pref("widget.use-xdg-desktop-portal.file-picker", 0);
user_pref("widget.use-xdg-desktop-portal.mime-handler", 0);
user_pref("widget.use-xdg-desktop-portal.location", 0);
user_pref("widget.use-xdg-desktop-portal.open-uri", 0);
"#;

/// The line Firefox writes to standard error once its BiDi WebSocket is open.
const FIREFOX_READY: &str = "WebDriver BiDi listening on ";

/// The browser, Chrome or Firefox, as a process group.
struct BrowserProcess {
    group: Group,
}

impl BrowserProcess {
    /// Start `command`, the browser `name` (`source` in `run.json`), with its error output in
    /// `log`.
    fn spawn(
        command: &mut Command,
        log: &Path,
        name: &'static str,
        source: &'static str,
    ) -> Result<Self> {
        let child = spawn_logged(command, name, log, Stdio::null())?;
        Ok(Self {
            group: Group::new(child, name, source, Some(log.to_owned())),
        })
    }

    /// Start Firefox on `screen` with its BiDi WebSocket on `port`, in a profile of its own in
    /// the run folder.
    async fn start_firefox(
        opts: &DesktopOptions<'_>,
        firefox: &Path,
        screen: &Screen,
        port: u16,
        url: &str,
    ) -> Result<Self> {
        let profile = opts.run_dir.join("profile");
        std::fs::create_dir_all(&profile)?;
        std::fs::write(profile.join("user.js"), FIREFOX_PREFERENCES)?;
        let log_path = opts.run_dir.join("firefox.log");
        let mut command = Command::new(firefox);
        // Nothing of the desktop session: its display, its compositor or its session bus.
        command
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env_remove("DISPLAY")
            .env_remove("XDG_SESSION_TYPE")
            .env_remove("DBUS_SESSION_BUS_ADDRESS");
        match screen {
            Screen::X11 { xvfb, .. } => {
                command
                    .env("MOZ_ENABLE_WAYLAND", "0")
                    .env("DISPLAY", &xvfb.display)
                    .env("XAUTHORITY", opts.run_dir.join("xauthority"));
            }
            Screen::Wayland(kwin) => {
                // The nested session bus has no working desktop portal, and Firefox waited on
                // it without ever answering `browsingContext.create`.
                command
                    .env("GTK_USE_PORTAL", "0")
                    .env("MOZ_ENABLE_WAYLAND", "1")
                    .env("WAYLAND_DISPLAY", &kwin.socket)
                    .env("DBUS_SESSION_BUS_ADDRESS", &kwin.bus_address);
            }
        }
        command
            .arg("--no-remote")
            .arg("--profile")
            .arg(&profile)
            .arg(format!("--remote-debugging-port={port}"))
            .arg("--kiosk")
            .args([
                "--width",
                &opts.width.to_string(),
                "--height",
                &opts.height.to_string(),
            ])
            .arg(url);
        let mut firefox = Self::spawn(&mut command, &log_path, "Firefox", "firefox")?;
        let started = Instant::now();
        let group = &mut firefox.group;
        let waited = wait_log_line(&log_path, FIREFOX_READY, CHROME_START_LIMIT, || match group
            .exited()
        {
            Some(status) => bail!(group.failure("exited before opening its BiDi port", status)),
            None => Ok(()),
        })
        .await;
        if let Err(err) = waited {
            firefox.stop().await;
            return Err(err);
        }
        info!(
            ms = started.elapsed().as_millis(),
            "Firefox opened its BiDi port"
        );
        Ok(firefox)
    }

    async fn start_chrome(
        opts: &DesktopOptions<'_>,
        chrome: &Path,
        screen: &Screen,
        port: u16,
        url: &str,
    ) -> Result<Self> {
        let profile = opts.run_dir.join("profile");
        let log_path = opts.run_dir.join("chrome.log");
        let mut command = Command::new(chrome);
        command
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env_remove("DISPLAY")
            .env_remove("XDG_SESSION_TYPE");
        match screen {
            Screen::X11 { xvfb, .. } => {
                command
                    .arg("--ozone-platform=x11")
                    .env("DISPLAY", &xvfb.display)
                    .env("XAUTHORITY", opts.run_dir.join("xauthority"));
            }
            Screen::Wayland(kwin) => {
                command
                    .arg("--ozone-platform=wayland")
                    .env("WAYLAND_DISPLAY", &kwin.socket)
                    .env("DBUS_SESSION_BUS_ADDRESS", &kwin.bus_address);
            }
        }
        command
            .arg(format!("--remote-debugging-port={port}"))
            .arg(format!("--user-data-dir={}", profile.display()))
            .args([
                "--no-first-run",
                "--no-default-browser-check",
                // Software WebGL: on a display with no GPU, Chrome 156 offers no WebGL at all
                // unless SwiftShader is allowed, and pages that draw with it fail to start.
                "--use-angle=swiftshader",
                "--enable-unsafe-swiftshader",
                "--disable-features=Translate,MediaRouter",
                "--password-store=basic",
                "--kiosk",
                "--window-position=0,0",
            ])
            .arg(format!("--window-size={},{}", opts.width, opts.height))
            .arg(url);
        let mut chrome = Self::spawn(&mut command, &log_path, "Chrome", "chrome")?;
        let started = Instant::now();
        let group = &mut chrome.group;
        let waited = wait_http(
            &format!("http://127.0.0.1:{port}/json/version"),
            CHROME_START_LIMIT,
            || match group.exited() {
                Some(status) => {
                    bail!(group.failure("exited before opening its debugging port", status))
                }
                None => Ok(()),
            },
        )
        .await;
        if let Err(err) = waited {
            chrome.stop().await;
            return Err(err);
        }
        info!(
            ms = started.elapsed().as_millis(),
            "Chrome opened its debugging port"
        );
        Ok(chrome)
    }

    async fn stop(&mut self) {
        self.group.stop().await;
    }
}

/// Wait until the file at `path` has a line starting with `prefix`, checking `alive` before
/// each look so that a program that has exited fails the wait at once.
async fn wait_log_line(
    path: &Path,
    prefix: &str,
    within: Duration,
    mut alive: impl FnMut() -> Result<()>,
) -> Result<()> {
    let deadline = Instant::now() + within;
    loop {
        alive()?;
        let text = tokio::fs::read_to_string(path).await.unwrap_or_default();
        if text.lines().any(|line| line.starts_with(prefix)) {
            return Ok(());
        }
        if Instant::now() > deadline {
            bail!(
                "{} has no line starting {prefix:?} after {} s",
                path.display(),
                within.as_secs()
            );
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Wait until `url` answers with success, checking `alive` before each attempt so that a
/// server that has exited fails the wait at once instead of at its deadline.
async fn wait_http(
    url: &str,
    within: Duration,
    mut alive: impl FnMut() -> Result<()>,
) -> Result<()> {
    let client = reqwest::Client::new();
    let deadline = Instant::now() + within;
    loop {
        alive()?;
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            bail!("{url} did not answer within {} s", within.as_secs());
        }
        // Each attempt is bounded by what is left: a port that accepts a connection and never
        // answers would otherwise hold one attempt past the deadline.
        let attempt =
            tokio::time::timeout(left.min(Duration::from_secs(2)), client.get(url).send());
        if let Ok(Ok(resp)) = attempt.await
            && resp.status().is_success()
        {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

struct Pages {
    addr: SocketAddr,
    task: tokio::task::JoinHandle<std::io::Result<()>>,
}

/// Append one posted body to the page event log as a line.
async fn append(State(sink): State<PathBuf>, body: Bytes) -> StatusCode {
    let Some(line) = proxy::sink_line(&String::from_utf8_lossy(&body)) else {
        return StatusCode::NO_CONTENT;
    };
    let write = async {
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&sink)
            .await?;
        file.write_all(line.as_bytes()).await
    };
    match write.await {
        Ok(()) => StatusCode::NO_CONTENT,
        Err(err) => {
            warn!(%err, "cannot write page events");
            StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}

/// Serve `dir`, and append every body posted to [`EVENT_SINK_PATH`] to `sink` as one line.
async fn serve_pages(dir: &Path, sink: &Path) -> Result<Pages> {
    if !dir.is_dir() {
        bail!("{} is not a folder to serve", dir.display());
    }
    let app = Router::new()
        .route(EVENT_SINK_PATH, post(append))
        .with_state(sink.to_path_buf())
        .fallback_service(ServeDir::new(dir));
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let addr = listener.local_addr()?;
    let task = tokio::spawn(async move { axum::serve(listener, app).await });
    Ok(Pages { addr, task })
}

/// How Bombadil ended.
struct BombadilEnd {
    status: ExitStatus,
    /// Whether realin stopped it because the run could no longer be trusted.
    stopped: bool,
}

async fn run_bombadil(
    opts: &RunOptions,
    url: &str,
    proxy_url: &str,
    stop: tokio::sync::oneshot::Receiver<()>,
    mut on_line: impl FnMut(&str),
) -> Result<BombadilEnd> {
    let mut cmd = Command::new(&opts.bombadil);
    match opts.browser {
        Browser::Chrome(_) => cmd.args(["browser", "test-external", "--remote-debugger"]),
        Browser::Firefox(_) => cmd.args(["bidi", "test-external", "--remote"]),
    };
    cmd.args([proxy_url, "--create-target"])
        .args([
            "--width",
            &opts.width.to_string(),
            "--height",
            &opts.height.to_string(),
        ])
        .args(["--time-limit", &opts.time_limit.to_string()])
        .arg("--output-path")
        .arg(opts.run_dir.join("trace.bin"))
        .arg("--output-path-overwrite");
    if opts.exit_on_violation {
        cmd.arg("--exit-on-violation");
    }
    cmd.args(&opts.bombadil_args).arg(url).arg(&opts.spec);
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("cannot start {} ({DOCTOR_HINT})", opts.bombadil.display()))?;
    let mut out = BufReader::new(child.stdout.take().context("bombadil stdout")?).lines();
    let mut err = BufReader::new(child.stderr.take().context("bombadil stderr")?).lines();
    let mut log = tokio::fs::File::create(opts.run_dir.join("bombadil.log")).await?;
    let mut stdout = tokio::io::stdout();
    let (mut out_open, mut err_open) = (true, true);
    tokio::pin!(stop);
    // A oneshot receiver must not be polled again once it has completed.
    let mut stop_seen = false;
    let mut stopping: Option<tokio::time::Instant> = None;
    while out_open || err_open {
        let grace_at = stopping.map(|at| at + STOP_GRACE);
        let grace_over = async move {
            match grace_at {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending().await,
            }
        };
        let line = tokio::select! {
            l = out.next_line(), if out_open => l?.or_else(|| { out_open = false; None }),
            l = err.next_line(), if err_open => l?.or_else(|| { err_open = false; None }),
            asked = &mut stop, if !stop_seen => {
                stop_seen = true;
                if asked.is_ok() {
                    stopping = Some(tokio::time::Instant::now());
                    terminate(&child);
                }
                None
            }
            () = grace_over => {
                warn!("Bombadil did not stop on SIGTERM; killing it");
                child.start_kill()?;
                // Its output may be held open by its own children; stop reading it.
                (out_open, err_open) = (false, false);
                None
            }
        };
        if let Some(line) = line {
            on_line(&line);
            log.write_all(line.as_bytes()).await?;
            log.write_all(b"\n").await?;
            stdout.write_all(line.as_bytes()).await?;
            stdout.write_all(b"\n").await?;
        }
    }
    log.flush().await?;
    let status = child.wait().await?;
    Ok(BombadilEnd {
        status,
        stopped: stopping.is_some(),
    })
}

/// Ask a child to stop with SIGTERM.
fn terminate(child: &Child) {
    let pid = child
        .id()
        .and_then(|id| i32::try_from(id).ok())
        .and_then(rustix::process::Pid::from_raw);
    if let Some(pid) = pid
        && let Err(err) = rustix::process::kill_process(pid, rustix::process::Signal::TERM)
    {
        warn!(%err, "cannot send SIGTERM");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_used_run_folder_is_refused_and_a_new_or_empty_one_is_not() {
        let dir = tempfile::tempdir().unwrap();
        assert!(check_run_dir_unused(&dir.path().join("new")).is_ok());
        assert!(check_run_dir_unused(dir.path()).is_ok());
        std::fs::write(dir.path().join("input.jsonl"), "{}\n").unwrap();
        let err = check_run_dir_unused(dir.path()).unwrap_err().to_string();
        assert!(err.contains("already holds a run"), "{err}");
    }

    #[test]
    fn project_search_stops_at_the_project_root_and_needs_one() {
        let outer = tempfile::tempdir().unwrap();
        let rel = Path::new("node_modules/bin/tool");
        let project = outer.path().join("project");
        let sub = project.join("src");
        std::fs::create_dir_all(&sub).unwrap();
        // A copy above the project root is never found, nor one outside any project.
        std::fs::create_dir_all(outer.path().join("node_modules/bin")).unwrap();
        std::fs::write(outer.path().join(rel), "").unwrap();
        assert_eq!(find_in_project(&sub, rel), None);
        std::fs::write(project.join("package.json"), "{}").unwrap();
        assert_eq!(find_in_project(&sub, rel), None);
        // The project's own copy is, from any folder inside it.
        std::fs::create_dir_all(project.join("node_modules/bin")).unwrap();
        std::fs::write(project.join(rel), "").unwrap();
        assert_eq!(find_in_project(&sub, rel), Some(project.join(rel)));
    }

    #[test]
    fn a_file_under_a_writable_or_foreign_folder_is_refused() {
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path().canonicalize().unwrap();
        let folder = top.join("bin");
        std::fs::create_dir(&folder).unwrap();
        let tool = folder.join("tool");
        std::fs::write(&tool, "").unwrap();
        let mode = |p: &Path, m| std::fs::set_permissions(p, std::fs::Permissions::from_mode(m));
        mode(&tool, 0o755).unwrap();
        mode(&top, 0o755).unwrap();
        let uid = std::fs::metadata(&tool).unwrap().uid();
        assert!(check_chain(&tool, &top, uid).is_ok());
        // Others may enter `top`, so the world-writable `bin` below it is refused.
        mode(&folder, 0o777).unwrap();
        let err = check_chain(&tool, &top, uid).unwrap_err().to_string();
        let names_folder = format!("{} (on the path", folder.display());
        assert!(err.starts_with(&names_folder), "{err}");
        assert!(err.contains("writable by group or others"), "{err}");
        // Only its owner may enter `top` (700): nobody else can reach `bin`.
        mode(&top, 0o700).unwrap();
        assert!(check_chain(&tool, &top, uid).is_ok());
        // A file owned by someone else is refused.
        mode(&top, 0o755).unwrap();
        mode(&folder, 0o755).unwrap();
        let err = check_chain(&tool, &top, uid.wrapping_add(1))
            .unwrap_err()
            .to_string();
        assert!(err.contains("owned by another user"), "{err}");
        mode(&top, 0o700).unwrap();
    }

    #[tokio::test]
    async fn a_server_that_never_answers_ends_the_wait_at_its_deadline() {
        // Accepts every connection and keeps it open without a reply.
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let url = format!("http://{}/json/version", listener.local_addr().unwrap());
        let silent = tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((stream, _)) = listener.accept().await {
                held.push(stream);
            }
        });
        let started = Instant::now();
        let err = wait_http(&url, Duration::from_secs(1), || Ok(()))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("did not answer"), "{err}");
        let took = started.elapsed();
        assert!(
            took >= Duration::from_secs(1) && took < Duration::from_secs(3),
            "took {took:?}"
        );
        silent.abort();
    }

    #[test]
    fn the_wait_deadline_holds_while_the_wall_clock_jumps() {
        crate::stepped_clock::run_test(
            "harness::tests::a_server_that_never_answers_ends_the_wait_at_its_deadline",
        );
    }

    #[test]
    fn absolute_urls_pass_through() {
        assert_eq!(
            resolve_url("https://x.test/a", None).unwrap(),
            "https://x.test/a"
        );
    }

    #[test]
    fn relative_urls_need_a_server() {
        let addr: SocketAddr = "127.0.0.1:4000".parse().unwrap();
        assert_eq!(
            resolve_url("/rows.html?fixed", Some(addr)).unwrap(),
            "http://127.0.0.1:4000/rows.html?fixed"
        );
        assert!(resolve_url("rows.html", None).is_err());
    }
}
