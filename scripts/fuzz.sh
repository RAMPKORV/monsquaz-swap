#!/usr/bin/env bash
# cargo-fuzz: the module-header parser, the audio tag scrub (MSW-182), the zip
# intake, and the custom-ID codec (MSW-135).
#
# The targets are in-memory. They read no file and open no socket; the corpus is
# the only input. A pull request builds the targets. Nightly runs each target
# for a bounded time and uploads a crash artifact.
#
# Usage:
#   scripts/fuzz.sh --check              build every target, run none
#   scripts/fuzz.sh --run                run each target for FUZZ_SECONDS (60)
#   scripts/fuzz.sh --nightly            run each target for FUZZ_NIGHTLY_SECONDS (120)
#
# Requirements: rustup nightly and cargo-fuzz 0.13.2.
#   rustup toolchain install nightly-2026-11-20
#   cargo install cargo-fuzz --locked --version 0.13.2
set -euo pipefail
cd "$(dirname "$0")/.."

TOOLCHAIN="${FUZZ_TOOLCHAIN:-nightly-2026-11-20}"
FUZZ_SECONDS="${FUZZ_SECONDS:-60}"
FUZZ_NIGHTLY_SECONDS="${FUZZ_NIGHTLY_SECONDS:-120}"
TARGETS=(module_header audio_tags zip_intake custom_id link_parse)

if ! command -v rustup >/dev/null 2>&1; then
  cat >&2 <<EOF
rustup is required for cargo-fuzz.
Install it once:
  rustup toolchain install $TOOLCHAIN
  cargo install cargo-fuzz --locked --version 0.13.2
Then run this script again.
EOF
  exit 1
fi

fuzz_version="$(cargo "+$TOOLCHAIN" fuzz --version 2>/dev/null || true)"
if [[ "$fuzz_version" != *"0.13.2"* ]]; then
  cat >&2 <<EOF
cargo-fuzz 0.13.2 is required; found: ${fuzz_version:-none}.
Install it once:
  rustup toolchain install $TOOLCHAIN
  cargo install cargo-fuzz --locked --version 0.13.2
Then run this script again.
EOF
  exit 1
fi

mode="${1:---run}"

build() {
  echo "== fuzz: build all targets ($TOOLCHAIN)"
  cargo "+$TOOLCHAIN" fuzz build
}

run_target() {
  local target="$1"
  local seconds="$2"
  echo "== fuzz: $target for ${seconds}s"
  cargo "+$TOOLCHAIN" fuzz run "$target" -- \
    -max_total_time="$seconds" \
    -rss_limit_mb=2048
}

case "$mode" in
  --check)
    build
    echo "== fuzz build OK =="
    ;;
  --run)
    build
    for target in "${TARGETS[@]}"; do
      run_target "$target" "$FUZZ_SECONDS"
    done
    echo "== fuzz run OK (no crash) =="
    ;;
  --nightly)
    build
    for target in "${TARGETS[@]}"; do
      run_target "$target" "$FUZZ_NIGHTLY_SECONDS"
    done
    echo "== fuzz run OK (no crash) =="
    ;;
  *)
    echo "usage: scripts/fuzz.sh [--check|--run|--nightly]" >&2
    exit 2
    ;;
esac
