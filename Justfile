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

# Step the wall clock (sudo) during a demo run; mode flip (+-step s each second) or hold
clock-step step="5" time="30" mode="flip": build-rust
    scripts/clock-step/run.sh "{{ step }}" "{{ time }}" "{{ mode }}"

# Summarise run folders side by side (default: every run)
report *dirs: build-rust
    "{{ binary_link }}" report {{ if dirs == "" { runs / "*" } else { dirs } }}

# Delete every run folder
clean-runs:
    rm -rf "{{ runs }}" && mkdir -p "{{ runs }}"
