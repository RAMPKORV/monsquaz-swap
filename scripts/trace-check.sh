#!/usr/bin/env bash
# TLA+ trace validation (MSW-106).
#
# Replays every golden NDJSON trace against the action predicates in
# specs/tla/*.tla, then runs the corrupted-trace and checker-mutation self-test.
# The trace emitter is checked by `cargo test -p swap-sim --test trace`.
#
# Usage:
#   scripts/trace-check.sh          # replay and self-test
#   scripts/trace-check.sh --emit   # regenerate the golden traces first
set -euo pipefail
cd "$(dirname "$0")/.."

case "${1:-}" in
  "")
    ;;
  --emit)
    if [ "$#" -ne 1 ]; then
      echo "usage: scripts/trace-check.sh [--emit]" >&2
      exit 2
    fi
    cargo run -q -p swap-sim --bin emit-trace -- --out specs/tla/traces
    ;;
  *)
    echo "usage: scripts/trace-check.sh [--emit]" >&2
    exit 2
    ;;
esac

traces=(specs/tla/traces/*.ndjson)
if [ ! -e "${traces[0]}" ]; then
  echo "trace: FAILED (no golden traces under specs/tla/traces)" >&2
  exit 1
fi

python3 scripts/trace_check.py --require-coverage "${traces[@]}"
python3 scripts/trace_check.py --selftest
