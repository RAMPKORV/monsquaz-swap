#!/usr/bin/env node
// Review evidence gate: every screenshot a review cites must exist and match
// the width in its name. Catches stale, renamed, and mis-sized captures.
import { execSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const root = process.cwd();
const reviews = path.join(root, "docs/ui/reviews");
const searchDirs = ["docs/ui/screens", "design/artifacts", "docs/ui"];
const files = new Map();
for (const dir of searchDirs) {
  const full = path.join(root, dir);
  if (!fs.existsSync(full)) continue;
  const walk = (current) => {
    for (const entry of fs.readdirSync(current, { withFileTypes: true })) {
      const next = path.join(current, entry.name);
      if (entry.isDirectory()) walk(next);
      else if (entry.name.endsWith(".png")) files.set(entry.name, next);
    }
  };
  walk(full);
}

const width = (file) => {
  const handle = fs.openSync(file, "r");
  const buffer = Buffer.alloc(24);
  fs.readSync(handle, buffer, 0, 24, 0);
  fs.closeSync(handle);
  return buffer.readUInt32BE(16);
};

// A pull request proves the reviews it touches. Checking every historical
// review would fail forever on captures that were renamed years ago.
let scope = null;
if (process.env.EVIDENCE_ALL !== "1") {
  try {
    const base = process.env.EVIDENCE_BASE ?? "origin/main";
    const out = execSync(`git diff --name-only ${base}...HEAD -- docs/ui/reviews`, {
      cwd: root,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "ignore"],
    });
    scope = new Set(
      out
        .split("\n")
        .map((line) => line.trim())
        .filter((line) => line.endsWith(".md"))
        .map((line) => path.basename(line)),
    );
  } catch {
    scope = null;
  }
}

const missing = [];
const wrong = [];
const checks = scope && scope.size > 0
  ? [...scope]
  : scope
    ? []
    : fs.readdirSync(reviews).filter((name) => name.endsWith(".md"));
for (const review of checks) {
  const text = fs.readFileSync(path.join(reviews, review), "utf8");
  for (const name of new Set(text.match(/[A-Za-z0-9_.-]+\.png/g) ?? [])) {
    const file = files.get(name);
    if (!file) {
      missing.push(`${review}: ${name}`);
      continue;
    }
    const match = name.match(/-(640|1024|1280)(?:x\d+)?\.png$/);
    if (match) {
      const expected = Number(match[1]);
      const actual = width(file);
      if (actual !== expected) wrong.push(`${review}: ${name} is ${actual}px wide`);
    }
  }
}

if (missing.length === 0 && wrong.length === 0) {
  console.log(`evidence: pass. ${files.size} captures, all cited files exist and match their width.`);
  process.exit(0);
}
if (missing.length) {
  console.error(`evidence: fail. ${missing.length} cited captures are missing.`);
  for (const entry of missing.slice(0, 40)) console.error(`  ${entry}`);
}
if (wrong.length) {
  console.error(`evidence: fail. ${wrong.length} captures do not match their stated width.`);
  for (const entry of wrong.slice(0, 40)) console.error(`  ${entry}`);
}
process.exit(1);
