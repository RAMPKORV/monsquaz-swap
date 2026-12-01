#!/usr/bin/env bash
# One local entry point for the Rust, UI, and shell lint gates (D-082, MSW-145).
#
#   scripts/lint.sh            run every tool below
#   scripts/lint.sh --check    the same, for a hook or a CI step
#
# MSW-146 extends this script with the rest of the tool matrix in
# docs/LINTING.md (`--fix`, `--json`, `--staged`, and the Node and Python
# tools). Only `--check` exists here.
#
# Exit 0 means clean, 1 means a finding, 2 means a tool is missing or an
# argument is wrong. A missing tool prints SKIPPED and is not a pass.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2

for arg in "$@"; do
  case "$arg" in
    --check) ;;
    *)
      echo "lint: unknown argument '$arg' (only --check exists; MSW-146 adds the rest)" >&2
      exit 2
      ;;
  esac
done

status=0
skipped=()

report() {
  # report <tool> <command...>
  local name="$1"
  shift
  echo "== $name =="
  if ! "$@"; then
    echo "$name: FAILED" >&2
    status=1
  fi
}

skip() {
  echo "$1: SKIPPED ($2)"
  skipped+=("$1 — $2")
}

if ! command -v cargo >/dev/null 2>&1; then
  echo "cargo is required" >&2
  exit 2
fi

report "cargo fmt" cargo fmt --all -- --check
report "cargo clippy" cargo clippy --workspace --all-targets -- -D warnings

# The host embeds ui/dist, so the UI build is a prerequisite of the Rust gate
# on a clean checkout. Typecheck and style are the UI lint.
if command -v pnpm >/dev/null 2>&1; then
  report "ui typecheck" pnpm --dir ui typecheck
  report "ui stylelint" pnpm --dir ui lint:scss
else
  skip "ui" "pnpm is not installed"
fi

if command -v shellcheck >/dev/null 2>&1; then
  mapfile -t shells < <(git ls-files '*.sh'; git ls-files 'bin/*')
  report "shellcheck" shellcheck --severity=warning "${shells[@]}"
else
  skip "shellcheck" "not installed; MSW-146 makes it blocking"
fi

if command -v actionlint >/dev/null 2>&1; then
  report "actionlint" actionlint
else
  skip "actionlint" "not installed; MSW-146 makes it blocking"
fi

if [ "$status" -eq 0 ]; then
  if [ "${#skipped[@]}" -eq 0 ]; then
    echo "== lint OK (skipped: none) =="
  else
    joined="$(printf '%s; ' "${skipped[@]}")"
    echo "== lint OK (skipped: ${joined%; }) =="
  fi
else
  joined=""
  if [ "${#skipped[@]}" -gt 0 ]; then
    joined=" (skipped: $(printf '%s; ' "${skipped[@]}"))"
  fi
  echo "== lint FAILED${joined} ==" >&2
fi
exit "$status"
