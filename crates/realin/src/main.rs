//! The `realin` command: run a Bombadil test with real pointer input, start the proxy on
//! its own, or summarise run folders.

use std::io::Write as _;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

/// A run folder name from the start time, the process id, the page and the input mode. The
/// time is the wall clock, only so that names sort by start; the process id keeps two runs
/// started in the same second, or after the clock was set back, from sharing a folder.
fn default_run_name(url: &str, input: InputMode, now: SystemTime) -> String {
    let secs = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let page = url
        .rsplit('/')
        .next()
        .unwrap_or("run")
        .split(['?', '#', '.'])
        .next()
        .filter(|p| !p.is_empty())
        .unwrap_or("run");
    format!("{secs}-{}-{page}-{}", std::process::id(), input.as_str())
}

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};
use realin::clicks::{self, ClickOptions};
use realin::harness::{self, Browser, RunOptions};
use realin::options::{SHORT_TIME_LIMIT, TimeLimit, parse_display, parse_viewport_side};
use realin::proxy::{self, InputMode, ProxyConfig};
use realin::{events, report};
use tracing::warn;

/// Exit code when the harness itself failed (Bombadil's own codes pass through otherwise).
const EXIT_HARNESS: u8 = 3;
/// Exit code for a usage error; clap's default of 2 is Bombadil's code for violations.
const EXIT_USAGE: u8 = 64;

#[derive(Parser)]
#[command(
    version,
    about = "Run Bombadil tests with real X11 or Wayland input instead of CDP input"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
    /// Log filter for the harness's own messages (stderr), such as info or realin=debug.
    #[arg(long, global = true, env = "REALIN_LOG", default_value = "info")]
    log: String,
}

#[derive(Subcommand)]
enum Command {
    /// Run a Bombadil test on headed Chrome or Firefox on a private display (Xvfb or a nested KWin), through the proxy.
    Run(RunArgs),
    /// Start only the proxy, in front of a Chrome you started, until interrupted.
    Proxy(ProxyArgs),
    /// Summarise run folders.
    Report(ReportArgs),
    /// List a run's input events, each with the Bombadil action it belongs to.
    Events(EventsArgs),
    /// Write a page for looking through a run: each action's screenshot with its input drawn over it.
    View(ViewArgs),
    /// Measure when Chrome counts two X11 presses as one multi-click (gap and distance).
    Clicks(ClicksArgs),
    /// Check what each input route needs and start each route for a moment; exits 1 when a route is not ready.
    Doctor(DoctorArgs),
}

