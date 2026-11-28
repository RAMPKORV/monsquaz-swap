#!/usr/bin/env bash
# Miri: the undefined-behaviour backstop for the pure and codec tests.
#
# The pinned nightly is the one that carries a working Miri. Miri is far slower
# than the normal test run, so each mode runs a bounded, high-value set. The
# scheduled CI job runs --all; a pull request runs the path-filtered job.
#
# Usage:
#   scripts/miri.sh --core     domain, scheduler, ledger, reveal, async queue
#   scripts/miri.sh --db       SQLite value codec (no SQLite FFI calls)
#   scripts/miri.sh --parser   custom-ID codec, module scrub, intake policy
#   scripts/miri.sh --all      every mode
#
# Requirements: rustup with the pinned toolchain and the miri component.
#   rustup toolchain install nightly-2026-11-20 --component miri
#   cargo +nightly-2026-11-20 miri setup
set -euo pipefail
cd "$(dirname "$0")/.."

TOOLCHAIN="${MIRI_TOOLCHAIN:-nightly-2026-11-20}"

if ! command -v rustup >/dev/null 2>&1 || ! cargo "+$TOOLCHAIN" miri --version >/dev/null 2>&1; then
  cat >&2 <<EOF
Miri is not available for $TOOLCHAIN.
Install it once:
  rustup toolchain install $TOOLCHAIN --component miri
  cargo +$TOOLCHAIN miri setup
Then run this script again. Set MIRI_TOOLCHAIN to use another pinned nightly.
EOF
  exit 1
fi

# Proptest reads the current directory to persist a failing seed. Miri
# isolation refuses getcwd, so the run needs isolation off. The tests use no
# network and no database. The case count stays small because Miri interprets
# every case.
export MIRIFLAGS="${MIRIFLAGS:--Zmiri-disable-isolation}"
export PROPTEST_CASES="${PROPTEST_CASES:-4}"
export PROPTEST_MAX_SHRINK_ITERS="${PROPTEST_MAX_SHRINK_ITERS:-0}"

run() {
  echo "== miri: $*"
  cargo "+$TOOLCHAIN" miri test "$@"
}

core() {
  # The ledger property test asks proptest for a new seed; the fixed cases below
  # cover the same transitions. The state machine and the full schedule are the
  # expensive parts, so run the single full-event case, not the generated set.
  run -p swap-core --lib -- ledger:: --skip seen_pairs_never_duplicate
  run -p swap-core --lib -- state::
  run -p swap-core --lib -- reveal::
  run -p swap-core --lib -- async_queue::
  run -p swap-core --lib -- groups::
  run -p swap-core --lib -- a_full_event_has_no_repeats_or_own_tracks
}

db() {
  # Every other swap-db test calls SQLite through FFI, and Miri cannot execute
  # foreign code. The plain-string codec is pure and is the only DB test that
  # Miri can check.
  run -p swap-db --lib -- codec::tests
}

parser() {
  run -p swap-discord --no-default-features --lib -- custom_id
  run -p swap-files --lib -- policy::tests
  run -p swap-files --lib -- scrub::tests \
    --skip scrubbing_arbitrary_bytes_never_panics \
    --skip scrubbing_a_structured_header_never_panics
}

case "${1:---core}" in
  --core) core ;;
  --db) db ;;
  --parser) parser ;;
  --all) core; db; parser ;;
  *)
    echo "usage: scripts/miri.sh [--core|--db|--parser|--all]" >&2
    exit 2
    ;;
esac

echo "== miri OK ($TOOLCHAIN) =="
