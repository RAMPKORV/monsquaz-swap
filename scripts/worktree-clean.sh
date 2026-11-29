#!/usr/bin/env bash
# List the worktrees outside the main checkout and remove the ones that are
# safe to remove. A worktree is safe when its branch has no open or
# closed-unmerged PR, its content is already in origin/main, and its tree has
# no uncommitted tracked changes.
#
# Dry run is the default. It never removes the main checkout and never deletes
# a branch on origin.
#
# Usage: scripts/worktree-clean.sh [--yes] [--root <repo>]
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
invoked_top="$(git -C "$PWD" rev-parse --show-toplevel 2>/dev/null || true)"
yes=0

usage() {
  sed -n '2,12p' "$0" | sed 's/^# \{0,1\}//'
}

while [ $# -gt 0 ]; do
  case "$1" in
    -y | --yes) yes=1 ;;
    --root)
      [ $# -ge 2 ] || { echo "--root needs a path" >&2; exit 2; }
      root="$2"
      shift
      ;;
    -h | --help)
      usage
      exit 0
      ;;
    *)
      echo "unknown argument: $1" >&2
      usage >&2
      exit 2
      ;;
  esac
  shift
done

cd "$root"
git rev-parse --git-dir >/dev/null 2>&1 || {
  echo "$root is not a git checkout" >&2
  exit 2
}

base="origin/main"
if ! git rev-parse --verify --quiet "$base^{commit}" >/dev/null; then
  base="main"
fi
if ! base_sha="$(git rev-parse --verify --quiet "$base^{commit}")"; then
  echo "no origin/main or main in $root" >&2
  exit 2
fi
base_tree="$(git rev-parse "$base^{tree}")"
base_short="$(git rev-parse --short "$base_sha")"

main_path="$(git worktree list --porcelain | sed -n '1s/^worktree //p')"
main_real="$(realpath -m "$main_path")"
current_real="$(realpath -m "${invoked_top:-.}")"

