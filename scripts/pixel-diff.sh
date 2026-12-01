#!/usr/bin/env bash
# Compare the UI screenshot matrix of two commits pixel by pixel.
#
#   scripts/pixel-diff.sh BASE [HEAD]
#
# BASE and HEAD are git refs; HEAD defaults to HEAD. Each ref is checked out in
# a temporary worktree under target/pixel-diff, and docs/ui/capture.sh runs
# there with the fixed demo data. Every screenshot must match exactly
# (ImageMagick AE = 0 with a 1% colour fuzz for anti-aliasing; FUZZ overrides). A structural CSS change, such as the SCSS split in
# MSW-144, must pass this check. Differences go to target/pixel-diff/diff.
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
command -v compare >/dev/null || {
  echo "pixel-diff: ImageMagick compare is required" >&2
  exit 2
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

capture base "$base_ref" 4371
capture head "$head_ref" 4372

changed=0
missing=0
for file in "$work"/base-screens/*.png; do
  name="$(basename "$file")"
  other="$work/head-screens/$name"
  if [ ! -f "$other" ]; then
    echo "missing in head: $name"
    missing=$((missing + 1))
    continue
  fi
  pixels="$(compare -metric AE -fuzz "${FUZZ:-1%}" "$file" "$other" "$work/diff/$name" 2>&1 || true)"
  pixels="${pixels%% *}"
  if [ "$pixels" != "0" ]; then
    echo "changed: $name ($pixels pixels)"
    changed=$((changed + 1))
  else
    rm -f "$work/diff/$name"
  fi
done

total="$(ls "$work"/base-screens/*.png | wc -l)"
if [ "$changed" -eq 0 ] && [ "$missing" -eq 0 ]; then
  echo "pixel-diff: pass. $total screenshots are identical."
  exit 0
fi
echo "pixel-diff: fail. $changed changed, $missing missing of $total. Diffs: $work/diff" >&2
exit 1
