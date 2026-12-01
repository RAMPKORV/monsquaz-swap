#!/usr/bin/env bash
# Compare the UI screenshot matrix of two commits pixel by pixel.
#
#   scripts/pixel-diff.sh BASE [HEAD]
#
# BASE and HEAD are git refs; HEAD defaults to HEAD. Each ref is checked out in
# a temporary worktree under target/pixel-diff, and docs/ui/capture.sh runs
# there with the fixed demo data. A screenshot passes when at most 8 pixels
# differ by more than the 1% colour fuzz (FUZZ and TOLERANCE override), because
# Chromium can move a few anti-aliased pixels between two processes. A
# structural CSS change, such as the SCSS split in MSW-144, must pass this
# check. Differences go to target/pixel-diff/diff.
#
# Both trees are captured with the harness from HEAD, because the harness is
# the instrument, not the product. A branch that changes only the harness must
# read as 0 changed screens (MSW-256).
#
# The harness is deterministic, so `scripts/pixel-diff.sh HEAD HEAD` reports 0
# changed screens. scripts/pixel-diff-selftest.sh runs that control. Both refs
# are committed states; uncommitted changes are not captured.
set -euo pipefail
cd "$(dirname "$0")/.."

base_ref="${1:?usage: scripts/pixel-diff.sh BASE [HEAD]}"
head_ref="${2:-HEAD}"
for tool in compare convert cmp; do
  command -v "$tool" >/dev/null || {
    echo "pixel-diff: ImageMagick ($tool) is required" >&2
    exit 2
  }
done

# A screen passes when at most TOLERANCE (default 8) pixels differ by more than
# the FUZZ colour level. Chromium can move a few anti-aliased pixels of a glyph
# or a rounded corner by one or two levels between two processes (MSW-256); a
# caret, a spinner, or a real CSS change moves far more.
fuzz="${FUZZ:-1%}"
tolerance="${TOLERANCE:-8}"

# The number of pixels where any channel differs by more than the fuzz.
count_changed() {
  convert "$1" "$2" -compose difference -composite \
    -channel RGB -separate +channel -evaluate-sequence max \
    -threshold "$fuzz" -format "%[fx:int(mean*w*h+0.5)]" info: 2>/dev/null
}

work="$PWD/target/pixel-diff"
rm -rf "$work/diff"
mkdir -p "$work/diff"

capture() {
  local name="$1" ref="$2" tree="$work/$1"
  git worktree remove --force "$tree" 2>/dev/null || true
  git worktree add --quiet --detach "$tree" "$ref"
  # One instrument for both trees. Otherwise a caret or a spinner that the
  # older harness leaves in its own capture reads as a product change.
  git show "$head_ref:docs/ui/capture.sh" >"$tree/docs/ui/capture.sh"
  chmod +x "$tree/docs/ui/capture.sh"
  (
    cd "$tree"
    pnpm install --frozen-lockfile >/dev/null
    PORT="${3}" bash docs/ui/capture.sh >/dev/null
  )
  rm -rf "$work/$name-screens"
  cp -r "$tree/docs/ui/screens" "$work/$name-screens"
  git worktree remove --force "$tree"
}

# Two concurrent runs must not fight over a fixed port: a listener left by one
# run made the other capture the wrong tree and read as a product change.
free_port() {
  local port="$1"
  while ss -ltn 2>/dev/null | grep -q ":$port "; do
    port=$((port + 1))
  done
  echo "$port"
}
BASE_PORT="$(free_port "${PIXEL_BASE_PORT:-4371}")"
HEAD_PORT="$(free_port "$((BASE_PORT + 1))")"

# A capture that cannot run is not a pixel difference: it must not be reported
# as one, or a crashed preview reads as a product regression.
if ! capture base "$base_ref" "$BASE_PORT"; then
  echo "pixel-diff: the base capture failed; this is not a pixel difference" >&2
  exit 3
fi
if ! capture head "$head_ref" "$HEAD_PORT"; then
  echo "pixel-diff: the head capture failed; this is not a pixel difference" >&2
  exit 3
fi

changed=0
missing=0
noise=0
for file in "$work"/base-screens/*.png; do
  name="$(basename "$file")"
  other="$work/head-screens/$name"
  if [ ! -f "$other" ]; then
    echo "missing in head: $name"
    missing=$((missing + 1))
    continue
  fi
  if cmp -s "$file" "$other"; then
    continue
  fi
  pixels="$(count_changed "$file" "$other")"
  if [ "${pixels:-0}" -gt "$tolerance" ]; then
    compare -metric AE -fuzz "$fuzz" "$file" "$other" "$work/diff/$name" >/dev/null 2>&1 || true
    echo "changed: $name ($pixels pixels over ${fuzz} of 255)"
    changed=$((changed + 1))
  else
    noise=$((noise + 1))
  fi
done

total="$(ls "$work"/base-screens/*.png | wc -l)"
if [ "$noise" -gt 0 ]; then
  echo "pixel-diff: $noise screens differ within the ${tolerance} pixel anti-aliasing tolerance."
fi
if [ "$changed" -eq 0 ] && [ "$missing" -eq 0 ]; then
  echo "pixel-diff: pass. $total screenshots are identical."
  exit 0
fi
echo "pixel-diff: fail. $changed changed, $missing missing of $total. Diffs: $work/diff" >&2
exit 1
