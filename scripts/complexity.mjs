#!/usr/bin/env node
// Cyclomatic complexity of every Rust function in a tree.
//
// The repo had no complexity tool (MSW-188). This is a conservative
// line-based metric: complexity = 1 + every `if`, `else if`, `match` arm,
// `for`, `while`, `loop`, `&&`, and `||` inside the function body. Comments
// and string literals are stripped first, so copy never counts.
//
// The number is not Sonar's and not Clippy's cognitive complexity. It is a
// single tool used before and after a change, so the difference is measured.
//
//   node scripts/complexity.mjs                 top 20 functions
//   node scripts/complexity.mjs --all           every function
//   node scripts/complexity.mjs --json          machine-readable
//   node scripts/complexity.mjs --file path     one file only

import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";

const root = new URL("..", import.meta.url).pathname;
const args = process.argv.slice(2);
const showAll = args.includes("--all");
const asJson = args.includes("--json");
const fileIndex = args.indexOf("--file");
const oneFile = fileIndex >= 0 ? args[fileIndex + 1] : null;

function* rustFiles(dir) {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (entry.name === "target" || entry.name === "node_modules") continue;
    const path = join(dir, entry.name);
    if (entry.isDirectory()) yield* rustFiles(path);
    else if (entry.name.endsWith(".rs")) yield path;
  }
}

// Replace comments and string-like literals with spaces, keeping newlines so
// line numbers stay correct.
function strip(source) {
  let out = "";
  let i = 0;
  const n = source.length;
  while (i < n) {
    const c = source[i];
    const next = source[i + 1];
    if (c === "/" && next === "/") {
      while (i < n && source[i] !== "\n") i += 1;
    } else if (c === "/" && next === "*") {
      i += 2;
      while (i < n && !(source[i] === "*" && source[i + 1] === "/")) {
        if (source[i] === "\n") out += "\n";
        i += 1;
      }
      i += 2;
    } else if (c === '"' || (c === "r" && (next === '"' || next === "#"))) {
      // Raw strings: r"..." or r#"..."# (hash count is rare enough to scan).
      if (c === "r") {
        let hashes = 0;
        let j = i + 1;
        while (source[j] === "#") {
          hashes += 1;
          j += 1;
        }
        const close = `"${"#".repeat(hashes)}`;
        const end = source.indexOf(close, j + 1);
        i = end === -1 ? n : end + close.length;
        continue;
      }
      i += 1;
      while (i < n) {
        if (source[i] === "\\") i += 2;
        else if (source[i] === '"') break;
        else if (source[i] === "\n") out += "\n", i += 1;
        else i += 1;
      }
      i += 1;
    } else {
      out += c;
      i += 1;
    }
  }
  return out;
}

const FN = /^\s*(?:pub(?:\([^)]*\))?\s+)?(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s+([A-Za-z0-9_]+)/;

function measure(path) {
  const source = strip(readFileSync(path, "utf8"));
  const lines = source.split("\n");
  const found = [];
  for (let line = 0; line < lines.length; line += 1) {
    const match = FN.exec(lines[line]);
    if (!match) continue;
    // Open the body at the first `{` at or after the signature.
    let depth = 0;
    let bodyLine = line;
    let opened = false;
    let complexity = 1;
    for (; bodyLine < lines.length; bodyLine += 1) {
      const text = lines[bodyLine];
      for (let k = 0; k < text.length; k += 1) {
        const c = text[k];
        if (c === "{") {
          if (!opened) opened = true;
          depth += 1;
        } else if (c === "}") {
          depth -= 1;
          if (opened && depth === 0) {
            found.push({
              file: relative(root, path),
              line: line + 1,
              name: match[1],
              lines: bodyLine - line + 1,
              complexity,
            });
            line = bodyLine;
            break;
          }
        }
      }
      if (opened && depth === 0) break;
      if (!opened) continue;
      // Decision points at this line. `else if` counts once, through `if`.
      const decisions = [
        ...text.matchAll(/\b(if|for|while|loop)\b/g),
        ...text.matchAll(/&&|\|\|/g),
        ...text.matchAll(/^\s*[A-Za-z0-9_:<>()&' ,]+\s*=>/g),
      ];
      complexity += decisions.length;
    }
  }
  return found;
}

const files = oneFile
  ? [oneFile.startsWith("/") ? oneFile : join(root, oneFile)]
  : [...rustFiles(join(root, "crates")), ...rustFiles(join(root, "src-tauri"))];

let all = [];
for (const file of files) {
  try {
    if (!statSync(file).isFile()) continue;
  } catch {
    continue;
  }
  all.push(...measure(file));
}
all.sort((a, b) => b.complexity - a.complexity);

if (asJson) {
  console.log(JSON.stringify(all, null, 2));
} else {
  const rows = showAll ? all : all.slice(0, 20);
  for (const row of rows) {
    console.log(
      `${String(row.complexity).padStart(5)} ${String(row.lines).padStart(5)} ${row.file}:${row.line} ${row.name}`,
    );
  }
  console.log(`${all.length} functions; top ${rows.length} shown`);
}
