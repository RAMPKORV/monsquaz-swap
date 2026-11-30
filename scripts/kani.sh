#!/usr/bin/env bash
# Kani: bounded panic, overflow, and out-of-bounds proofs for small pure
# functions (MSW-135).
#
# The harnesses live behind #[cfg(kani)] in the product crates. Each one has an
# explicit input bound. Kani proves safety inside the bound; it does not prove
# functional correctness at scale.
#
# Usage:
#   scripts/kani.sh              run every harness
#   scripts/kani.sh --check      check the pinned Kani version and list harnesses
#   scripts/kani.sh --mutations  break each guard and require Kani to fail (D-075)
#
# Requirements: Kani 0.68.0.
#   cargo install --locked kani-verifier --version 0.68.0
#   cargo kani setup
set -euo pipefail
cd "$(dirname "$0")/.."

KANI_PIN="0.68.0"

if ! command -v kani >/dev/null 2>&1; then
  cat >&2 <<EOF
Kani is not installed. Install the pinned version:
  cargo install --locked kani-verifier --version $KANI_PIN
  cargo kani setup
EOF
  exit 1
fi

installed="$(kani --version | awk 'NR == 1 {print $4}')"
if [ "$installed" != "$KANI_PIN" ]; then
  echo "kani: expected $KANI_PIN, found $installed" >&2
  echo "Install the pin: cargo install --locked kani-verifier --version $KANI_PIN" >&2
  exit 1
fi

run() {
  echo "== kani: $*"
  cargo kani "$@"
}

if [ "${1:-}" = "--mutations" ]; then
  exec python3 scripts/kani-mutations.py
fi

if [ "${1:-}" = "--check" ]; then
  echo "kani $installed (pinned)"
  cat <<'EOF'
harnesses:
  swap-core     group_sizes_cover_the_roster
  swap-core     the_default_cadence_stays_in_range
  swap-files    detect_kind_is_total_for_a_short_prefix
  swap-files    the_size_arithmetic_is_exact
  swap-files    zero_clears_only_an_in_bounds_range
  swap-files    an_mpeg_frame_always_moves_the_walk_forward
  swap-files    a_syncsafe_size_is_total_and_bounded
  swap-discord  a_safe_segment_is_total_and_sound
EOF
  exit 0
fi

case "${1:-}" in
  ""|--all)
    # Custom-ID segment predicate: every bounded UTF-8 segment is total and a
    # safe segment is ASCII, non-empty, and within the bound.
    run -p swap-discord --no-default-features --harness a_safe_segment_is_total_and_sound
    # Parser bounds: byte sniffing, the checked size arithmetic, and the
    # in-bounds range clear.
    run -p swap-files --harness detect_kind_is_total_for_a_short_prefix
    run -p swap-files --harness the_size_arithmetic_is_exact
    run -p swap-files --harness zero_clears_only_an_in_bounds_range
    # Audio tag scrub (MSW-182): the MPEG frame walk always moves forward and
    # an ID3v2 syncsafe size is bounded.
    run -p swap-files --harness an_mpeg_frame_always_moves_the_walk_forward
    run -p swap-files --harness a_syncsafe_size_is_total_and_bounded
    # Scheduler arithmetic: no participant disappears and the cadence stays in
    # the event.
    run -p swap-core --harness group_sizes_cover_the_roster
    run -p swap-core --harness the_default_cadence_stays_in_range
    ;;
  *)
    echo "usage: scripts/kani.sh [--check|--all|--mutations]" >&2
    exit 2
    ;;
esac

echo "== kani OK ($installed) =="
