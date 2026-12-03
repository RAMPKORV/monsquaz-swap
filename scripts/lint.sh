#!/usr/bin/env bash
# Non-Rust lint gate (MSW-146).
#
# Runs every linter that is installed. A missing tool prints a
# "skipped (tool missing)" line: a laptop without ShellCheck can still run the
# gate, and CI installs all of them. The gate exits non-zero only on a finding
# that the tool's baseline does not cover, or on a tool error.
#
#   scripts/lint.sh            check the whole tree
#   scripts/lint.sh --check    the same (the documented spelling)
#   scripts/lint.sh --ci       the same; the Rust, UI, and design tools live
#                              in their own jobs
#   scripts/lint.sh --staged   check the staged files (pre-commit)
#   scripts/lint.sh --update   rewrite every baseline from the current tree
#
# Tools: ESLint and Prettier (ui/), Ruff (pyproject.toml), ShellCheck and
# actionlint, gitleaks. The Rust linters stay in scripts/check.sh.
set -uo pipefail
cd "$(dirname "$0")/.." || exit 2

mode=""
mode_args=()
for arg in "$@"; do
  case "$arg" in
    --staged | --update)
      mode="$arg"
      mode_args=("$arg")
      ;;
    --check | --ci) mode="" ;;
    *)
      echo "lint: unknown argument: $arg" >&2
      echo "usage: scripts/lint.sh [--staged|--update]" >&2
      exit 2
      ;;
  esac
done

status=0
skipped=()

pass() {
  local name=$1
  shift
  echo "== $name =="
  if ! "$@"; then
    status=1
  fi
}

skip() {
  local name=$1 reason=$2
  echo "$name: skipped (tool missing: $reason)"
  skipped+=("$name")
}

# --- UI: ESLint and Prettier ------------------------------------------------
if [ -f ui/node_modules/eslint/package.json ]; then
  pass eslint node scripts/lint-eslint.mjs "${mode_args[@]}"
else
  skip eslint "ui/node_modules is empty; run pnpm install"
fi

if [ -f ui/node_modules/prettier/package.json ]; then
  pass prettier node scripts/lint-prettier.mjs "${mode_args[@]}"
else
  skip prettier "ui/node_modules is empty; run pnpm install"
fi

# The SCSS lint runs in the UI CI job; run it here too, so a local lint run
# catches a new raw value before CI does.
if [ -f ui/node_modules/stylelint/package.json ]; then
  pass scss node scripts/lint-scss.mjs
else
  skip scss "ui/node_modules is empty; run pnpm install"
fi

# --- Python: Ruff -----------------------------------------------------------
if command -v ruff >/dev/null 2>&1; then
  pass ruff node scripts/lint-ruff.mjs "${mode_args[@]}"
else
  skip ruff "install ruff (uv tool install ruff)"
fi

# --- Shell: ShellCheck and actionlint --------------------------------------
if command -v shellcheck >/dev/null 2>&1 && command -v actionlint >/dev/null 2>&1; then
  pass shell node scripts/lint-shell.mjs "${mode_args[@]}"
else
  [ -z "$(command -v shellcheck)" ] && skip shellcheck "install shellcheck"
  [ -z "$(command -v actionlint)" ] && skip actionlint "install actionlint"
fi

# --- Secrets: gitleaks ------------------------------------------------------
if command -v gitleaks >/dev/null 2>&1; then
  echo "== gitleaks =="
  # gitleaks exits 1 on leaked secrets. There is no baseline on purpose: a
  # secret in the tree is a defect, not debt.
  if [ "$mode" = "--staged" ]; then
    gitleaks git --staged --no-banner --redact --exit-code 1 || {
      echo "gitleaks: FAILED (a secret was found; remove it and rotate it)" >&2
      status=1
    }
  else
    gitleaks dir . --no-banner --redact --exit-code 1 || {
      echo "gitleaks: FAILED (a secret was found; remove it and rotate it)" >&2
      status=1
    }
  fi
else
  skip gitleaks "install gitleaks"
fi

if [ "$status" -eq 0 ]; then
  echo "== lint OK (skipped: ${skipped[*]:-none}) =="
else
  echo "== lint FAILED ==" >&2
fi
exit "$status"
