set shell := ["bash", "-eu", "-o", "pipefail", "-c"]
set dotenv-load

# Where Cargo's target folder, the npm package store and run folders go. Set REALIN_ARTIFACTS
# (and CARGO_TARGET_DIR) in .env to put them on another disk.

artifacts := env("REALIN_ARTIFACTS", justfile_directory() / ".artifacts")
runs := artifacts / "runs"
target := env("CARGO_TARGET_DIR", justfile_directory() / "target")
binary_link := justfile_directory() / "packages/bombadil-realin/binaries/realin-linux-x64"

export REALIN_ARTIFACTS := artifacts
export CARGO_TARGET_DIR := target
export npm_config_virtual_store_dir := artifacts / "node_modules/.pnpm"
export npm_config_package_import_method := "copy"

default:
    @just --list

# --- Development setup ---

# Install the npm dependencies (store under the artifacts folder)
setup:
    mkdir -p "{{ runs }}"
    pnpm install

# --- Rust ---

# Build the realin binary (release) and link it into the npm package
build-rust:
    cargo build --release
    mkdir -p "$(dirname "{{ binary_link }}")"
    ln -sfn "{{ target }}/release/realin" "{{ binary_link }}"

# Format the Rust sources
fmt-rust:
    cargo fmt --all

# Format check, clippy (pedantic, warnings are errors), unit tests and cargo-deny
check-rust:
    cargo fmt --all --check
    cargo clippy --all-targets -- -D warnings
    cargo test
    cargo deny check

# --- TypeScript ---

# Compile the npm package to dist/
build-ts:
    pnpm --filter bombadil-realin run build

# Lint and type-check the package, its tests and the example specs
check-ts:
    pnpm exec eslint .
    pnpm run typecheck
    pnpm exec tsc -p .

# Unit and binary tests of the npm package (no browser)
test-ts: build-rust
    pnpm exec vitest run

# The demo through both input routes in a browser, as a test (about 30 s)
test-e2e: build-rust
    REALIN_E2E=1 pnpm exec vitest run demo

# --- Whole repository ---

