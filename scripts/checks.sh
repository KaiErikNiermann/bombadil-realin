#!/usr/bin/env bash
# Pre-push gate: the same checks as `just check`.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
exec just check
