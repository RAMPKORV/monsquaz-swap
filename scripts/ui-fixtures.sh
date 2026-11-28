#!/usr/bin/env bash
# Generate the host UI demo fixtures from the real engine.
# Usage: scripts/ui-fixtures.sh          # write ui/src/data/fixtures
#        scripts/ui-fixtures.sh --check  # fail when the fixtures are stale
set -euo pipefail
cd "$(dirname "$0")/.."

TARGET="ui/src/data/fixtures"
cargo build --quiet -p swap-e2e --features bridge --bin ui-fixtures

if [ "${1:-}" = "--check" ]; then
  OUT="$(mktemp -d)"
  trap 'rm -rf "$OUT"' EXIT
  ./target/debug/ui-fixtures "$OUT" >/dev/null
  if ! diff -r "$TARGET" "$OUT" >/dev/null; then
    echo "ui-fixtures: the committed fixtures are stale. Run scripts/ui-fixtures.sh and commit the result." >&2
    diff -r "$TARGET" "$OUT" | head -40 >&2
    exit 1
  fi
  echo "ui-fixtures: the fixtures match the engine"
  exit 0
fi

./target/debug/ui-fixtures "$TARGET"
