// scripts/scss-duplicates.mjs reads the compiled stylesheet and reports the
// declaration blocks that repeat, so a refactor can tell a merge that keeps
// the cascade from one that moves a rule. This test pins the classification on
// a fixture: a split duplicate, an adjacent one, and a near duplicate that
// differs in one value.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";

const root = path.dirname(path.dirname(path.dirname(fileURLToPath(import.meta.url))));
const fixture = path.join(root, "scripts/tests/fixtures/scss-duplicates.css");

const report = JSON.parse(
  execFileSync(process.execPath, [
    path.join(root, "scripts/scss-duplicates.mjs"),
    "--css",
    fixture,
    "--json",
  ]).toString(),
);

const group = (selectors) =>
  report.exact.find((entry) => entry.selectors.join(", ") === selectors);

test("a duplicate split by a rule of the same property is not safe to merge", () => {
  const split = group(".a, .c");
  assert.ok(split, "the split duplicate is missing");
  assert.equal(split.adjacent, false);
  assert.equal(split.mergeSafe, false);
  assert.equal(split.topSafe, false);
  assert.equal(split.blocker, ".b");
});

test("an adjacent duplicate is safe to merge and to extend", () => {
  const adjacent = group(".d, .e, .f");
  assert.ok(adjacent, "the adjacent duplicate is missing");
  assert.equal(adjacent.adjacent, true);
  assert.equal(adjacent.mergeSafe, true);
  assert.equal(adjacent.topSafe, true);
});

test("a duplicate inside a media query keeps its context", () => {
  const media = group(".g, .h");
  assert.ok(media, "the media-query duplicate is missing");
  assert.equal(media.context, "@media (max-width: 640px)");
});

test("a near duplicate differs in one value of the same shape", () => {
  assert.deepEqual(
    report.near.map((pair) => pair.change),
    ["font-size: 12px -> 13px"],
  );
});

test("the report counts the rules and the single-declaration rules", () => {
  assert.equal(report.rules, 10);
  assert.equal(report.singleDeclaration.count, 8);
});