#[derive(Args)]
struct DoctorArgs {
    /// Route to check; repeat for several (default: all three).
    #[arg(long, value_enum)]
    input: Vec<InputMode>,
    /// Only look for the programs and their versions; do not start anything.
    #[arg(long)]
    no_live: bool,
    /// Chrome binary to check (default: `REALIN_CHROME`, then `PATH`).
    #[arg(long)]
    chrome: Option<PathBuf>,
    /// Bombadil binary to check (default: `REALIN_BOMBADIL`, the project's package, then `PATH`).
    #[arg(long)]
    bombadil: Option<PathBuf>,
    /// Print the report as JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct ClicksArgs {
    /// Folder that holds run folders.
    #[arg(long, env = "REALIN_RUNS_DIR", default_value = "realin-runs")]
    runs_dir: PathBuf,
    /// Run folder name (default: time, process id and `clicks`).
    #[arg(long)]
    name: Option<String>,
    /// How often each gap and offset is tried.
    #[arg(long, default_value = "3", value_parser = clap::value_parser!(u16).range(1..=20))]
    repeat: u16,
    /// Chrome binary (default: `REALIN_CHROME`, then `PATH`).
    #[arg(long)]
    chrome: Option<PathBuf>,
    /// Print the thresholds and every case as JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct RunArgs {
    /// Start URL; with --serve, a path under the served folder (such as rows.html?fixed).
    url: String,
    /// Bombadil specification file.
    spec: PathBuf,
    /// Route for mouse and key events.
    #[arg(long, value_enum, default_value = "x11")]
    input: InputMode,
    /// Bombadil --time-limit, such as 90s or 5m.
    #[arg(long, default_value = "60s")]
    time_limit: TimeLimit,
    /// Folder to serve over HTTP for the test; pages may POST JSON lines to /__realin/log.
    #[arg(long)]
    serve: Option<PathBuf>,
    /// Folder that holds run folders.
    #[arg(long, env = "REALIN_RUNS_DIR", default_value = "realin-runs")]
    runs_dir: PathBuf,
    /// Run folder name (default: time, page and input mode).
    #[arg(long)]
    name: Option<String>,
    #[arg(long, default_value = "1024", value_parser = parse_viewport_side)]
    width: u16,
    #[arg(long, default_value = "768", value_parser = parse_viewport_side)]
    height: u16,
    /// Stop at the first violation.
    #[arg(long)]
    exit_on_violation: bool,
    /// Bombadil binary (default: `REALIN_BOMBADIL`, `node_modules`, then `PATH`).
    #[arg(long)]
    bombadil: Option<PathBuf>,
    /// Chrome binary (default: `REALIN_CHROME`, then `PATH`).
    #[arg(long)]
    chrome: Option<PathBuf>,
    /// The browser to test in. Firefox is driven over WebDriver BiDi and needs a Bombadil with
    /// `bidi test-external`, which is on Bombadil's `bidi` branch and in no release yet.
    #[arg(long, value_enum, default_value = "chrome")]
    browser: BrowserKind,
    /// Firefox binary, with `--browser firefox` (default: `REALIN_FIREFOX`, then `PATH`).
    #[arg(long, env = "REALIN_FIREFOX")]
    firefox: Option<PathBuf>,
    /// Print the run's outcome as one JSON line at the end.
    #[arg(long)]
    json: bool,
    /// Extra arguments for `bombadil browser test-external` (`bombadil bidi test-external` with
    /// Firefox), after `--`.
    #[arg(last = true)]
    bombadil_args: Vec<String>,
}

#[derive(Args)]
struct ProxyArgs {
    /// Chrome's remote debugging address, such as 127.0.0.1:9222.
    #[arg(long)]
    upstream: SocketAddr,
    /// Route for mouse and key events.
    #[arg(long, value_enum, default_value = "x11")]
    input: InputMode,
    /// The X display Chrome runs on, such as :3; required with --input x11.
    #[arg(long, value_parser = parse_display)]
    display: Option<String>,
    /// D-Bus address of the session bus a KWin compositor runs on; required with --input wayland.
    #[arg(long)]
    eis_bus: Option<String>,
    /// Address to listen on; must be a loopback address.
    #[arg(long, default_value = "127.0.0.1:0")]
    listen: SocketAddr,
    /// Append one JSON line per CDP input event to this file.
    #[arg(long)]
    event_log: Option<PathBuf>,
    /// Append what pages post to the event sink path (/__realin/log) to this file.
    #[arg(long)]
    page_events: Option<PathBuf>,
}

#[derive(Args)]
struct ReportArgs {
    /// Run folders.
    #[arg(required = true)]
    runs: Vec<PathBuf>,
    /// Print a JSON array instead of a table.
    #[arg(long)]
    json: bool,
}

#[derive(Args)]
struct EventsArgs {
    /// Run folder.
    run: PathBuf,
    /// Output format: a table, CSV, a JSON object with the actions and events, or one JSON
    /// object per event.
    #[arg(long, value_enum, default_value_t = EventsFormat::Table)]
    format: EventsFormat,
}

#[derive(Args)]
struct ViewArgs {
    /// Run folder.
    run: PathBuf,
    /// Folder to write the page into (default: `view` in the run folder).
    #[arg(long)]
    out: Option<PathBuf>,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum BrowserKind {
    Chrome,
    Firefox,
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum EventsFormat {
    Table,
    Csv,
    Json,
    Jsonl,
}

fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(err) => {
            let _ = err.print();
            return if err.use_stderr() {
                ExitCode::from(EXIT_USAGE)
            } else {
                ExitCode::SUCCESS
            };
        }
    };
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_new(&cli.log).unwrap_or_else(|_| "info".into()),
        )
        .with_writer(std::io::stderr)
        .with_ansi(std::io::IsTerminal::is_terminal(&std::io::stderr()))
        .init();
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(rt) => rt,
        Err(err) => {
            eprintln!("error: cannot start the async runtime: {err}");
            return ExitCode::from(EXIT_HARNESS);
        }
    };
    match runtime.block_on(dispatch(cli.command)) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::from(EXIT_HARNESS)
        }
    }
}

