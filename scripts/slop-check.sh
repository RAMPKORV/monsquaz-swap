#!/usr/bin/env bash
# The AI-slop detector as a gate (docs/UI_REVIEW.md, wave 3b).
#
# `unslop-anything detect` reads the source and finds template-looking UI: nested
# cards, decorative status dots, gradient text, glow shadows, emoji icons,
# unvirtualized lists, invented stats, and the accessibility shapes behind them.
# It cannot see the running app; the review wave still looks at the screenshots.
#
# The baseline records what the tree had when the gate was introduced, keyed by
# rule and file (not line, so edits do not churn it). A finding above its
# baseline count fails, and a baseline entry with no finding fails as stale.
#
# Usage: scripts/slop-check.sh          # check against the baseline
#        scripts/slop-check.sh --write  # rewrite the baseline
set -euo pipefail
cd "$(dirname "$0")/.."

BASELINE="design/slop-baseline.json"
VERSION="${UNSLOP_VERSION:-latest}"
TARGET="${UNSLOP_TARGET:-ui/src}"

command -v npx >/dev/null 2>&1 || { echo "slop-check: npx is required" >&2; exit 1; }

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
# The detector exits 2 when it finds anything; that is not an error here.
npx --yes "unslop-anything@$VERSION" detect --json "$TARGET" >"$tmp/findings.json" 2>"$tmp/err.log" || true
if [ ! -s "$tmp/findings.json" ]; then
  echo "slop-check: the detector produced no output" >&2
  tail -5 "$tmp/err.log" >&2
  exit 1
fi

node - "$tmp/findings.json" "$BASELINE" "$([ "${1:-}" = "--write" ] && echo write || echo check)" <<'NODE'
const { readFileSync, writeFileSync } = require("node:fs");
const [findingsPath, baselinePath, mode] = process.argv.slice(2);

const report = JSON.parse(readFileSync(findingsPath, "utf8"));
const key = (finding) => `${finding.rule}\t${finding.file}`;

const counts = new Map();
for (const finding of report.findings ?? []) {
  counts.set(key(finding), (counts.get(key(finding)) ?? 0) + 1);
}

if (mode === "write") {
  const entries = [...counts.entries()]
    .map(([k, count]) => {
      const [rule, file] = k.split("\t");
      return { rule, file, count };
    })
    .sort((a, b) => a.rule.localeCompare(b.rule) || a.file.localeCompare(b.file));
  writeFileSync(
    baselinePath,
    `${JSON.stringify(
      {
        $comment:
          "Accepted findings for scripts/slop-check.sh. Lower a count when you fix one; an entry with no finding fails as stale.",
        generated: new Date().toISOString().slice(0, 10),
        findings: entries,
      },
      null,
      2,
    )}\n`,
  );
  console.log(`slop-check: wrote ${entries.length} baseline entries`);
  process.exit(0);
}

const baseline = JSON.parse(readFileSync(baselinePath, "utf8"));
const allowed = new Map((baseline.findings ?? []).map((e) => [`${e.rule}\t${e.file}`, e.count]));

let failed = false;
for (const [k, count] of counts) {
  const limit = allowed.get(k) ?? 0;
  if (count > limit) {
    const [rule, file] = k.split("\t");
    console.error(`  [slop] ${file}: ${rule} found ${count}, baseline ${limit}`);
    failed = true;
  }
}
for (const [k, count] of allowed) {
  if (!counts.has(k)) {
    const [rule, file] = k.split("\t");
    console.error(`  [slop] stale baseline: ${file}: ${rule} (${count}) no longer found`);
    failed = true;
  }
}

const total = [...counts.values()].reduce((a, b) => a + b, 0);
if (failed) {
  console.error("slop-check: fail. Fix the finding, or accept it in the baseline with a reason.");
  process.exit(1);
}
console.log(`slop-check: ok. ${total} accepted finding(s), no new ones.`);
NODE
