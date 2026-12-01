// scripts/scss-tokens.mjs is the census of literal values in the stylesheet.
// This test pins the two answers the gate depends on: a value that a token
// already carries, and a value that must carry a reason.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = path.dirname(path.dirname(path.dirname(fileURLToPath(import.meta.url))));
const work = mkdtempSync(path.join(tmpdir(), "scss-tokens-"));
const tokens = path.join(work, "_tokens.scss");
const source = path.join(work, "source");

writeFileSync(
  tokens,
  `:root {
  --space-1: 4px;
  --space-2: 8px;
  --text-xs: 12px;
  --radius-sm: 4px;
}
`,
);
const files = {
  "_a.scss": `.a {
  padding: 4px;
  margin: 7px;
  gap: var(--space-2);
  border-radius: 4px;
  font-size: 12px;
  padding-left: 9px; // token-exempt: an optical nudge
}
`,
};
mkdirSync(source);
for (const [name, text] of Object.entries(files)) {
  writeFileSync(path.join(source, name), text);
}

const report = JSON.parse(
  execFileSync(process.execPath, [
    path.join(root, "scripts/scss-tokens.mjs"),
    "--source",
    source,
    "--tokens",
    tokens,
    "--json",
  ]).toString(),
);

const literal = (value) => report.literals.find((entry) => entry.value === value);

test("a literal that a token carries is reported with that token", () => {
  assert.equal(literal("4px").token, "--space-1");
  assert.equal(literal("12px").token, "--text-xs");
});

test("a literal off the scale is reported with no token", () => {
  assert.equal(literal("7px").token, null);
});

test("an exempt line is counted, not listed as a literal", () => {
  assert.equal(literal("9px"), undefined);
  assert.equal(report.exemptions.length, 1);
  assert.match(report.exemptions[0].exempt, /optical nudge/);
});

test("a token value counts once per family, not once per use", () => {
  // 4px is both a space and a radius value: two rows, one per family.
  assert.equal(report.literals.filter((entry) => entry.value === "4px").length, 2);
});