async fn dispatch(command: Command) -> Result<ExitCode> {
    match command {
        Command::Run(args) => run(args).await,
        Command::Proxy(args) => run_proxy(args).await,
        Command::Clicks(args) => clicks(args).await,
        Command::Doctor(args) => doctor(args).await,
        Command::View(args) => {
            let out = args.out.unwrap_or_else(|| args.run.join("view"));
            let written = realin::view::write(&args.run, &out)?;
            warn_if_estimated(&args.run, written.attribution);
            println!(
                "{} ({} screenshots)",
                written.page.display(),
                written.screenshots
            );
            Ok(ExitCode::SUCCESS)
        }
        Command::Events(args) => {
            print_events(&args)?;
            Ok(ExitCode::SUCCESS)
        }
        Command::Report(args) => {
            let summaries = args
                .runs
                .iter()
                .map(|r| report::summarise(r))
                .collect::<Result<Vec<_>>>()?;
            if args.json {
                println!("{}", serde_json::to_string(&summaries)?);
            } else {
                println!("{}", report::table(&summaries));
            }
            Ok(ExitCode::SUCCESS)
        }
    }
}

/// Say when a run's events were matched to its actions by time rather than by its action lines.
fn warn_if_estimated(run: &std::path::Path, attribution: events::Attribution) {
    if attribution == events::Attribution::Estimated {
        tracing::warn!(
            "{} has no action lines (it is from an older realin), so events were matched to \
             actions by time",
            run.display()
        );
    }
}

fn print_events(args: &EventsArgs) -> Result<()> {
    let run = events::load(&args.run)?;
    warn_if_estimated(&args.run, run.attribution);
    let mut out = std::io::stdout().lock();
    match args.format {
        EventsFormat::Json => serde_json::to_writer(&mut out, &run)?,
        EventsFormat::Jsonl => {
            for event in &run.events {
                serde_json::to_writer(&mut out, event)?;
                writeln!(out)?;
            }
        }
        EventsFormat::Csv => {
            let mut csv = csv::Writer::from_writer(out);
            csv.write_record(events::columns())?;
            for event in &run.events {
                csv.write_record(events::row(event, &run.actions))?;
            }
            csv.flush()?;
        }
        EventsFormat::Table => {
            let mut table = comfy_table::Table::new();
            table
                .load_style(comfy_table::presets::UTF8_FULL_CONDENSED)
                .set_content_arrangement(comfy_table::ContentArrangement::Dynamic)
                .set_header(events::columns());
            for event in &run.events {
                table.add_row(events::row(event, &run.actions));
            }
            writeln!(out, "{table}")?;
        }
    }
    Ok(())
}

