// MSW-255: a source refactor of the stylesheet must not change the CSS it
// emits.
//
// `scripts/tests/fixtures/scss-baseline.css` is the compiled stylesheet as it
// was before the refactor. Compile ui/src/App.scss, put both sides in the same
// canonical form, and compare them in document order. A moved rule, a changed
// declaration, or a reordered media query fails the comparison.
//
// The canonical form flattens every rule to (at-rule context, selector set,
// declaration block). Selectors are a set inside one rule, so writing
// `.button--quiet:hover` as a nested `&:hover` is invisible. Adjacent rules in
// the same context that declare the same block are one entry, so a placeholder
// or a merged duplicate is invisible too. Everything else keeps its order: a
// rule that leaves its place in the cascade fails.
//
// Regenerate the baseline only for an intended visual change, and review the
// diff of the fixture in the same commit:
//
//   SCSS_PARITY_UPDATE=1 pnpm test:scss
import assert from "node:assert/strict";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import test from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";

const root = path.dirname(path.dirname(path.dirname(fileURLToPath(import.meta.url))));
const baselinePath = path.join(root, "scripts/tests/fixtures/scss-baseline.css");
const entry = path.join(root, "ui/src/App.scss");

async function sassCompile(file) {
  const require = createRequire(path.join(root, "ui/package.json"));
  const resolved = require.resolve("sass-embedded");
  const { compileAsync } = await import(pathToFileURL(resolved).href);
  const result = await compileAsync(file, { style: "expanded" });
  return result.css;
}

const strip = (text) =>
  text.replace(/\/\*[\s\S]*?\*\//g, " ").replace(/\s+/g, " ").trim();

// Split on `separator` at paren and quote depth zero.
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

// A rule body printed by Sass holds declarations only. Keep their order: a
// swapped declaration can change a shorthand/longhand result.
const declarations = (body) =>
  splitTopLevel(strip(body), ";")
    .map((part) => part.replace(/\s*:\s*/, ": "))
    .join("; ");

// Return the index of the `}` that closes the block opened by `from`.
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
  throw new Error("unbalanced block in the compiled CSS");
}

const NESTED_AT_RULE = /^@(media|supports|container|layer|document)\b/;

function walk(text, context, out) {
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
      walk(body, [...context, `@${head}`], out);
    } else if (head.startsWith("@")) {
      // @font-face, @keyframes, and friends: one opaque block, order kept.
      out.push({ context: context.join(" "), selectors: [head], body: declarations(body) });
    } else {
      out.push({
        context: context.join(" "),
        selectors: splitTopLevel(head, ",").sort(),
        body: declarations(body),
      });
    }
  }
  assert.equal(strip(prelude), "", `trailing text in the CSS: ${strip(prelude)}`);
}

export function canonical(css) {
  const out = [];
  walk(strip(css), [], out);
  const merged = [];
  for (const rule of out) {
    const previous = merged.at(-1);
    if (
      previous &&
      previous.context === rule.context &&
      previous.body === rule.body &&
      !previous.selectors[0].startsWith("@") &&
      !rule.selectors[0].startsWith("@")
    ) {
      previous.selectors = [...new Set([...previous.selectors, ...rule.selectors])].sort();
      continue;
    }
    merged.push({ ...rule, selectors: [...rule.selectors] });
  }
  return merged.map(
    (rule) => `${rule.context} | ${rule.selectors.join(", ")} | ${rule.body}`,
  );
}

function firstDifference(expected, actual) {
  const limit = Math.max(expected.length, actual.length);
  for (let at = 0; at < limit; at += 1) {
    if (expected[at] === actual[at]) continue;
    const from = Math.max(0, at - 2);
    return [
      `first difference at rule ${at}`,
      expected.slice(from, at + 2).map((line) => `baseline: ${line}`).join("\n"),
      actual.slice(from, at + 2).map((line) => `scss:     ${line}`).join("\n"),
    ].join("\n");
  }
  return "";
}

test("the stylesheet emits the CSS of the frozen baseline", async (t) => {
  if (!existsSync(path.join(root, "ui/node_modules/sass-embedded/package.json"))) {
    t.skip("ui dependencies are not installed");
    return;
  }
  const css = await sassCompile(entry);

  if (process.env.SCSS_PARITY_UPDATE === "1") {
    mkdirSync(path.dirname(baselinePath), { recursive: true });
    writeFileSync(baselinePath, css);
    t.diagnostic(`baseline written: ${path.relative(root, baselinePath)}`);
    return;
  }
  assert.ok(existsSync(baselinePath), "the baseline fixture is missing");

  const after = canonical(css);
  const before = canonical(readFileSync(baselinePath, "utf8"));
  assert.notEqual(after.length, 0, "the SCSS compiled to nothing");
  t.diagnostic(`canonical rules: ${after.length}`);
  const difference = firstDifference(before, after);
  assert.equal(
    difference,
    "",
    `the emitted CSS changed against the frozen baseline\n${difference}`,
  );
});
