// ESLint gate with a baseline (MSW-146).
//
// The host UI already passes `tsc` and the vitest suite. ESLint adds the
// JavaScript and React rules that TypeScript does not check. Its current
// findings are recorded in ui/.eslint-baseline.json; a new finding fails.
//
//   node scripts/lint-eslint.mjs            check
//   node scripts/lint-eslint.mjs --staged   check the staged files only
//   node scripts/lint-eslint.mjs --update   rewrite the baseline
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { runBaseline, stagedFiles } from "./lint-baseline.mjs";

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const ui = path.join(root, "ui");
const require = createRequire(path.join(ui, "package.json"));
const { ESLint } = require("eslint");

const update = process.argv.includes("--update");
const staged = process.argv.includes("--staged");

let files = ["src/**/*.{ts,tsx}"];
if (staged) {
  files = stagedFiles(/\.[cm]?tsx?$/, { requiredRoots: ["ui/"] }).map((file) =>
    path.resolve(root, file),
  );
  if (files.length === 0) {
    console.log("eslint: no staged TypeScript files");
    process.exit(0);
  }
}

const eslint = new ESLint({ cwd: ui, errorOnUnmatchedPattern: false });
const results = await eslint.lintFiles(files);
const findings = [];
for (const result of results) {
  for (const message of result.messages) {
    if (message.severity !== 2) continue;
    findings.push({
      file: path.relative(root, result.filePath).replaceAll(path.sep, "/"),
      rule: message.ruleId ?? "fatal",
      text: message.message,
    });
  }
}

process.exit(
  runBaseline({
    name: "eslint",
    baselineFile: path.join(ui, ".eslint-baseline.json"),
    reason:
      "Findings in the UI when ESLint was adopted (MSW-146, 2026-12-01). " +
      "The rollout must not reformat or rework the tree. Remove entries as " +
      "the findings are fixed.",
    findings,
    update,
    staged,
  }),
);