async fn doctor(args: DoctorArgs) -> Result<ExitCode> {
    let inputs = if args.input.is_empty() {
        vec![InputMode::Cdp, InputMode::X11, InputMode::Wayland]
    } else {
        args.input
    };
    let report = realin::doctor::run(&realin::doctor::Options {
        inputs,
        live: !args.no_live,
        chrome: args.chrome,
        bombadil: args.bombadil,
        work_dir: std::env::temp_dir(),
    })
    .await;
    if args.json {
        println!("{}", serde_json::to_string(&report)?);
    } else {
        println!("{}", realin::doctor::table(&report));
    }
    Ok(if report.ready {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn check_run_name(name: &str) -> Result<()> {
    if name.contains('/') || name == ".." || name == "." || name.is_empty() {
        bail!("run name {name:?} must be a plain folder name");
    }
    Ok(())
}

async fn clicks(args: ClicksArgs) -> Result<ExitCode> {
    let name = args.name.unwrap_or_else(|| {
        let secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        format!("{secs}-{}-clicks", std::process::id())
    });
    check_run_name(&name)?;
    let opts = ClickOptions {
        run_dir: std::path::absolute(args.runs_dir.join(name))?,
        chrome: match args.chrome {
            Some(path) => path,
            None => harness::find_chrome()?,
        },
        repeat: usize::from(args.repeat),
    };
    let report = clicks::measure(&opts).await?;
    if args.json {
        println!("{}", serde_json::to_string(&report)?);
    } else {
        let line = |what: &str, unit: &str, b: &clicks::Bracket| {
            let show =
                |v: Option<f64>| v.map_or_else(|| "none".to_owned(), |v| format!("{v}{unit}"));
            let clean = if b.is_clean() {
                ""
            } else {
                " (overlap: counted and not counted mix)"
            };
            println!(
                "{what}: counted up to {}, not counted from {}{clean}",
                show(b.largest_counted),
                show(b.smallest_not_counted)
            );
        };
        line("gap between presses", " ms", &report.interval_ms);
        line("horizontal offset", " px", &report.distance_x_px);
        line("vertical offset", " px", &report.distance_y_px);
        eprintln!(
            "{} cases; run folder: {}",
            report.outcomes.len(),
            opts.run_dir.display()
        );
    }
    Ok(ExitCode::SUCCESS)
}

async fn run(args: RunArgs) -> Result<ExitCode> {
    if !args.spec.is_file() {
        bail!("spec {} is not a file", args.spec.display());
    }
    if args.time_limit.duration() < SHORT_TIME_LIMIT {
        warn!(time_limit = %args.time_limit, "a run this short explores very little; did you mean minutes?");
    }
    if args.serve.is_none() && !args.url.contains("://") {
        bail!(
            "{:?} is not an absolute URL; give one, or --serve the folder it is in",
            args.url
        );
    }
    let name = args
        .name
        .unwrap_or_else(|| default_run_name(&args.url, args.input, SystemTime::now()));
    check_run_name(&name)?;
    let opts = RunOptions {
        url: args.url,
        serve: args.serve,
        spec: std::path::absolute(&args.spec)?,
        input: args.input,
        time_limit: args.time_limit,
        run_dir: std::path::absolute(args.runs_dir.join(name))?,
        width: args.width,
        height: args.height,
        exit_on_violation: args.exit_on_violation,
        bombadil: match args.bombadil {
            Some(path) => path,
            None => harness::find_bombadil()?,
        },
        browser: match args.browser {
            BrowserKind::Chrome => Browser::Chrome(match args.chrome {
                Some(path) => path,
                None => harness::find_chrome()?,
            }),
            BrowserKind::Firefox => Browser::Firefox(match args.firefox {
                Some(path) => path,
                None => harness::find_firefox()?,
            }),
        },
        bombadil_args: args.bombadil_args,
    };
    let outcome = harness::run(&opts).await?;
    if args.json {
        println!("{}", serde_json::to_string(&outcome)?);
    } else {
        eprintln!("run folder: {}", outcome.run_dir.display());
    }
    for problem in &outcome.problems {
        let level = if problem.fatal { "error" } else { "warning" };
        let times = if problem.count > 1 {
            format!(" ({} times)", problem.count)
        } else {
            String::new()
        };
        eprintln!("{level}: {}{times}", problem.message);
    }
    if outcome.failed {
        eprintln!(
            "error: the run failed because of the errors above, so its result cannot be trusted (Bombadil's exit code was {}); see run.json",
            outcome.exit_code
        );
        return Ok(ExitCode::from(EXIT_HARNESS));
    }
    Ok(ExitCode::from(u8::try_from(outcome.exit_code).unwrap_or(1)))
}

/// Refuse a route without what it needs; returns warnings for options the route ignores.
fn check_proxy_args(args: &ProxyArgs) -> Result<Vec<String>> {
    match args.input {
        InputMode::X11 if args.display.is_none() => {
            bail!("--input x11 needs --display, the X display Chrome runs on")
        }
        InputMode::Wayland if args.eis_bus.is_none() => {
            bail!("--input wayland needs --eis-bus, the D-Bus address of KWin's session bus")
        }
        _ => {}
    }
    let mut warnings = Vec::new();
    if args.input != InputMode::X11 && args.display.is_some() {
        warnings.push(format!(
            "--display does nothing with --input {}",
            args.input.as_str()
        ));
    }
    if args.input != InputMode::Wayland && args.eis_bus.is_some() {
        warnings.push(format!(
            "--eis-bus does nothing with --input {}",
            args.input.as_str()
        ));
    }
    Ok(warnings)
}

async fn run_proxy(args: ProxyArgs) -> Result<ExitCode> {
    if !args.listen.ip().is_loopback() {
        bail!(
            "--listen {} is not a loopback address; the proxy gives full control of the browser",
            args.listen
        );
    }
    for warning in check_proxy_args(&args)? {
        warn!("{warning}");
    }
    let listener = tokio::net::TcpListener::bind(args.listen)
        .await
        .with_context(|| format!("cannot listen on {}", args.listen))?;
    let handle = proxy::start(
        ProxyConfig {
            upstream: args.upstream,
            mode: args.input,
            display: args.display,
            event_log: args.event_log,
            page_events: args.page_events,
            problems: realin::health::Problems::default(),
            cookie: None,
            eis_bus: args.eis_bus,
        },
        listener,
    )
    .await?;
    // One JSON line on stdout says the proxy is ready and where; wrappers wait for it.
    let ready =
        serde_json::json!({ "event": "listening", "url": handle.url(), "input": args.input });
    let mut stdout = std::io::stdout();
    writeln!(stdout, "{ready}")?;
    stdout.flush()?;
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
    handle.shutdown().await;
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proxy_args(input: InputMode, display: Option<&str>, eis_bus: Option<&str>) -> ProxyArgs {
        ProxyArgs {
            upstream: "127.0.0.1:9222".parse().unwrap(),
            input,
            display: display.map(str::to_owned),
            eis_bus: eis_bus.map(str::to_owned),
            listen: "127.0.0.1:0".parse().unwrap(),
            event_log: None,
            page_events: None,
        }
    }

    #[test]
    fn proxy_routes_need_their_display_or_bus_and_ignored_options_are_named() {
        let bus = Some("unix:path=/b");
        let err = check_proxy_args(&proxy_args(InputMode::Wayland, None, None)).unwrap_err();
        assert!(err.to_string().contains("--eis-bus"), "{err}");
        let err = check_proxy_args(&proxy_args(InputMode::X11, None, bus)).unwrap_err();
        assert!(err.to_string().contains("--display"), "{err}");
        let warnings = check_proxy_args(&proxy_args(InputMode::Wayland, Some(":3"), bus)).unwrap();
        assert_eq!(warnings, ["--display does nothing with --input wayland"]);
        let warnings = check_proxy_args(&proxy_args(InputMode::Cdp, None, bus)).unwrap();
        assert_eq!(warnings, ["--eis-bus does nothing with --input cdp"]);
        // A sensible combination passes without a word.
        let quiet = check_proxy_args(&proxy_args(InputMode::Wayland, None, bus)).unwrap();
        assert_eq!(quiet, [] as [String; 0]);
        let quiet = check_proxy_args(&proxy_args(InputMode::X11, Some(":3"), None)).unwrap();
        assert_eq!(quiet, [] as [String; 0]);
    }

    #[test]
    fn default_run_names_carry_the_process_and_survive_a_clock_set_to_the_epoch() {
        let name = default_run_name("http://x/rows.html?fixed", InputMode::X11, UNIX_EPOCH);
        assert_eq!(name, format!("0-{}-rows-x11", std::process::id()));
        // A time before the epoch (a clock set far back) gives 0, not a panic.
        let before = UNIX_EPOCH - std::time::Duration::from_secs(5);
        let name = default_run_name("http://localhost:5173/", InputMode::Cdp, before);
        assert_eq!(name, format!("0-{}-run-cdp", std::process::id()));
    }
}
