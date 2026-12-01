// Shared baseline for the non-Rust linters (MSW-146).
//
// The tree predates the rollout, so each tool records its current findings in
// a JSON file, keyed by file, rule, and message, with a count. The gate fails
// only on a finding that the baseline does not cover, and it reports a stale
// entry so the baseline shrinks as the code is fixed. The pattern is the one
// ui/stylelint-baseline.json and scripts/lint-scss.mjs already use.
//
// This module is not a general framework: it shapes the four tool wrappers in
// this directory and nothing else.
import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const SEP = "\u0000";

// A message may quote the absolute path of the file it is about, and that path
// differs between a laptop and CI. Normalise it to the repo-relative form so a
// baseline written on one machine still matches on the other.
const withoutAbsolutePaths = (text) =>
  String(text ?? "").replace(/\/[^\s:]*\/ui\/src\//g, "ui/src/");

// A compiler diagnostic ends with a code frame, and the frame holds line
// numbers. The first line names the finding. The key uses only that line, so
// an edit that moves an old finding does not make it a new one. The count
// still catches a second finding of the same kind in the file.
const summaryOf = (text) => withoutAbsolutePaths(text).split("\n")[0].trim();

const keyOf = (entry) => [entry.file, entry.rule, summaryOf(entry.text)].join(SEP);

/**
 * @param {object} options
 * @param {string} options.name        Tool name for the output.
 * @param {string} options.baselineFile Absolute path of the baseline file.
 * @param {string} [options.reason]    Why the baseline exists; written on --update.
 * @param {Array<{file: string, rule: string, text: string}>} options.findings
 * @param {boolean} [options.update]   Rewrite the baseline.
 * @param {boolean} [options.staged]   Hide stale entries for a pre-commit run.
 * @returns {number} Process exit code: 0 clean or baselined, 1 new findings.
 */
export function runBaseline({ name, baselineFile, reason, findings, update, staged }) {
  if (update) {
    const counts = new Map();
    for (const finding of findings) {
      const id = keyOf(finding);
      counts.set(id, (counts.get(id) ?? 0) + 1);
    }
    const entries = [...counts]
      .sort(([a], [b]) => a.localeCompare(b))
      .map(([id, count]) => {
        const [file, rule, text] = id.split(SEP);
        return { file, rule, text, count };
      });
    writeFileSync(baselineFile, `${JSON.stringify({ reason, entries }, null, 2)}\n`);
    console.log(`${name}: baseline written with ${entries.length} entries`);
    return 0;
  }

  if (!existsSync(baselineFile)) {
    console.error(`${name}: baseline file is missing: ${baselineFile}`);
    return 2;
  }

  const baseline = JSON.parse(readFileSync(baselineFile, "utf8"));
  const allowed = new Map();
  for (const entry of baseline.entries) {
    // Two old entries can share one summary line: their counts add up.
    const id = keyOf(entry);
    allowed.set(id, (allowed.get(id) ?? 0) + entry.count);
  }

  const fresh = [];
  for (const finding of findings) {
    const id = keyOf(finding);
    const left = allowed.get(id) ?? 0;
    if (left > 0) {
      allowed.set(id, left - 1);
    } else {
      fresh.push(finding);
    }
  }

  const stale = [...allowed].filter(([, left]) => left > 0);

  for (const finding of fresh) {
    console.log(`${name}: new ${finding.file} ${finding.rule} ${finding.text}`);
  }
  if (!staged) {
    for (const [id, left] of stale) {
      console.log(`${name}: stale (x${left}) ${id.split(SEP).slice(0, 2).join(" ")}`);
    }
  }

  console.log(
    `${name}: ${findings.length - fresh.length} baselined, ${fresh.length} new` +
      (staged ? "" : `, ${stale.length} stale`),
  );
  return fresh.length > 0 ? 1 : 0;
}

/** Staged paths, relative to the repository root, for --staged runs. */
export function stagedFiles(extensionPattern, { requiredRoots = [] } = {}) {
  const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
  const output = execFileSync(
    "git",
    ["diff", "--cached", "--name-only", "--diff-filter=ACMR", "-z"],
    { encoding: "utf8", cwd: root },
  );
  return output
    .split("\u0000")
    .filter(Boolean)
    .filter((file) => extensionPattern.test(file))
    .filter((file) => requiredRoots.length === 0 || requiredRoots.some((r) => file.startsWith(r)));
}
