# Recipes for the documentation site in docs/. The repository's
# Justfile imports this file (`import 'docs/docs.just'`), so the
# recipes run from the repository root. Rendered by svelte-docs-template;
# change it there and pull the change in with `copier update`.

# --- Docs ---

# Install semgrep into the Poetry venv the docs lint uses (once)
docs-lint-venv:
    cd docs/.lint && poetry install --no-root

# Serve the docs site with live reload on port 5176
docs:
    pnpm --dir docs run dev

# Type-check, lint and build the docs site (what CI runs)
docs-check:
    pnpm --dir docs run verify

# Format the docs site's sources with prettier
docs-format:
    pnpm --dir docs run format

# Build the docs site as GitHub Pages serves it (under /bombadil-realin)
docs-build-pages:
    BASE_PATH=/bombadil-realin pnpm --dir docs run build

# Serve the last docs build
docs-preview:
    pnpm --dir docs run preview
