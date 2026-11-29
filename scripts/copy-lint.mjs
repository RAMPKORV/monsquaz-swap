#!/usr/bin/env node
// Host copy gate: one term per concept. Reads docs/ui/terms.md bans and
// docs/ui/terms-allow.json exceptions. Fails on a hit.
import fs from "node:fs";
import path from "node:path";

const root = process.cwd();
const termsFile = path.join(root, "docs/ui/terms.md");
const allowFile = path.join(root, "docs/ui/terms-allow.json");

const terms = fs.readFileSync(termsFile, "utf8");
const bans = [];
for (const line of terms.split("\n")) {
  if (!line.startsWith("|")) continue;
  const cells = line.split("|").map((cell) => cell.trim());
  if (cells.length < 4) continue;
  const use = cells[2];
  const banned = cells[3];
  if (!banned || /^-+$/.test(banned) || banned === "Do not use") continue;
  for (const term of banned.split(",")) {
    const clean = term.trim();
    if (clean) bans.push({ use, term: clean });
  }
}

const allow = fs.existsSync(allowFile)
  ? JSON.parse(fs.readFileSync(allowFile, "utf8"))
  : {};
const allowed = (file, term) =>
  (allow[`${file}:${term}`]?.expires ?? "") >= new Date().toISOString().slice(0, 10);

const roots = ["ui/src"];
// Host copy built in Rust. Only this file: other crates carry participant copy.
const extraFiles = ["src-tauri/src/host.rs"];
const files = extraFiles.filter((file) => fs.existsSync(file));
function walk(dir) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) walk(full);
    else if (/\.(tsx?|jsx?)$/.test(entry.name) && !/\.test\./.test(entry.name)) files.push(full);
  }
}
for (const dir of roots) if (fs.existsSync(dir)) walk(dir);

const hits = [];
for (const file of files) {
  const relative = path.relative(root, file);
  const text = fs.readFileSync(file, "utf8");
  text.split("\n").forEach((line, index) => {
    for (const { use, term } of bans) {
      const pattern = new RegExp(`\\b${term.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}\\b`, "i");
      if (pattern.test(line) && !allowed(relative, term)) {
        hits.push(`${relative}:${index + 1} "${term}" — use "${use}"`);
      }
    }
  });
}

if (hits.length === 0) {
  console.log(`copy: pass. ${bans.length} banned terms, ${files.length} files.`);
  process.exit(0);
}
console.error(`copy: fail. ${hits.length} banned terms.`);
for (const hit of hits.slice(0, 40)) console.error(`  ${hit}`);
process.exit(1);
