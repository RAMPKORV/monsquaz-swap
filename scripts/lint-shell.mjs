// ShellCheck and actionlint gate with a baseline (MSW-146).
//
// ShellCheck checks scripts/**/*.sh. actionlint checks the workflows and runs
// ShellCheck over their `run:` blocks. The current findings are recorded in
// shell-baseline.json; a new finding fails.
//
//   node scripts/lint-shell.mjs            check
//   node scripts/lint-shell.mjs --staged   check the staged files only
//   node scripts/lint-shell.mjs --update   rewrite the baseline
import { execFileSync } from "node:child_process";
import { readdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { runBaseline, stagedFiles } from "./lint-baseline.mjs";

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const update = process.argv.includes("--update");
const staged = process.argv.includes("--staged");

function walk(directory, keep) {
  const files = [];
  for (const entry of readdirSync(directory, { withFileTypes: true })) {
    const full = path.join(directory, entry.name);
    if (entry.isDirectory()) {
      files.push(...walk(full, keep));
    } else if (keep(entry.name)) {
      files.push(full);
    }
  }
  return files;
}

function readJson(command, args) {
  try {
    return JSON.parse(execFileSync(command, args, { cwd: root, encoding: "utf8" }) || "[]");
  } catch (error) {
    // Both tools exit 1 when they report findings; JSON is still on stdout.
    if (error.status !== 1 || typeof error.stdout !== "string") throw error;
    return JSON.parse(error.stdout || "[]");
  }
}

function relative(file) {
  return path.relative(root, path.resolve(root, file)).replaceAll(path.sep, "/");
}

const findings = [];

let scripts = staged
  ? stagedFiles(/\.sh$/, { requiredRoots: ["scripts/"] })
  : walk(path.join(root, "scripts"), (name) => name.endsWith(".sh"));

if (scripts.length > 0) {
  const comments = readJson("shellcheck", ["--format=json", ...scripts]);
  for (const comment of comments) {
    findings.push({
      file: relative(comment.file),
      rule: `SC${comment.code}`,
      text: comment.message,
    });
  }
}

const workflows = staged
  ? stagedFiles(/\.ya?ml$/, { requiredRoots: [".github/workflows/"] })
  : walk(path.join(root, ".github", "workflows"), (name) => /\.ya?ml$/.test(name)).map((file) =>
      path.relative(root, file),
    );

if (workflows.length > 0) {
  const issues = readJson("actionlint", ["-no-color", "-format", "{{json .}}", ...workflows]);
  for (const issue of issues) {
    const shellcheck = /SC(\d+)/.exec(issue.message);
    findings.push({
      file: relative(issue.filepath),
      rule: shellcheck ? `SC${shellcheck[1]}` : issue.kind,
      // actionlint prefixes the position; drop it so the key survives edits.
      text: issue.message.replace(/^SC\d+:\w+:\d+:\d+: /, ""),
    });
  }
}

if (staged && findings.length === 0 && scripts.length === 0 && workflows.length === 0) {
  console.log("shellcheck: no staged shell files");
}

process.exit(
  runBaseline({
    name: "shellcheck",
    baselineFile: path.join(root, "shell-baseline.json"),
    reason:
      "ShellCheck and actionlint findings when they were adopted (MSW-146, " +
      "2026-12-01). The rollout must not rework the scripts. Remove an entry " +
      "when the finding is fixed.",
    findings,
    update,
    staged,
  }),
);
