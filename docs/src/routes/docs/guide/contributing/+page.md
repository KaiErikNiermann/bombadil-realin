---
title: Development
description: The repository's layout, its checks and tests, how releases are made, and how this site is built.
---

# Development

## Layout

| Path | What |
| --- | --- |
| `crates/realin` | The Rust library and the `realin` binary: the CDP proxy, the XTest and EIS input, the harness (Xvfb or KWin, headed Chrome, a page server, Bombadil) and run summaries |
| `packages/bombadil-realin` | The npm package: the TypeScript API (`run`, `startProxy`, `report`) and the `realin` command, shipping the binary as Bombadil's package ships its own |
| `examples/` | The probe and demo pages and their Bombadil specifications |
| `docs/` | This site |

Building needs Rust 1.94 or later, Node 22 or later, pnpm 10 and [just](https://just.systems/); the tests and runs need the [requirements](/docs/installation#requirements) of the routes they use.

```bash
just setup                  # npm dependencies, Bombadil included
just build                  # the realin binary and the npm package
just demo 60s               # the three demo runs, then a summary
just probe 45s              # the event probe through both routes
just probe-keys 45s         # the key and text probe through both routes
just run rows.html examples/specs/rows.ts x11 2m --exit-on-violation
just run rows.html examples/specs/rows.ts wayland 2m
just report                 # summarise every run folder
```

Cargo's target folder, the npm package store and run folders go under `$REALIN_ARTIFACTS` (default `.artifacts/`) and `$CARGO_TARGET_DIR`; set both in `.env` to put them on another disk.

## Checks

`just check` is the gate the pre-push hook (`scripts/checks.sh`) and CI run:

- Rust: rustfmt, clippy with `pedantic` and `-D warnings`, unit tests, and cargo-deny (`just check-rust`).
- TypeScript: a strict `tsconfig` (`noUncheckedIndexedAccess`, `exactOptionalPropertyTypes`, `noImplicitOverride`), ESLint with typescript-eslint's strict type-checked rules, sonarjs, unicorn and security, and vitest (`just check-ts`, `just test-ts`). The example specifications are type-checked against Bombadil's own types.
- The project's semgrep rules, with their planted test cases (`just check-semgrep`), and copy detection with jscpd (`just check-dupes`).

`just test-e2e` runs the demo through the `cdp` and `x11` routes in a browser (about 25 s) and checks that only X11 input fails, and that the fixed page meets triple clicks without failing.

The timing tests also run under a stepping wall clock (`crates/realin/src/stepped_clock.rs`): the fixture runs the test again in a child process with [libfaketime](https://github.com/wolfcw/libfaketime) preloaded and moves its wall clock an hour per 250 ms, once only back and once only ahead, leaving the monotonic clock alone. These tests need libfaketime (`pacman -S libfaketime`, `apt install libfaketime`; `REALIN_LIBFAKETIME` names another copy). Bombadil's binary is statically linked, so libfaketime cannot reach it; `just clock-step` steps the real system clock instead and needs sudo.

## CI

`.github/workflows/ci.yml` runs the gate split by area. A first job works out which paths a change touches, and each job runs only when its inputs changed: formatting, ESLint, semgrep and jscpd for any change outside Markdown and `docs/`; clippy, the Rust tests and cargo-deny for the crate; type checks and unit tests on Node 22 and 24, and the end-to-end demo on Xvfb, for the package, the examples or the crate. A change to Markdown alone runs nothing but that first job. `.github/workflows/docs.yml` checks this site and deploys it.

## Releases

`just release patch` (or `minor`, `major`) bumps the version in the crate and the package, runs `just check`, commits, tags and pushes. `just gh-release NOTES.md` publishes the GitHub release, after which `release.yml` builds `realin-linux-x64` and `realin-linux-arm64`, runs the Rust tests on each, and attaches both with checksums; `just watch-release` waits for that.

## This site

The site is SvelteKit with mdsvex in `docs/`, made from a Copier template. Its recipes are in `docs/docs.just`, which the repository's Justfile imports:

```bash
just docs-lint-venv   # semgrep for the site's lint, once
just docs             # dev server on http://localhost:5176
just docs-check       # type check, lint and build: what CI runs
```

Pages are Markdown files under `docs/src/routes/docs/`, listed in `docs/src/lib/nav.ts` in reading order. TypeScript snippets are type-checked against the package when the site is built, so a renamed export fails the build; a sketch opts out with `notwoslash` after the language. The API reference is generated from the package's doc comments with TypeDoc. Keep each paragraph on one line: the browser wraps it.
