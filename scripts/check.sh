#!/usr/bin/env bash
# One command that proves the repo is healthy.
# Lean by design: tracker structure, spec gates, UI, Rust, and formal checks.
# No PRD gate.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ -d "$HOME/.npm-global/bin" ]; then
  export PATH="$HOME/.npm-global/bin:$PATH"
fi

echo "== tracker =="
skipped=()
if [ -f .project/project.db ]; then
  python3 tools/project/cli.py doctor
  python3 -m unittest discover -s tests -p 'test_tracker_smoke.py' -v
else
  echo "tracker: SKIPPED (no .project/project.db in this worktree; run the tracker checks from the main checkout)"
  skipped+=("tracker — no database")
fi

echo "== spec gates =="
node --test scripts/tests/
node scripts/ste-lint.mjs
node scripts/copy-lint.mjs
node scripts/evidence-check.mjs
node scripts/trace-scenarios.mjs --check
node scripts/shortcut-debt.mjs --check
node scripts/check-screenshots.mjs
scripts/requirements-check.sh --check

echo "== ui fixtures =="
scripts/ui-fixtures.sh --check
node scripts/fixtures-check.mjs

echo "== ui =="
if ! command -v pnpm >/dev/null 2>&1; then
  echo "pnpm is required (corepack enable or npm i -g pnpm@12)" >&2
  exit 1
fi
pnpm --dir ui typecheck
pnpm --dir ui test
pnpm --dir ui lint:scss
# src-tauri embeds ui/dist at compile time through generate_context!.
pnpm --dir ui build

echo "== determinism =="
# MSW-256: two captures of one commit must be identical, or the pixel diff
# cannot gate product CSS. It captures 652 screens twice, so CI runs it and a
# laptop opts in with CHECK_PIXEL=1; the rest of the local gate stays quick.
if [ "${CHECK_PIXEL:-0}" = "1" ] || [ "${CI:-}" = "true" ]; then
  set +e
  scripts/pixel-diff-selftest.sh
  determinism=$?
  set -e
  case "$determinism" in
    0) ;;
    3) skipped+=("determinism — the capture itself failed (not a pixel difference)") ;;
    77) skipped+=("determinism — no browser or tool (see the reason above)") ;;
    *)
      echo "determinism: FAILED (two captures of one commit differ)" >&2
      echo "Fix docs/ui/capture.sh before you change CSS; see MSW-256." >&2
      exit 1
      ;;
  esac
else
  skipped+=("determinism — set CHECK_PIXEL=1 (CI runs it)")
fi

echo "== design =="
scripts/design-check.sh

echo "== rust =="
cargo fmt --all -- --check

echo "== lint =="
# The non-Rust linters (MSW-146). A missing tool prints "skipped (tool
# missing)"; a finding fails the gate.
scripts/lint.sh

cargo clippy --workspace --all-targets -- -D warnings
# The e2e bridge compiles the host with the `e2e` feature. Clippy does not
# enable the bridge feature, so check it here; a broken e2e build stays hidden.
cargo check -p swap-e2e --features bridge
cargo test --workspace
cargo test -p swap-discord --features test-proxy --test setup_http

echo "== trace =="
scripts/trace-check.sh

echo "== formal =="
if command -v java >/dev/null 2>&1; then
  scripts/formal/check.sh
else
  set +e
  node scripts/formal/changed.mjs main >/dev/null 2>&1
  mapped=$?
  set -e
  if [ "$mapped" -eq 2 ]; then
    echo "formal: FAILED (cannot compare the base or parse specs/tla/mapping.json)" >&2
    echo "Check the main ref and the mapping file, then rerun scripts/check.sh." >&2
    exit 1
  fi
  if [ "$mapped" -eq 0 ]; then
    echo "formal: FAILED (a mapped change needs java)" >&2
    echo "Install java, run scripts/formal/check.sh, and record the output as formal evidence." >&2
    exit 1
  fi
  echo "formal: SKIPPED (no java; no mapped change)"
  skipped+=("formal — no java")
fi

if [ "${#skipped[@]}" -eq 0 ]; then
  echo "== check OK (skipped: none) =="
else
  joined="$(printf '%s; ' "${skipped[@]}")"
  echo "== check OK (skipped: ${joined%; }) =="
fi
