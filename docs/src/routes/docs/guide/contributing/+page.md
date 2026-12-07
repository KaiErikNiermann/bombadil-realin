---
title: Contributing
description: Run the site locally, and the checks it has to pass.
---

# Contributing

The library lives at the root of [its repository](https://github.com/KaiErikNiermann/bombadil-realin) and this site in `docs/`. Say here how to set up the library itself and which checks it runs; the sections below cover the site.

## Running the site

The site's tasks are in `docs/docs.just`, which the repository's Justfile imports:

```bash
pnpm install          # the library and the site's packages
just docs-lint-venv   # semgrep for the site's lint, once
just docs             # dev server with live reload
```

The dev server runs at `http://localhost:5176`. It builds the library first, since the site reads its types.

## Checks

`just docs-check` runs what the site must pass before a push:

- `svelte-check` over the site's TypeScript and Svelte, with warnings as errors.
- Prettier, then ESLint with typescript-eslint, sonarjs, unicorn and security, and `@eslint/css` for the stylesheets.
- Stylelint, which requires every colour, size and spacing to come from a token in `src/styles/tokens.css`.
- semgrep with the rules in `.semgrep/`, for styling rules that live in markup.
- The static build, which fails on a link or #fragment that leads nowhere, a snippet that does not compile or a TypeDoc warning.

## Publishing

`just docs-build-pages` builds the site as GitHub Pages serves it, under `/bombadil-realin`, and `just docs-preview` serves the last build. The workflow in `.github/workflows/docs.yml` checks the site on pull requests and deploys it from `main`.
