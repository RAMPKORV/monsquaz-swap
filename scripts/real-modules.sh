#!/usr/bin/env bash
# Run the module readers and the scrub on real modules (MSW-303).
#
# The fixtures in the tests are written by hand. This script fetches a small
# public corpus from The Mod Archive and checks every file: the scrub must
# accept it, and the render must be identical after the scrub. The files are
# not part of the repository; they go to target/real-modules.
#
#   scripts/real-modules.sh              fetch the corpus and run the check
#   scripts/real-modules.sh <directory>  check the modules in a directory
#
# Requires: curl, openmpt123.
set -euo pipefail
cd "$(dirname "$0")/.."

if ! command -v openmpt123 >/dev/null 2>&1; then
  echo "real-modules: openmpt123 is required" >&2
  exit 2
fi

corpus="${1:-}"
if [ -z "$corpus" ]; then
  corpus="target/real-modules"
  mkdir -p "$corpus"
  # The Mod Archive ids. The list has each format that a tracker still writes
  # for a swap: XM (FastTracker 2), IT, S3M, and MOD with 4 and 8 channels.
  for id in 35280 38721 36321 51772 33431 37543 40475 41529 42560 44208 55058 57925 59344; do
    if ! ls "$corpus/$id".* >/dev/null 2>&1; then
      curl -sSL --max-time 60 -o "$corpus/$id.bin" \
        "https://api.modarchive.org/downloads.php?moduleid=$id"
      kind="$(openmpt123 --info --banner 0 "$corpus/$id.bin" 2>/dev/null |
        sed -n 's/^Type\.*: \([a-z0-9]*\).*/\1/p' | head -n 1)"
      if [ -z "$kind" ]; then
        echo "real-modules: $id is not a module; skipped" >&2
        rm -f "$corpus/$id.bin"
        continue
      fi
      mv "$corpus/$id.bin" "$corpus/$id.$kind"
    fi
  done
fi

SWAP_REAL_MODULES="$(cd "$corpus" && pwd)" \
  cargo test -p swap-files --test real_modules -- --nocapture
