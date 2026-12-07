//! Stub dependencies for fault-injection tests.
//!
//! Each stub is a shell script standing in for one program realin starts (Xvfb, Chrome,
//! Bombadil, `kwin_wayland`, `dbus-daemon`) and behaves as the environment variable named after it
//! says, so one test can make one dependency fail in one way. Tests run the real `realin` binary
//! with a cleared environment whose `PATH` holds only the stub folder, so nothing installed on
//! the machine takes part.

#![allow(dead_code, reason = "each test file uses part of the support module")]

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use tempfile::TempDir;

/// The tools the stubs call, by absolute path, since `PATH` holds only the stubs.
fn tool(name: &str) -> String {
    which::which(name)
        .unwrap_or_else(|err| panic!("the stubs need {name}: {err}"))
        .display()
        .to_string()
}

/// `Xvfb`: `ok` prints display 4711 on stdout (realin passes `-displayfd 1`) and stays up;
/// `fail` exits 1 with an X server error on stderr; `die-after:N` stays up for N seconds, then
/// exits 1. Like Xvfb 21.1, it has no version option.
const XVFB: &str = r#"#!/bin/sh
mode="${STUB_XVFB:-ok}"
case "$mode" in
  fail) echo "(EE) Fatal server error: Cannot establish any listening sockets" >&2; exit 1;;
  die-after:*) echo 4711; @SLEEP@ "${mode#die-after:}"; echo "(EE) stub Xvfb stopping" >&2; exit 1;;
  *) echo 4711; exec @SLEEP@ 600;;
esac
"#;

/// Chrome: `--version` prints `$STUB_CHROME_VERSION` (or exits 127 in mode `fail`); `ok` serves
/// `/json/version` on the `--remote-debugging-port` it is given; `fail` exits 127 as a Chrome
/// missing a library does; `die-after:N` serves for N seconds and then kills itself with SIGSEGV.
const CHROME: &str = r#"#!/bin/sh
mode="${STUB_CHROME:-ok}"
lib="error while loading shared libraries: libnss3.so: cannot open shared object file"
if [ "$1" = "--version" ]; then
  [ "$mode" = fail ] && { echo "chrome: $lib" >&2; exit 127; }
  echo "${STUB_CHROME_VERSION:-Google Chrome 156.0.8078.73}"; exit 0
fi
[ "$mode" = fail ] && { echo "chrome: $lib" >&2; exit 127; }
port=""
for arg in "$@"; do case "$arg" in --remote-debugging-port=*) port="${arg#*=}";; esac; done
dir="$(@MKTEMP@ -d)"
@MKDIR@ -p "$dir/json"
echo '{"Browser":"Chrome/156.0.8078.73","Protocol-Version":"1.3"}' > "$dir/json/version"
@PYTHON@ -m http.server "$port" --bind 127.0.0.1 --directory "$dir" >/dev/null 2>&1 &
server=$!
case "$mode" in
  die-after:*) @SLEEP@ "${mode#die-after:}"; kill "$server"; echo "Received signal 11 SEGV_MAPERR" >&2; kill -SEGV $$;;
  *) wait "$server";;
esac
"#;

/// Bombadil: `--version` prints `bombadil $STUB_BOMBADIL_VERSION`; `actions` prints two action
/// lines and sleeps `$STUB_BOMBADIL_SLEEP` seconds, writing `$STUB_MARK` if it gets SIGTERM;
/// `none` finishes with no action; `segv` kills itself with SIGSEGV after one action.
const BOMBADIL: &str = r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "bombadil ${STUB_BOMBADIL_VERSION:-0.8.1}"; exit 0; fi
mode="${STUB_BOMBADIL:-actions}"
case "$mode" in
  none) echo "Test finished after time limit!"; exit 0;;
  segv) echo "00:00.000 Clicking <body> (x: 10.0, y: 10.0)"; kill -SEGV $$;;
  *)
    trap '[ -n "$STUB_MARK" ] && echo stopped > "$STUB_MARK"; exit 143' TERM
    echo "00:00.000 Clicking <body> (x: 10.0, y: 10.0)"
    echo "00:00.040 Clicking <body> (x: 20.0, y: 10.0)"
    @SLEEP@ "${STUB_BOMBADIL_SLEEP:-1}" &
    wait $!
    exit 0;;
esac
"#;

/// `kwin_wayland`: `--version` prints `kwin $STUB_KWIN_VERSION`, as KWin 6.8 does; otherwise it exits 1 with an
/// error on stderr, as a KWin that cannot start does.
const KWIN: &str = r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "kwin ${STUB_KWIN_VERSION:-6.8.2}"; exit 0; fi
echo "kwin_wayland: Failed to create the virtual backend: no DRM device" >&2
exit 1
"#;

