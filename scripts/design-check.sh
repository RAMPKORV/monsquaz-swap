#!/usr/bin/env bash
# Build the pinned Refract CLI, start the demo host, and run the design gate.
# Usage: scripts/design-check.sh [--only <page>] [--update-baseline] [--baseline-issue MSW-###]
set -euo pipefail
cd "$(dirname "$0")/.."

if [ -d "$HOME/.npm-global/bin" ]; then
  export PATH="$HOME/.npm-global/bin:$PATH"
fi

if ! command -v pnpm >/dev/null 2>&1; then
  echo "pnpm is required for the design gate" >&2
  exit 1
fi

node --test scripts/design-rules.test.mjs scripts/tests/design-runs.test.mjs \
  scripts/tests/token-parity.test.mjs >/dev/null || {
  echo "design: the rule unit tests failed." >&2
  echo "design: run node --test scripts/design-rules.test.mjs scripts/tests/design-runs.test.mjs scripts/tests/token-parity.test.mjs" >&2
  exit 1
}

CACHE="$(scripts/install-refract.sh)"
BASE_PORT="${DESIGN_PORT:-4199}"
PORT=""
# A port probe must never wait for a socket that accepts and never answers.
for offset in 0 1 2 3 4 5 6 7 8 9; do
  candidate=$((BASE_PORT + offset))
  if ! curl -s --max-time 2 -o /dev/null "http://127.0.0.1:$candidate/"; then
    PORT="$candidate"
    break
  fi
done
if [ -z "$PORT" ]; then
  echo "design: no free port near $BASE_PORT" >&2
  exit 1
fi

mkdir -p target
LOG="$PWD/target/design-preview-$PORT.log"

(
  cd ui
  # --bypass-lock: Vite refuses a second dev server for the same project, and a
  # preview left by another worktree would otherwise make this gate fail with a
  # lock error that has nothing to do with the design.
  VITE_DEMO=1 exec ./node_modules/.bin/vite \
    --host 127.0.0.1 \
    --port "$PORT" \
    --strictPort \
    --bypass-lock
) >"$LOG" 2>&1 &
SERVER_PID=$!
trap 'kill "$SERVER_PID" 2>/dev/null || true; wait "$SERVER_PID" 2>/dev/null || true' EXIT

ready=""
for _ in $(seq 1 60); do
  if ! kill -0 "$SERVER_PID" 2>/dev/null; then
    echo "design: the demo server exited during startup. See $LOG" >&2
    tail -n 20 "$LOG" >&2
    exit 1
  fi
  if curl -s --max-time 2 -o /dev/null "http://127.0.0.1:$PORT/"; then
    ready=1
    break
  fi
  sleep 0.5
done

if [ -z "$ready" ]; then
  echo "design: the demo server did not answer on port $PORT within 30s. See $LOG" >&2
  tail -n 20 "$LOG" >&2
  exit 1
fi

REFRACT_CACHE="$CACHE" DESIGN_BASE_URL="http://127.0.0.1:$PORT" \
  node scripts/design-check.mjs "$@"
