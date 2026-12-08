set shell := ["bash", "-eu", "-o", "pipefail", "-c"]
set dotenv-load

# The documentation site's recipes (docs-*).
import 'docs/docs.just'

# The repository on GitHub, named so gh never has to guess it.
repo := "KaiErikNiermann/bombadil-realin"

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

# Pack the npm package with the realin binary in it, into DEST (default: the artifacts folder)
pack dest=(artifacts / "pack"): build
    #!/usr/bin/env bash
    set -euo pipefail
    link="{{ binary_link }}"
    built="$(readlink -f "$link")"
    # npm and pnpm drop a symlink from a tarball without a word, so the link `build` makes for
    # development is swapped for the binary itself while packing, and put back afterwards.
    trap 'ln -sfn "$built" "$link"' EXIT
    cp --remove-destination "$built" "$link"
    mkdir -p "{{ dest }}"
    # npm, not the repository's pnpm 10: its pack writes the binary with mode 0644 (only `bin`
    # entries keep their execute bits), so it would install as a file that cannot be run.
    name="$(cd packages/bombadil-realin && env -u npm_config_virtual_store_dir -u npm_config_package_import_method npm pack --pack-destination "{{ dest }}" | tail -n 1)"
    tarball="{{ dest }}/$name"
    check="$(mktemp -d -p "{{ artifacts }}")"
    tar xzf "$tarball" -C "$check"
    # The binary must be in the tarball, executable as packed, and run.
    test -x "$check/package/binaries/realin-linux-x64" || { echo "error: $tarball has no executable binary" >&2; exit 1; }
    "$check/package/binaries/realin-linux-x64" --version
    rm -rf "$check"
    echo "$tarball"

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

# The stylesheets of `realin view`'s page, with the documentation site's stylelint rules
check-view:
    pnpm --dir docs exec stylelint ../crates/realin/src/view/tokens.css ../crates/realin/src/view/view.css

# Copy-paste detection (jscpd, settings in .jscpd.json)
check-dupes:
    pnpm exec jscpd

# --- Combined ---

# Build the binary and the npm package
build: build-rust build-ts

# The pre-push gate: Rust and TypeScript checks, tests that need no browser, rules, copies, docs
check: check-rust check-ts test-ts check-semgrep check-view check-dupes docs-check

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

# Measure real input's overhead next to CDP input and headless Bombadil (5 x 30 s: about 33 min)
bench-overhead samples="5" time="30": build-rust
    node bench/overhead.ts --samples "{{ samples }}" --time "{{ time }}" --out "{{ artifacts }}/bench/overhead"

# Step the wall clock (sudo) during a demo run; mode flip (+-step s each second) or hold
clock-step step="5" time="30" mode="flip": build-rust
    scripts/clock-step/run.sh "{{ step }}" "{{ time }}" "{{ mode }}"

# Summarise run folders side by side (default: every run)
report *dirs: build-rust
    "{{ binary_link }}" report {{ if dirs == "" { runs / "*" } else { dirs } }}

# Delete every run folder
clean-runs:
    rm -rf "{{ runs }}" && mkdir -p "{{ runs }}"

# --- Versioning ---

# Show the current version
version:
    @just _version

# Internal: print the version from its source of truth, the npm package
_version:
    @node -p "require('./packages/bombadil-realin/package.json').version"

# Internal: write the version into the npm package, the crate and Cargo.lock
_sync-versions version:
    #!/usr/bin/env bash
    set -euo pipefail
    version="{{ version }}"
    # The pnpm store settings this Justfile exports mean nothing to npm, which warns about them.
    (cd packages/bombadil-realin && env -u npm_config_virtual_store_dir -u npm_config_package_import_method npm version "$version" --no-git-tag-version --allow-same-version >/dev/null)
    sed -i "0,/^version = .*/s//version = \"$version\"/" crates/realin/Cargo.toml
    cargo update -p realin --offline >/dev/null
    echo "Synced every version to $version"

