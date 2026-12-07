set shell := ["bash", "-eu", "-o", "pipefail", "-c"]
set dotenv-load

# Where the venv, npm packages, Chrome profiles and run folders go. Set REALIN_ARTIFACTS in .env
# to put them on another disk.
artifacts := env("REALIN_ARTIFACTS", justfile_directory() / ".artifacts")
runs := artifacts / "runs"

export REALIN_ARTIFACTS := artifacts
export POETRY_VIRTUALENVS_PATH := env("POETRY_VIRTUALENVS_PATH", artifacts / "venvs")
export npm_config_virtual_store_dir := artifacts / "node_modules/.pnpm"
export npm_config_package_import_method := "copy"

default:
    @just --list

# --- Development setup ---

# Install the Python package and Bombadil (stored under the artifacts folder)
setup:
    mkdir -p "{{ runs }}"
    poetry install
    pnpm install

# --- Python ---

# Format the Python sources
fmt:
    poetry run ruff format src
    poetry run ruff check --fix src

# Format check, lint and strict type-check: the pre-push gate
check:
    poetry run ruff format --check src
    poetry run ruff check src
    poetry run pyright

# --- Runs ---

# Run SPEC against pages/PAGE with mouse input through `cdp` or `x11`
run page spec input="x11" time="60s" *flags:
    poetry run python -m realin.run "{{ page }}" "{{ spec }}" --input "{{ input }}" --time-limit "{{ time }}" {{ flags }}

# The demo: the bugged page through CDP and X11, the fixed page through X11, then a summary
demo time="60s":
    #!/usr/bin/env bash
    set -uo pipefail
    just run rows.html specs/rows.ts cdp "{{ time }}" --name demo-cdp
    just run rows.html specs/rows.ts x11 "{{ time }}" --name demo-x11
    just run 'rows.html?fixed' specs/rows.ts x11 "{{ time }}" --name demo-fixed-x11
    just report "{{ runs }}"/demo-{cdp,x11,fixed-x11}

# Log every mouse and pointer event the probe page gets through each input route
probe time="45s":
    #!/usr/bin/env bash
    set -uo pipefail
    just run probe.html specs/probe.ts cdp "{{ time }}" --name probe-cdp
    just run probe.html specs/probe.ts x11 "{{ time }}" --name probe-x11
    just report "{{ runs }}"/probe-{cdp,x11}

# Summarise run folders side by side (default: every run)
report *dirs:
    poetry run python -m realin.report {{ if dirs == "" { runs / "*" } else { dirs } }}

# Delete every run folder
clean-runs:
    rm -rf "{{ runs }}" && mkdir -p "{{ runs }}"