# One record per worktree: path, head, branch (empty when detached).
declare -a paths=() heads=() branches=()
while IFS= read -r line; do
  case "$line" in
    "worktree "*)
      paths+=("${line#worktree }")
      heads+=("")
      branches+=("")
      ;;
    "HEAD "*) heads[$((${#heads[@]} - 1))]="${line#HEAD }" ;;
    "branch refs/heads/"*) branches[$((${#branches[@]} - 1))]="${line#branch refs/heads/}" ;;
  esac
done < <(git worktree list --porcelain)

# The PR state for one branch: open, merged, closed, or none.
# Prints "<kind> <number>" and fails when gh cannot answer, so an unknown
# state keeps the worktree.
pr_state() {
  command -v gh >/dev/null 2>&1 || return 1
  local branch="$1" out line number state found=""
  if command -v timeout >/dev/null 2>&1; then
    out="$(timeout 20 gh pr list --head "$branch" --state all --json number,state \
      --template '{{range .}}{{.number}} {{.state}}{{"\n"}}{{end}}' 2>/dev/null)" || return 1
  else
    out="$(gh pr list --head "$branch" --state all --json number,state \
      --template '{{range .}}{{.number}} {{.state}}{{"\n"}}{{end}}' 2>/dev/null)" || return 1
  fi
  while IFS= read -r line; do
    [ -n "$line" ] || continue
    number="${line%% *}"
    state="${line#* }"
    case "$state" in
      OPEN) echo "open $number"; return 0 ;;
      MERGED) found="merged $number" ;;
      CLOSED) [ -n "$found" ] || found="closed $number" ;;
    esac
  done <<<"$out"
  if [ -n "$found" ]; then
    echo "$found"
  else
    echo "none -"
  fi
}

# Is the branch content already in the base? A squash merge is not an
# ancestor, but the merged tree equals the base tree. A tree with conflicts or
# extra content is not fully merged.
content_merged() {
  local head="$1" tree
  if git merge-base --is-ancestor "$head" "$base_sha"; then
    echo "ancestor"
    return 0
  fi
  if tree="$(git merge-tree --write-tree "$base_sha" "$head" 2>/dev/null)"; then
    tree="$(printf '%s\n' "$tree" | head -1)"
    if [ "$tree" = "$base_tree" ]; then
      echo "content"
      return 0
    fi
    return 1
  fi
  # Older git without merge-tree --write-tree: any unapplied commit is not
  # merged.
  if git cherry "$base_sha" "$head" 2>/dev/null | grep -q '^+'; then
    return 1
  fi
  echo "content"
}

printf 'Base: %s (%s)\n' "$base" "$base_short"
printf 'Main checkout: %s\n\n' "$main_path"
printf '%-48s %-30s %-12s %-12s %5s  %s\n' "WORKTREE" "BRANCH" "PR" "MERGED" "DIRTY" "ACTION"

removed=0
would_remove=0
kept=0
failed=0

for index in "${!paths[@]}"; do
  path="${paths[$index]}"
  head="${heads[$index]}"
  branch="${branches[$index]}"
  path_real="$(realpath -m "$path")"

  if [ "$path_real" = "$main_real" ]; then
    continue
  fi

  dirty=0
  untracked=0
  if [ -d "$path" ]; then
    dirty="$(git -C "$path" status --porcelain=v1 --untracked-files=no 2>/dev/null | wc -l)"
    untracked="$(git -C "$path" ls-files --others --exclude-standard 2>/dev/null | wc -l)"
  fi

  keep_reason=""
  pr_label="-"
  merged_label="-"
  branch_merged=0
  pr_kind=""
  pr_number=""

  if [ -z "$branch" ]; then
    keep_reason="detached HEAD"
  elif [ "$path_real" = "$current_real" ]; then
    keep_reason="current worktree"
  else
    if pr_label_raw="$(pr_state "$branch")"; then
      pr_kind="${pr_label_raw%% *}"
      pr_number="${pr_label_raw#* }"
      case "$pr_kind" in
        open)
          pr_label="open #$pr_number"
          keep_reason="open PR #$pr_number"
          ;;
        closed)
          pr_label="closed #$pr_number"
          keep_reason="closed unmerged PR #$pr_number"
          ;;
        merged)
          pr_label="merged #$pr_number"
          ;;
        none) pr_label="none" ;;
      esac
    else
      pr_label="unknown"
      keep_reason="PR state unknown"
    fi

    if [ "$pr_kind" = "merged" ]; then
      merged_label="PR #$pr_number"
      branch_merged=1
    elif merged_kind="$(content_merged "$head")"; then
      merged_label="$merged_kind"
      branch_merged=1
    else
      merged_label="no"
    fi
  fi

  if [ -z "$keep_reason" ] && [ "$branch_merged" -eq 0 ]; then
    keep_reason="not merged"
  fi
  if [ -z "$keep_reason" ] && [ "$dirty" -gt 0 ]; then
    keep_reason="$dirty uncommitted tracked changes"
  fi
  if [ -z "$keep_reason" ] && [ "$untracked" -gt 0 ]; then
    keep_reason="$untracked untracked files"
  fi

  dirty_label="$dirty"
  [ "$untracked" -gt 0 ] && dirty_label="$dirty+$untracked"

  if [ -n "$keep_reason" ]; then
    kept=$((kept + 1))
    action="keep ($keep_reason)"
  elif [ "$yes" -eq 0 ]; then
    would_remove=$((would_remove + 1))
    action="would remove"
  elif [ ! -d "$path" ]; then
    git branch -D "$branch" >/dev/null 2>&1 || true
    removed=$((removed + 1))
    action="pruned"
  elif git worktree remove "$path" >/dev/null 2>&1; then
    git branch -D "$branch" >/dev/null 2>&1 || true
    removed=$((removed + 1))
    action="removed"
  else
    failed=$((failed + 1))
    action="remove failed"
  fi

  printf '%-48s %-30s %-12s %-12s %5s  %s\n' \
    "$path" "${branch:-(detached)}" "$pr_label" "$merged_label" "$dirty_label" "$action"
done

if [ "$yes" -eq 0 ]; then
  printf '\nDry run: %d would be removed, %d kept. Pass --yes to remove.\n' \
    "$would_remove" "$kept"
else
  git worktree prune
  printf '\nRemoved %d, kept %d, failed %d. Local branches only; origin is unchanged.\n' \
    "$removed" "$kept" "$failed"
fi

[ "$failed" -eq 0 ] || exit 1