/// `dbus-daemon`: `ok` prints a bus address and stays up; `fail` exits 1 with an error.
const DBUS: &str = r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "D-Bus Message Bus Daemon 1.16.2"; exit 0; fi
case "${STUB_DBUS:-ok}" in
  fail) echo "dbus-daemon[1]: Failed to start message bus: no session configuration" >&2; exit 1;;
  *) echo "unix:path=/nonexistent/stub-bus"; exec @SLEEP@ 600;;
esac
"#;

/// The stub programs, by the name realin looks for.
pub const STUBS: [(&str, &str); 5] = [
    ("Xvfb", XVFB),
    ("chrome", CHROME),
    ("bombadil", BOMBADIL),
    ("kwin_wayland", KWIN),
    ("dbus-daemon", DBUS),
];

/// A folder of stubs, a working folder and the environment one test runs realin in.
pub struct Sandbox {
    pub root: TempDir,
    env: BTreeMap<String, String>,
}

/// What one realin process did.
pub struct Outcome {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl Sandbox {
    /// Stubs for `names` (all of [`STUBS`] when empty means none: pass the ones the test wants).
    pub fn with(names: &[&str]) -> Self {
        let root = tempfile::Builder::new()
            .prefix("realin-faults-")
            .tempdir()
            .expect("temporary folder");
        let bin = root.path().join("bin");
        fs::create_dir_all(&bin).expect("stub folder");
        fs::create_dir_all(root.path().join("runtime")).expect("runtime folder");
        fs::set_permissions(
            root.path().join("runtime"),
            fs::Permissions::from_mode(0o700),
        )
        .expect("runtime folder mode");
        for (name, script) in STUBS.iter().filter(|(name, _)| names.contains(name)) {
            let body = script
                .replace("@SLEEP@", &tool("sleep"))
                .replace("@MKDIR@", &tool("mkdir"))
                .replace("@MKTEMP@", &tool("mktemp"))
                .replace("@PYTHON@", &tool("python3"));
            let path = bin.join(name);
            fs::write(&path, body).expect("stub script");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("stub mode");
        }
        fs::write(root.path().join("spec.ts"), "export {};\n").expect("spec");
        let env = BTreeMap::from([
            ("PATH".to_owned(), bin.display().to_string()),
            ("HOME".to_owned(), root.path().display().to_string()),
            (
                "XDG_RUNTIME_DIR".to_owned(),
                root.path().join("runtime").display().to_string(),
            ),
            ("TMPDIR".to_owned(), root.path().display().to_string()),
        ]);
        Self { root, env }
    }

    pub fn path(&self) -> &Path {
        self.root.path()
    }

    pub fn bin(&self, name: &str) -> PathBuf {
        self.path().join("bin").join(name)
    }

    pub fn set(&mut self, key: &str, value: &str) -> &mut Self {
        self.env.insert(key.to_owned(), value.to_owned());
        self
    }

    /// Run `realin ARGS` in the sandbox, failing the test if it takes longer than `limit`.
    pub fn realin(&self, args: &[&str], limit: Duration) -> Outcome {
        let mut child = Command::new(env!("CARGO_BIN_EXE_realin"))
            .args(args)
            .current_dir(self.path())
            .env_clear()
            .envs(&self.env)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start realin");
        let deadline = Instant::now() + limit;
        while child.try_wait().expect("poll realin").is_none() {
            if Instant::now() > deadline {
                let _ = child.kill();
                let out = child.wait_with_output().expect("collect realin");
                panic!(
                    "realin {args:?} still ran after {} s\nstderr:\n{}",
                    limit.as_secs(),
                    String::from_utf8_lossy(&out.stderr)
                );
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let out = child.wait_with_output().expect("collect realin");
        Outcome {
            code: out.status.code(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }

    /// `realin run` of the stub page with `--input input`, its run folder named `run`.
    pub fn run(&self, input: &str, limit: Duration) -> Outcome {
        let chrome = self.bin("chrome").display().to_string();
        let bombadil = self.bin("bombadil").display().to_string();
        self.realin(
            &[
                "run",
                "http://127.0.0.1:9/",
                "spec.ts",
                "--input",
                input,
                "--time-limit",
                "30s",
                "--runs-dir",
                "runs",
                "--name",
                "run",
                "--chrome",
                &chrome,
                "--bombadil",
                &bombadil,
            ],
            limit,
        )
    }

    /// The run folder's `run.json`, parsed.
    pub fn run_json(&self) -> serde_json::Value {
        let path = self.path().join("runs/run/run.json");
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("cannot read {}: {err}", path.display()));
        serde_json::from_str(&text).expect("run.json parses")
    }
}

/// The problems `run.json` lists from `source`.
pub fn problems_from<'a>(run: &'a serde_json::Value, source: &str) -> Vec<&'a serde_json::Value> {
    run["problems"]
        .as_array()
        .map(|all| all.iter().filter(|p| p["source"] == source).collect())
        .unwrap_or_default()
}
