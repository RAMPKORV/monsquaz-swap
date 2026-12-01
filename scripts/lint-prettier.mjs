// Prettier gate with a baseline (MSW-146).
//
// The rollout must not reformat the tree. ui/.prettierrc.yaml matches the
// hand-written style (100 columns, double quotes, semicolons, trailing
// commas). ui/prettier-baseline.json lists the files that predate the gate;
// a new unformatted file fails, and a listed file that becomes formatted is
// reported so the list shrinks.
//
//   node scripts/lint-prettier.mjs            check
//   node scripts/lint-prettier.mjs --staged   check the staged files only
//   node scripts/lint-prettier.mjs --update   rewrite the baseline
import { readdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { runBaseline, stagedFiles } from "./lint-baseline.mjs";

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const ui = path.join(root, "ui");
const require = createRequire(path.join(ui, "package.json"));
const prettier = require("prettier");

const update = process.argv.includes("--update");
const staged = process.argv.includes("--staged");
const roots = ["src", "e2e"];

function walk(directory) {
  const files = [];
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const full = path.join(directory, entry.name);
    if (entry.isDirectory()) {
      files.push(...walk(full));
    } else if (/\.[cm]?tsx?$/.test(entry.name)) {
      files.push(full);
    }
  }
  return files;
}

let files;
if (staged) {
  files = stagedFiles(/\.[cm]?tsx?$/, { requiredRoots: ["ui/src/", "ui/e2e/"] }).map((file) =>
    path.join(root, file),
  );
} else {
  files = roots.flatMap((directory) => walk(path.join(ui, directory)));
}

if (files.length === 0) {
  console.log("prettier: no staged TypeScript files");
  process.exit(0);
}

const findings = [];
for (const file of files) {
  const info = await prettier.getFileInfo(file, { ignorePath: path.join(ui, ".prettierignore") });
  if (info.ignored) continue;
  const options = (await prettier.resolveConfig(file)) ?? {};
  const source = readFileSync(file, "utf8");
  if (!(await prettier.check(source, { ...options, filepath: file }))) {
    findings.push({
      file: path.relative(root, file).replaceAll(path.sep, "/"),
      rule: "format",
      text: "not formatted with Prettier",
    });
  }
}

process.exit(
  runBaseline({
    name: "prettier",
    baselineFile: path.join(ui, "prettier-baseline.json"),
    reason:
      "Files that predate the Prettier gate (MSW-146, 2026-12-01). The " +
      "rollout must not reformat the tree. Format a file and remove its " +
      "entry when you next change it.",
    findings,
    update,
    staged,
  }),
);
