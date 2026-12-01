// Ruff gate with a baseline (MSW-146).
//
// Ruff checks the requirement model and the Python scripts. The current
// findings are recorded in ruff-baseline.json; a new finding fails. The
// configuration is in pyproject.toml.
//
//   node scripts/lint-ruff.mjs            check
//   node scripts/lint-ruff.mjs --staged   check the staged files only
//   node scripts/lint-ruff.mjs --update   rewrite the baseline
import { execFileSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { runBaseline, stagedFiles } from "./lint-baseline.mjs";

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const update = process.argv.includes("--update");
const staged = process.argv.includes("--staged");

let files = ["specs/requirements", "scripts"];
if (staged) {
  files = stagedFiles(/\.py$/, { requiredRoots: ["specs/requirements/", "scripts/"] });
  if (files.length === 0) {
    console.log("ruff: no staged Python files");
    process.exit(0);
  }
}

let output;
try {
  output = execFileSync("ruff", ["check", "--no-cache", "--output-format", "json", ...files], {
    cwd: root,
    encoding: "utf8",
  });
} catch (error) {
  // Ruff exits 1 when it reports findings; the JSON is still on stdout.
  if (error.status !== 1 || typeof error.stdout !== "string") throw error;
  output = error.stdout;
}

const findings = JSON.parse(output || "[]").map((finding) => ({
  file: path.relative(root, path.resolve(root, finding.filename)).replaceAll(path.sep, "/"),
  rule: finding.code,
  text: finding.message,
}));

process.exit(
  runBaseline({
    name: "ruff",
    baselineFile: path.join(root, "ruff-baseline.json"),
    reason:
      "Findings in specs/requirements and scripts when Ruff was adopted " +
      "(MSW-146, 2026-12-01). The rollout must not rework the tree. Remove " +
      "an entry when the finding is fixed.",
    findings,
    update,
    staged,
  }),
);
