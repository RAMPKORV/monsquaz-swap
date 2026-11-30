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

// Consistency rules that a word ban cannot express. Their plain form is in
// docs/ui/terms.md; the gate keeps the mechanical check here.
const patterns = [
  {
    id: "clock",
    pattern: /\b(?:0?[1-9]|1[0-2]):[0-5]\d[ ]?(?:am|pm)\b/i,
    use: 'the 24-hour time "18:00"',
  },
  {
    id: "step-number",
    pattern: /className="setup-steps__index">0\d</,
    use: 'the step number "1", "2", or "3"',
  },
  {
    id: "rounds-default",
    pattern: /placeholder="Automatic"/,
    use: 'the input hint "Leave empty"',
  },
];

// The interface says "bot key". Discord calls the value a token, and Discord's
// own button is "Reset Token", so those two phrases may appear as written.
// Everything else is host copy: a quoted string or a run of JSX text that
// starts with a capital letter. Lower-case matches are class names, element
// ids, and the engine's error substrings, not copy.
const tokenAllowed = [
  "Discord calls this a token.",
  "Reset Token",
];

function tokenWord(text) {
  let rest = text;
  for (const phrase of tokenAllowed) {
    rest = rest.split(phrase).join(" ");
  }
  return /\btokens?\b/i.test(rest);
}

/** The interface copy on one source line: quoted strings and JSX text. */
function interfaceCopy(line) {
  const found = [];
  const quoted =
    /"([^"\\]*(?:\\.[^"\\]*)*)"|'([^'\\]*(?:\\.[^'\\]*)*)'|`([^`\\]*(?:\\.[^`\\]*)*)`/g;
  for (const match of line.matchAll(quoted)) {
    // A template literal may hold code between its parts.
    const text = (match[1] ?? match[2] ?? match[3] ?? "")
      .replace(/\$\{[^}]*\}/g, " ")
      .trim();
    if (text) found.push(text);
  }
  const jsx = [...line.matchAll(/>([^<>]+)</g)]
    .map((match) => match[1].trim())
    .filter(Boolean);
  found.push(...jsx);
  return found.filter((text) => /[A-Z]/.test(text) && /\s/.test(text));
}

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
    for (const { id, pattern, use } of patterns) {
      if (pattern.test(line)) {
        hits.push(`${relative}:${index + 1} ${id} — use ${use}`);
      }
    }
    for (const copy of interfaceCopy(line)) {
      if (tokenWord(copy)) {
        hits.push(`${relative}:${index + 1} token-word — use "key" in "${copy}"`);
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
