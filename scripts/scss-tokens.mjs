#!/usr/bin/env node
// Census of the literal values in the stylesheet source.
//
//   node scripts/scss-tokens.mjs            human table
//   node scripts/scss-tokens.mjs --json     machine-readable
//   node scripts/scss-tokens.mjs --source DIR --tokens FILE
//
// For every property family that has tokens, the report lists each value in
// use, the rules that use it, and whether a token already carries that value
// or the value is off the scale. It also lists the values that no token
// family covers, so a decision to add one is visible.
//
// A literal that must stay, such as a 1 px hairline, is annotated on the same
// line with `// token-exempt: <reason>`. The report counts those separately.
import { readFileSync, readdirSync, statSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const argument = (name, fallback) => {
  const at = process.argv.indexOf(name);
  return at === -1 ? fallback : process.argv[at + 1];
};
const source = path.resolve(root, argument("--source", "ui/src"));
const tokensFile = path.resolve(root, argument("--tokens", "ui/src/styles/_tokens.scss"));

// Property family → the token prefix that carries it. A declaration in a
// family with no prefix has no scale to follow; the report lists it as
// "unscaled" instead of a violation.
const FAMILIES = [
  { name: "colour", prefix: "--", match: /^(color|background(-color)?|fill|stroke|border(-(top|right|bottom|left))?-color|outline-color|caret-color|accent-color|text-decoration-color|column-rule-color)$/ },
  { name: "space", prefix: "--space-", match: /^(margin|padding)(-(top|right|bottom|left|inline|block)(-(start|end))?)?$|^(gap|row-gap|column-gap)$/ },
  { name: "radius", prefix: "--radius-", match: /^border(-(top|bottom))(left|right)?-radius$|^border-radius$/ },
  { name: "font-size", prefix: "--text-", match: /^font-size$/ },
  { name: "weight", prefix: "--weight-", match: /^font-weight$/, skip: /^100 900$/ },
  { name: "tracking", prefix: "--tracking-", match: /^letter-spacing$/ },
  { name: "border-width", prefix: "--border-", match: /^border(-(top|right|bottom|left))?(-width)?$/ },
  { name: "z-index", prefix: "--z-", match: /^z-index$/ },
  // A shadow is elevation only when it is not an inset marker.
  { name: "shadow", prefix: "--shadow-", match: /^(box-shadow|text-shadow)$/, skip: /^inset/ },
];

const VALUES = {
  colour: /#[0-9a-f]{3,8}\b|\b(?:rgb|hsl)a?\([^)]*\)|\b(?:red|blue|green|white|black|gray|grey|silver|orange|yellow|purple|pink|teal|navy|maroon|olive|lime|aqua|fuchsia)$/i,
  space: /(?<![\w-])-?\d*\.?\d+(?:px|rem|em|ch|vh|vw)\b/g,
  radius: /(?<![\w-])-?\d*\.?\d+(?:px|rem|em|%)\b/g,
  "font-size": /(?<![\w-])-?\d*\.?\d+(?:px|rem|em|%)\b/g,
  weight: /(?<![\w-])\d{3}\b/g,
  tracking: /(?<![\w-])-?\d*\.?\d+(?:px|rem|em)\b/g,
  // A border shorthand holds a width, a style, and a colour. The report wants
  // the width only, so it reads the length tokens of the value.
  "border-width": /(?<![\w-])\d*\.?\d+(?:px|rem|em)\b/g,
  "z-index": /(?<![\w-])-?\d+\b/g,
  shadow: /#[0-9a-f]{3,8}\b|\b(?:rgb|hsl)a?\([^)]*\)|(?<![\w-])-?\d*\.?\d+px\b/gi,
};

// The token values per family, so the report can say "a token has this value".
function tokenValues() {
  const text = readFileSync(tokensFile, "utf8");
  const values = new Map();
  for (const block of text.matchAll(/\{([^{}]*)\}/g)) {
    for (const line of block[1].split(";")) {
      const at = line.indexOf(":");
      if (at === -1) continue;
      const name = line.slice(0, at).trim();
      const value = line.slice(at + 1).trim();
      if (!name.startsWith("--")) continue;
      values.set(name, value);
    }
  }
  return values;
}

const IGNORE = new Set(["0", "auto", "none", "transparent", "currentColor", "inherit", "initial", "unset", "100%", "solid", "dashed", "1fr"]);

function scssFiles(directory) {
  return readdirSync(directory).flatMap((name) => {
    const full = path.join(directory, name);
    if (statSync(full).isDirectory()) return scssFiles(full);
    return name.endsWith(".scss") ? [full] : [];
  });
}

// The selector of a declaration is the last line above it that opens a block,
// with its indentation stripped. Nested at-rules keep their own name.
function declarations(file) {
  const out = [];
  const stack = [];
  const lines = readFileSync(file, "utf8").split("\n");
  lines.forEach((line, index) => {
    const text = line.replace(/\/\/.*$/, "").trim();
    if (!text) return;
    if (line.includes("// token-exempt:")) {
      const exempt = line.slice(line.indexOf("// token-exempt:") + 17).trim();
      out.push({ file: path.relative(root, file), line: index + 1, exempt, text });
      return;
    }
    if (text.endsWith("{")) {
      const head = text.slice(0, -1).trim();
      if (head.startsWith("}")) return;
      stack.push(head);
      return;
    }
    if (text.startsWith("}")) {
      stack.pop();
      return;
    }
    const at = text.indexOf(":");
    if (at === -1) return;
    const property = text.slice(0, at).trim();
    const value = text.slice(at + 1).replace(/;$/, "").trim();
    if (!/^[a-z-]+$/.test(property)) return;
    out.push({
      file,
      line: index + 1,
      property,
      value,
      selector: stack.join(" ").replace(/\s+/g, " ").trim() || "?",
    });
  });
  return out;
}

const tokens = tokenValues();
const byValue = new Map(tokens);
const tokenFor = (value, prefix) => {
  for (const [name, tokenValue] of byValue) {
    if (!name.startsWith(prefix)) continue;
    if (tokenValue.toLowerCase() === value.toLowerCase()) return name;
  }
  return undefined;
};

const files = scssFiles(source).filter(
  (file) => !file.endsWith("_tokens.scss") && !file.endsWith("_breakpoints.scss"),
);
const rows = [];
const unscaled = new Map();
const exemptions = [];

for (const file of files) {
  for (const entry of declarations(file)) {
    if (entry.exempt !== undefined) {
      exemptions.push(entry);
      continue;
    }
    if (!entry.value) continue;
    const family = FAMILIES.find(
      (candidate) => candidate.match.test(entry.property) && !(candidate.skip && candidate.skip.test(entry.value)),
    );
    const literals = [];
    if (family) {
      if (family.name === "colour") {
        const match = entry.value.match(VALUES.colour);
        if (match) literals.push(match[0]);
      } else {
        for (const match of entry.value.matchAll(VALUES[family.name])) {
          if (!IGNORE.has(match[0])) literals.push(match[0]);
        }
      }
      for (const literal of new Set(literals)) {
        rows.push({
          family: family.name,
          value: literal,
          token: tokenFor(literal, family.prefix),
          file: path.relative(root, file),
          line: entry.line,
          property: entry.property,
          selector: entry.selector,
        });
      }
      continue;
    }
    // No family: list the numeric literals so a missing scale is visible.
    for (const match of entry.value.matchAll(/(?<![\w-])-?\d*\.?\d+(?:px|rem|em|ms|s)\b|#[0-9a-f]{3,8}\b/gi)) {
      if (IGNORE.has(match[0])) continue;
      const key = `${entry.property} ${match[0]}`;
      if (!unscaled.has(key)) unscaled.set(key, []);
      unscaled.get(key).push(`${path.relative(root, file)}:${entry.line} ${entry.selector}`);
    }
  }
}

const grouped = new Map();
for (const row of rows) {
  const key = `${row.family}\u0000${row.value}`;
  if (!grouped.has(key)) grouped.set(key, { ...row, uses: [] });
  grouped.get(key).uses.push(row);
}
const report = [...grouped.values()].map((entry) => ({
  family: entry.family,
  value: entry.value,
  token: entry.token ?? null,
  count: entry.uses.length,
  selectors: [...new Set(entry.uses.map((use) => `${use.file}:${use.line} ${use.selector}`))],
}));

if (process.argv.includes("--json")) {
  console.log(JSON.stringify({ literals: report, unscaled: [...unscaled], exemptions }, null, 2));
} else {
  const table = (head, rows) => {
    const width = head.map((_, column) =>
      Math.max(head[column].length, ...rows.map((row) => String(row[column]).length)),
    );
    const line = (row) => row.map((cell, column) => String(cell).padEnd(width[column])).join("  ");
    console.log(line(head));
    console.log(line(width.map((value) => "-".repeat(value))));
    for (const row of rows) console.log(line(row));
  };
  const families = [...new Set(report.map((entry) => entry.family))];
  let offScale = 0;
  let adopt = 0;
  for (const rare of [false, true]) {
    // Off-scale first, then values that only need the token name.
    const familyRows = report.filter(
      (entry) => (entry.token === null) === rare,
    );
    if (familyRows.length === 0) continue;
    console.log(rare ? "OFF THE SCALE (no token carries the value)" : "TOKEN EQUALS THE VALUE (adopt the token)");
    table(
      ["family", "value", "token", "uses", "first selector"],
      familyRows
        .sort((left, right) => left.family.localeCompare(right.family) || right.count - left.count)
        .map((entry) => [
          entry.family,
          entry.value,
          entry.token ?? "-",
          entry.count,
          entry.selectors[0].slice(0, 78),
        ]),
    );
    console.log("");
    if (rare) offScale = familyRows.length;
    else adopt = familyRows.length;
  }
  console.log(
    report.length === 0
      ? "every literal in a token family is a token"
      : `families: ${families.join(", ")}`,
  );
  console.log(`distinct literal values with a token family: ${report.length}`);
  console.log(`  a token already carries the value: ${adopt}`);
  console.log(`  off the scale: ${offScale}`);
  console.log(`token-exempt annotations: ${exemptions.length}`);
  console.log(`unscaled property values (no token family): ${unscaled.size}`);
  if (unscaled.size > 0) {
    console.log("");
    table(
      ["property value", "uses", "first use"],
      [...unscaled].sort((left, right) => right[1].length - left[1].length).map(([key, uses]) => [
        key,
        uses.length,
        uses[0].slice(0, 78),
      ]),
    );
  }
}