# The project's semgrep rules: their planted cases, then a scan that fails on any finding
check-semgrep:
    #!/usr/bin/env bash
    set -euo pipefail
    export EIO_BACKEND=posix
    # Each rule with its test file (same name, another extension), named one by one:
    # `semgrep --test .semgrep` skips a dot-folder and passes without testing anything.
    for rule in .semgrep/*.yml; do
        for cases in "${rule%.yml}".*; do
            [[ "$cases" == "$rule" ]] || semgrep --metrics=off --test --config "$rule" "$cases"
        done
    done
    semgrep --metrics=off --config .semgrep --error --quiet crates packages examples

# Copy-paste detection (jscpd, settings in .jscpd.json)
check-dupes:
    pnpm exec jscpd

# --- Combined ---

# Build the binary and the npm package
build: build-rust build-ts

# The pre-push gate: Rust and TypeScript checks, tests that need no browser, rules, copies
check: check-rust check-ts test-ts check-semgrep check-dupes

# --- Runs ---

# Run SPEC against URL (a path under examples/pages) with mouse input through `cdp` or `x11`
[positional-arguments]
run url spec input="x11" time="60s" *flags: build-rust
    "{{ binary_link }}" run "$1" "$2" --serve examples/pages --runs-dir "{{ runs }}" --input "$3" --time-limit "$4" "${@:5}"

# The demo: the bugged page through CDP and X11, the fixed page through X11, then a summary
demo time="60s": build-rust
    #!/usr/bin/env bash
    set -uo pipefail
    rm -rf "{{ runs }}"/demo-{cdp,x11,fixed-x11}
    just run rows.html examples/specs/rows.ts cdp "{{ time }}" --name demo-cdp
    just run rows.html examples/specs/rows.ts x11 "{{ time }}" --name demo-x11
    just run 'rows.html?fixed' examples/specs/rows.ts x11 "{{ time }}" --name demo-fixed-x11
    just report "{{ runs }}"/demo-{cdp,x11,fixed-x11}

# Log every mouse and pointer event the probe page gets through each input route
probe time="45s": build-rust
    #!/usr/bin/env bash
    set -uo pipefail
    rm -rf "{{ runs }}"/probe-{cdp,x11}
    just run probe.html examples/specs/probe.ts cdp "{{ time }}" --name probe-cdp
    just run probe.html examples/specs/probe.ts x11 "{{ time }}" --name probe-x11
    just report "{{ runs }}"/probe-{cdp,x11}

# Log every key and text event the key probe page gets through each input route
probe-keys time="45s": build-rust
    #!/usr/bin/env bash
    set -uo pipefail
    rm -rf "{{ runs }}"/keys-{cdp,x11}
    just run keys.html examples/specs/keys.ts cdp "{{ time }}" --name keys-cdp
    just run keys.html examples/specs/keys.ts x11 "{{ time }}" --name keys-x11

# Measure when Chrome counts two X11 presses as one multi-click (gap and offset)
clicks repeat="3": build-rust
    "{{ binary_link }}" clicks --runs-dir "{{ runs }}" --repeat "{{ repeat }}"

# Step the wall clock (sudo) during a demo run; mode flip (+-step s each second) or hold
clock-step step="5" time="30" mode="flip": build-rust
    scripts/clock-step/run.sh "{{ step }}" "{{ time }}" "{{ mode }}"

# Summarise run folders side by side (default: every run)
report *dirs: build-rust
    "{{ binary_link }}" report {{ if dirs == "" { runs / "*" } else { dirs } }}

# Delete every run folder
clean-runs:
    rm -rf "{{ runs }}" && mkdir -p "{{ runs }}"

# --- Backlog board ---
#
# Tasks live in backlog/ (gitignored: local planning, not shared). The board is a fork of Backlog.md
# that adds a Graph view; it serves this project on port 6438 so it can run beside other projects'
# boards on the default 6420.

# Checkout of the Backlog.md fork that adds a Graph view to the web board (override: BACKLOG_BOARD_DIR)
board_dir := env("BACKLOG_BOARD_DIR", home_directory() / "Projects/ext-projects/Backlog.md")

# Build the board fork (needs bun 1.4.4); run again after pulling or editing the fork
board-build:
    cd {{ board_dir }} && bun install --frozen-lockfile --ignore-scripts && bun scripts/build.ts

# Open this project's Backlog board (LAN host + printed ?token= URL; `just board 6438 127.0.0.1` stays local)
board port="6438" host=env("BACKLOG_BOARD_HOST", ""):
    #!/usr/bin/env bash
    set -euo pipefail
    # On a non-loopback address the server refuses every request without a session token: open the
    # `?token=` URL it prints once per browser (it sets a cookie), or send `Authorization: Bearer
    # <token>`. The token is random per start; BACKLOG_BROWSER_TOKEN (16+ characters) keeps it across
    # restarts. Anyone who holds it can edit tasks, so treat the URL as a password.
    test -x {{ board_dir }}/dist/backlog || { echo "no build in {{ board_dir }}: run just board-build (or set BACKLOG_BOARD_DIR)" >&2; exit 1; }
    test -f backlog/config.yml || { echo "no backlog/ here: run {{ board_dir }}/dist/backlog init" >&2; exit 1; }
    host={{ quote(host) }}
    if [ -z "$host" ]; then
        # The source address of the default route, i.e. this machine's LAN address.
        host=$(ip -4 route get 1.1.1.1 2>/dev/null | awk '{for (i = 1; i < NF; i++) if ($i == "src") { print $(i + 1); exit }}' || true)
        host=${host:-127.0.0.1}
    fi
    echo "board on http://$host:{{ port }} (open the ?token= URL printed below unless the host is 127.0.0.1)" >&2
    exec {{ board_dir }}/dist/backlog browser --port {{ port }} --host "$host" --no-open
