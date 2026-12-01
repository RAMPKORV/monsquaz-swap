#!/usr/bin/env node
// Measure duplication in the compiled stylesheet.
//
//   node scripts/scss-duplicates.mjs                 compile ui/src/App.scss
//   node scripts/scss-duplicates.mjs --css FILE      read a compiled stylesheet
//   node scripts/scss-duplicates.mjs --json          machine-readable output
//
// The report answers four questions about the CSS that the app ships:
//
//   1. which declaration blocks two or more selectors repeat exactly,
//   2. which of those pairs differ in exactly one value,
//   3. which literal values (px, hex, rgb) a token does not carry and that
//      repeat,
//   4. how many rules hold one declaration only.
//
// The source can hide a duplicate behind a mixin, but the browser still reads
// it twice. That is why the report reads the compiled CSS, not the partials.
// A block that repeats in the same at-rule context and next to its twin is
// one rule in the cascade and can merge with no pixel change; the report marks
// that case "adjacent" so a refactor knows it may merge it.
import { readFileSync, mkdirSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const NESTED_AT_RULE = /^@(media|supports|container|layer|document)\b/;
const PX_OR_COLOUR = /^-?\d*\.?\d+(?:px|rem|em|%|s|ms|deg|vh|vw)$|^#[0-9a-f]{3,8}$|^(?:rgb|hsl)a?\(/i;

const strip = (text) =>
  text.replace(/\/\*[\s\S]*?\*\//g, " ").replace(/\s+/g, " ").trim();

function splitTopLevel(text, separator) {
  const parts = [];
  let depth = 0;
  let quote = "";
  let start = 0;
  for (let at = 0; at < text.length; at += 1) {
    const char = text[at];
    if (quote) {
      if (char === quote && text[at - 1] !== "\\") quote = "";
    } else if (char === '"' || char === "'") {
      quote = char;
    } else if (char === "(" || char === "[") {
      depth += 1;
    } else if (char === ")" || char === "]") {
      depth -= 1;
    } else if (char === separator && depth === 0) {
      parts.push(text.slice(start, at));
      start = at + 1;
    }
  }
  parts.push(text.slice(start));
  return parts.map(strip).filter(Boolean);
}

function closeOf(text, from) {
  let depth = 0;
  let quote = "";
  for (let at = from; at < text.length; at += 1) {
    const char = text[at];
    if (quote) {
      if (char === quote && text[at - 1] !== "\\") quote = "";
    } else if (char === '"' || char === "'") {
      quote = char;
    } else if (char === "{") {
      depth += 1;
    } else if (char === "}") {
      depth -= 1;
      if (depth === 0) return at;
    }
  }
  throw new Error("unbalanced block in the stylesheet");
}

// One entry per rule, in document order. A rule keeps its at-rule context and
// its declarations in source order, because a reordered pair of declarations
// can change the result of a shorthand.
function parseRules(css) {
  const rules = [];
  const walk = (text, context) => {
    let prelude = "";
    let at = 0;
    while (at < text.length) {
      const char = text[at];
      if (char !== "{") {
        prelude += char;
        at += 1;
        continue;
      }
      const close = closeOf(text, at);
      const body = text.slice(at + 1, close);
      const head = strip(prelude);
      prelude = "";
      at = close + 1;
      if (!head) throw new Error("a block has no prelude");
      if (NESTED_AT_RULE.test(head)) {
        walk(body, [...context, head]);
        continue;
      }
      const declarations = splitTopLevel(body, ";");
      if (declarations.length === 0) continue;
      rules.push({
        context: context.join(" "),
        selectors: head.startsWith("@") ? [head] : splitTopLevel(head, ","),
        declarations,
        order: rules.length,
      });
    }
  };
  walk(strip(css), []);
  return rules.filter((rule) => !rule.selectors[0].startsWith("@"));
}

const bodyOf = (rule) => rule.declarations.join("; ");

// The cascade only depends on order inside one property family: two rules that
// set different families cannot swap. A shorthand and its longhands share a
// family, so `border` against `border-radius` counts as a clash even though
// they do not overlap. The rule errs toward "do not merge", which is safe.
const SHORTHANDS = new Set([
  "animation",
  "background",
  "border",
  "flex",
  "font",
  "grid",
  "inset",
  "margin",
  "padding",
  "place",
  "text",
  "transition",
]);
const propertyOf = (declaration) => declaration.slice(0, declaration.indexOf(":")).trim();
const familyOf = (declaration) => {
  const [head] = propertyOf(declaration).split("-");
  return SHORTHANDS.has(head) ? head : propertyOf(declaration);
};

// The rules that stand between two occurrences and set a property either of
// them sets. A merge is safe only when this list is empty.
function blockers(rules, group) {
  const families = new Set(group.declarations.map(familyOf));
  const members = new Set(group.rules);
  const first = group.rules[0].order;
  const last = group.rules.at(-1).order;
  return rules.filter(
    (rule) =>
      !members.has(rule) &&
      rule.context === group.context &&
      rule.order > first &&
      rule.order < last &&
      rule.declarations.some((declaration) => families.has(familyOf(declaration))),
  );
}

// A placeholder in `styles/_placeholders.scss` emits at the top of the
// cascade, so `@extend` moves every user above everything before it. That is
// safe only when no earlier rule touches the same family.
function earlierBlockers(rules, group) {
  const families = new Set(group.declarations.map(familyOf));
  const members = new Set(group.rules);
  const last = group.rules.at(-1).order;
  return rules.filter(
    (rule) =>
      !members.has(rule) &&
      rule.context === group.context &&
      rule.order < last &&
      rule.declarations.some((declaration) => families.has(familyOf(declaration))),
  );
}


function groupExact(rules) {
  const groups = new Map();
  for (const rule of rules) {
    const key = `${rule.context}\u0000${bodyOf(rule)}`;
    if (!groups.has(key)) groups.set(key, []);
    groups.get(key).push(rule);
  }
  return [...groups.values()]
    .filter((group) => group.length > 1)
    .map((group) => {
      const shape = {
        context: group[0].context,
        declarations: group[0].declarations,
        rules: group,
        // Two twins that are neighbours in the cascade merge with no pixel
        // change; anything else moves against the rules in between.
        adjacent: group.every((rule, at) => at === 0 || rule.order === group[at - 1].order + 1),
        selectors: group.flatMap((rule) => rule.selectors),
      };
      const between = blockers(rules, shape);
      const before = earlierBlockers(rules, shape);
      return {
        ...shape,
        // A merge at the first occurrence is safe when no rule between the
        // occurrences touches the same property family.
        mergeSafe: between.length === 0,
        // `@extend` emits at the placeholder, at the top of the cascade. It is
        // safe only when no rule before the last occurrence touches the family.
        topSafe: before.length === 0,
        blocker: between[0]?.selectors.join(", "),
      };
    })
    .sort((left, right) => right.rules.length - left.rules.length);
}

// The shape of a value: the same number of parts, and every part either equal
// on both sides or a token, a number with a unit, or a colour. `margin: 0`
// against `margin: 0 16px 16px` is a different shape, not a near duplicate;
// `background: var(--surface-2)` against `var(--surface-3)` is one.
function sameShape(left, right) {
  const parts = (value) => splitTopLevel(value, " ").flatMap((part) => splitTopLevel(part, "/"));
  const a = parts(left);
  const b = parts(right);
  if (a.length !== b.length) return false;
  return a.every((part, at) => {
    const other = b[at];
    if (part === other) return true;
    const family = /^(?:var\(|#|rgb|hsl|-?\d*\.?\d+[a-z%]*$)/;
    return family.test(part) && family.test(other);
  });
}

// Same property names in the same order, with exactly one value different.
// One row per distinct change, with one example pair, because a token search
// that walks every selector pair repeats the same answer hundreds of times.
function groupNear(rules) {
  const rows = new Map();
  const keyOf = (rule) =>
    rule.declarations
      .map((declaration) => declaration.slice(0, declaration.indexOf(":")))
      .join("|");
  const buckets = new Map();
  for (const rule of rules) {
    const key = `${rule.context}\u0000${keyOf(rule)}`;
    if (!buckets.has(key)) buckets.set(key, []);
    buckets.get(key).push(rule);
  }
  for (const bucket of buckets.values()) {
    for (let left = 0; left < bucket.length; left += 1) {
      for (let right = left + 1; right < bucket.length; right += 1) {
        const a = bucket[left].declarations;
        const b = bucket[right].declarations;
        if (a.length !== b.length) continue;
        const differing = a
          .map((declaration, at) => (declaration === b[at] ? null : at))
          .filter((at) => at !== null);
        if (differing.length !== 1) continue;
        const property = a[differing[0]].slice(0, a[differing[0]].indexOf(":"));
        const low = a[differing[0]].slice(a[differing[0]].indexOf(":") + 1).trim();
        const high = b[differing[0]].slice(b[differing[0]].indexOf(":") + 1).trim();
        if (!sameShape(low, high)) continue;
        const change = `${property}: ${low} -> ${high}`;
        if (rows.has(change)) {
          rows.get(change).uses += 1;
          continue;
        }
        rows.set(change, {
          change,
          uses: 1,
          selectors: [bucket[left].selectors.join(", "), bucket[right].selectors.join(", ")],
        });
      }
    }
  }
  return [...rows.values()].sort((left, right) => right.uses - left.uses);
}

// Literal values that repeat and that a token does not carry.
function literalValues(rules) {
  const counts = new Map();
  for (const rule of rules) {
    for (const declaration of rule.declarations) {
      const value = declaration.slice(declaration.indexOf(":") + 1);
      for (const token of splitTopLevel(value, " ").flatMap((part) => splitTopLevel(part, "/"))) {
        if (token === "0" || !PX_OR_COLOUR.test(token)) continue;
        counts.set(token, (counts.get(token) ?? 0) + 1);
      }
    }
  }
  return [...counts]
    .filter(([, count]) => count > 2)
    .sort((left, right) => right[1] - left[1]);
}

async function compile() {
  const require = createRequire(path.join(root, "ui/package.json"));
  const resolved = require.resolve("sass-embedded");
  const { compileAsync } = await import(pathToFileURL(resolved).href);
  return (await compileAsync(path.join(root, "ui/src/App.scss"), { style: "expanded" })).css;
}

const argument = (name) => {
  const at = process.argv.indexOf(name);
  return at === -1 ? undefined : process.argv[at + 1];
};

const json = process.argv.includes("--json");
const cssFile = argument("--css");
const css = cssFile ? readFileSync(cssFile, "utf8") : await compile();
if (!cssFile && process.argv.includes("--save")) {
  mkdirSync(path.join(root, "target"), { recursive: true });
  writeFileSync(path.join(root, "target/app.css"), css);
}

const rules = parseRules(css);
const exact = groupExact(rules);
const near = groupNear(rules);
const literals = literalValues(rules);
const single = rules.filter((rule) => rule.declarations.length === 1);

if (json) {
  console.log(
    JSON.stringify(
      {
        rules: rules.length,
        exact,
        near,
        literals,
        singleDeclaration: { count: single.length, selectors: single.flatMap((r) => r.selectors) },
      },
      null,
      2,
    ),
  );
} else {
  const table = (rows, head) => {
    const width = head.map((_, column) =>
      Math.max(head[column].length, ...rows.map((row) => String(row[column]).length)),
    );
    const line = (row) => row.map((cell, column) => String(cell).padEnd(width[column])).join("  ");
    console.log(line(head));
    console.log(line(width.map((value) => "-".repeat(value))));
    for (const row of rows) console.log(line(row));
  };

  const duplicatedRules = exact.reduce((sum, group) => sum + group.rules.length - 1, 0);
  console.log(`rules: ${rules.length}`);
  console.log(`exact duplicate blocks: ${exact.length} (${duplicatedRules} redundant rules)`);
  console.log(`  adjacent, safe to merge: ${exact.filter((group) => group.adjacent).length}`);
  console.log(`  merge at the first user: ${exact.filter((group) => group.mergeSafe).length}`);
  console.log(`  safe at the top (extend): ${exact.filter((group) => group.topSafe).length}`);
  console.log(`near duplicate pairs (one value differs): ${near.length}`);
  console.log(`single-declaration rules: ${single.length}`);
  console.log("");

  console.log("EXACT DUPLICATES");
  table(
    exact.map((group) => [
      group.rules.length,
      group.declarations.length + "d",
      group.adjacent ? "adjacent" : group.mergeSafe ? "merge" : group.topSafe ? "extend" : "split",
      group.context || "(root)",
      group.selectors.join(", ").slice(0, 100),
    ]),
    ["uses", "size", "cascade", "context", "selectors"],
  );
  console.log("");
  console.log("NEAR DUPLICATES");
  table(
    near.map((pair) => [
      pair.uses,
      pair.change.slice(0, 60),
      pair.selectors.join(" vs ").slice(0, 80),
    ]),
    ["pairs", "change", "selectors"],
  );
  console.log("");
  console.log("REPEATED LITERAL VALUES");
  table(
    literals.slice(0, 30).map(([value, count]) => [count, value]),
    ["uses", "value"],
  );
  console.log("");
  console.log("SINGLE-DECLARATION RULES");
  table(
    single.map((rule) => [rule.selectors.join(", ").slice(0, 100)]),
    ["selector"],
  );
}
