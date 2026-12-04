#!/usr/bin/env bash
# Browser regression tests: release build, then Playwright against tests/fixtures data.
# Usage: tests/browser/run.sh [playwright test args...]. Needs node, npm and Chrome
# (PW_CHANNEL=bundled uses Playwright's own Chromium instead).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
(cd "$here/../.." && dx build --platform web --release)
cd "$here"
[[ -d node_modules/@playwright/test ]] || npm ci --no-audit --no-fund </dev/null
exec npx --no-install playwright test "$@" </dev/null
