#!/usr/bin/env bash
# Prove the screenshot harness is deterministic (MSW-256).
#
#   scripts/pixel-diff-selftest.sh [REF]        REF defaults to HEAD
#
# Capture one commit twice and compare. Two runs of the same commit must report
# 0 changed screens, or scripts/pixel-diff.sh cannot gate product CSS.
#
# Exit codes: 0 pass, 1 the two captures differ, 77 skipped with a printed
# reason (a browser or a tool is missing). scripts/check.sh treats 77 as a
# skip, not a failure.
set -euo pipefail
cd "$(dirname "$0")/.."

skip() {
  echo "pixel-diff-selftest: SKIPPED — $1" >&2
  exit 77
}

for tool in git node pnpm compare; do
  command -v "$tool" >/dev/null 2>&1 || skip "$tool is not installed"
done

browser="${CHROMIUM:-chromium}"
command -v "$browser" >/dev/null 2>&1 || skip "no browser: install chromium or set CHROMIUM"

# A browser that cannot start a headless page cannot capture anything.
if ! "$browser" --headless=new --no-sandbox --disable-gpu --dump-dom \
  about:blank >/dev/null 2>&1; then
  skip "the browser did not render a headless page"
fi

ref="${1:-HEAD}"
echo "pixel-diff-selftest: capturing $ref twice"
set +e
scripts/pixel-diff.sh "$ref" "$ref"
status=$?
set -e
if [ "$status" -eq 3 ]; then
  echo "pixel-diff-selftest: the capture itself failed, so determinism is unproven" >&2
  exit 3
fi
exit "$status"