# Internal: strip an optional leading 'v' and validate X.Y.Z[-pre] (prints it)
_normalize-version version:
    #!/usr/bin/env bash
    set -euo pipefail
    v="{{ version }}"
    v="${v#v}"
    if [[ ! "$v" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]]; then
      echo "error: invalid version '{{ version }}', expected X.Y.Z (a leading v is allowed)" >&2
      exit 1
    fi
    printf '%s' "$v"

# Internal: the next version for a bump kind (major | minor | patch)
_bumped kind:
    #!/usr/bin/env bash
    set -euo pipefail
    IFS='.' read -r major minor patch <<< "$(just _version | cut -d- -f1)"
    case "{{ kind }}" in
      major) echo "$((major + 1)).0.0" ;;
      minor) echo "$major.$((minor + 1)).0" ;;
      patch) echo "$major.$minor.$((patch + 1))" ;;
      *) echo "error: bump kind must be major, minor or patch, not '{{ kind }}'" >&2; exit 1 ;;
    esac

# --- Release ---

# Bump (major | minor | patch), check, commit, tag, push; then `just gh-release NOTES.md`
release kind="patch":
    #!/usr/bin/env bash
    set -euo pipefail
    just _clean-tree
    just _release "$(just _bumped {{ kind }})"

# Release an exact version (same steps as `release`)
release-version version:
    #!/usr/bin/env bash
    set -euo pipefail
    just _clean-tree
    just _release "$(just _normalize-version {{ version }})"

# Internal: sync, check, commit, tag and push. On a failed check the bump stays in
# place: fix it and re-run `just _release X.Y.Z`, or `git checkout -- .` to drop it.
_release version:
    #!/usr/bin/env bash
    set -euo pipefail
    version="{{ version }}"
    just _sync-versions "$version"
    just check
    git add -u
    git commit -m "chore(release): $version"
    git tag "v$version"
    git push
    git push origin "v$version"
    echo "Tagged and pushed v$version. Next: just gh-release NOTES.md, then just watch-release"

# Internal: refuse to release from a tree with uncommitted changes
_clean-tree:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
      echo "error: commit or stash your changes first; a release commit holds only the version." >&2
      exit 1
    fi

# Create the GitHub release for the current version; notes from a file, else a draft
gh-release notes="":
    #!/usr/bin/env bash
    set -euo pipefail
    tag="v$(just _version)"
    if [ -n "{{ notes }}" ]; then
      gh release create "$tag" -R {{ repo }} --title "$tag" --notes-file "{{ notes }}"
    else
      gh release create "$tag" -R {{ repo }} --title "$tag" --notes "" --draft
      echo "Created $tag as a draft: write its notes on GitHub, then publish it."
    fi

# Watch a release's binary build for its tag, then check both binaries are attached
watch-release tag="":
    #!/usr/bin/env bash
    set -euo pipefail
    tag="{{ tag }}"
    tag="${tag:-v$(just _version)}"
    # The run is found by its tag, never as "the latest run": other pushes share the list.
    run=""
    for _ in $(seq 1 30); do
      run=$(gh run list -R {{ repo }} --workflow release.yml --branch "$tag" -L 1 --json databaseId --jq '.[0].databaseId // empty')
      [ -n "$run" ] && break
      sleep 10
    done
    if [ -z "$run" ]; then echo "error: no release run for $tag after 5 minutes" >&2; exit 1; fi
    gh run watch "$run" -R {{ repo }} --exit-status --interval 30
    assets=$(gh release view "$tag" -R {{ repo }} --json assets --jq '[.assets[].name] | join(" ")')
    for arch in x64 arm64; do
      [[ " $assets " == *" realin-linux-$arch.tar.gz "* ]] || { echo "error: $tag has no realin-linux-$arch.tar.gz" >&2; exit 1; }
    done
    echo "$tag has both binaries attached"

# Build and attach the binaries for an existing release tag again
rerun-release tag:
    gh workflow run release.yml -R {{ repo }} -f tag="{{ tag }}"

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
