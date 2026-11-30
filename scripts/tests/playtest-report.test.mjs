import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";
import {
  SCENARIOS,
  parseNotes,
  renderReport,
  renderTemplate,
} from "../playtest-report.mjs";

const SCRIPT = fileURLToPath(new URL("../playtest-report.mjs", import.meta.url));

function tempFile(t, name, text) {
  const dir = mkdtempSync(join(tmpdir(), "playtest-report-"));
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const path = join(dir, name);
  writeFileSync(path, text);
  return path;
}

function run(...args) {
  return spawnSync(process.execPath, [SCRIPT, ...args], { encoding: "utf8" });
}

test("a full notes file covers all eight scenarios", () => {
  const notes = SCENARIOS.map((scenario, index) => {
    const result = index === 2 ? "DIFFERS" : "PASS";
    return `## ${index + 1}. ${scenario.label}\nResult: ${result}\n`;
  }).join("\n");
  const records = parseNotes(notes);

  assert.deepEqual(
    records.map((record) => record.status),
    ["pass", "pass", "differs", "pass", "pass", "pass", "pass", "pass"],
  );
  const report = renderReport(records);
  assert.match(report, /Covered: 8 of 8\./);
  assert.match(report, /Write an issue for each difference/);
});

test("a section without a Result line is not covered", () => {
  const records = parseNotes("## 1. Skip\nExpected host screen: filled in\n");
  const skip = records.find((record) => record.id === "skip");
  assert.equal(skip.seen, true);
  assert.equal(skip.status, "missing");
  assert.match(renderReport(records), /Not covered: One pre-claim skip/);
});

test("Result NOT RUN and an unchecked item are gaps", () => {
  const records = parseNotes(
    "## 1. Skip\nResult: NOT RUN\n\n- [ ] Expired offer\n\n- [x] Extension\n",
  );
  assert.equal(records.find((record) => record.id === "skip").status, "not-run");
  assert.equal(records.find((record) => record.id === "expired").status, "not-run");
  assert.equal(records.find((record) => record.id === "extension").status, "pass");
});

test("a result that is not PASS, DIFFERS, or NOT RUN is unclear", () => {
  const records = parseNotes("## 1. Skip\nResult: the host saw a fill-in card\n");
  assert.equal(records.find((record) => record.id === "skip").status, "unclear");
  assert.match(renderReport(records), /result is unclear/);
});

test("a fenced code block does not count as a result", () => {
  const records = parseNotes(
    "```\n## 1. Skip\nResult: PASS\n```\n\n## 1. Skip\nResult: NOT RUN\n",
  );
  assert.equal(records.find((record) => record.id === "skip").status, "not-run");
});

test("the template names every scenario and the accepted results", () => {
  const template = renderTemplate();
  for (const scenario of SCENARIOS) {
    assert.match(template, new RegExp(scenario.label.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")));
  }
  assert.match(template, /Result: PASS/);
  assert.match(template, /Result: NOT RUN/);
});

test("the CLI exits 1 for gaps and 0 for full coverage", (t) => {
  const gap = tempFile(t, "gap.md", "## 1. Skip\nResult: PASS\n");
  const gapRun = run(gap);
  assert.equal(gapRun.status, 1);
  assert.match(gapRun.stdout, /Covered: 1 of 8\./);

  const full = SCENARIOS.map((scenario, index) => {
    return `## ${index + 1}. ${scenario.label}\nResult: PASS\n`;
  }).join("\n");
  const fullPath = tempFile(t, "full.md", full);
  const fullRun = run(fullPath);
  assert.equal(fullRun.status, 0);
  assert.match(fullRun.stdout, /Covered: 8 of 8\./);
});

test("the CLI prints JSON when asked", (t) => {
  const path = tempFile(t, "notes.md", "## 1. Skip\nResult: DIFFERS\n");
  const result = run(path, "--json");
  assert.equal(result.status, 1);
  const parsed = JSON.parse(result.stdout);
  assert.equal(parsed.scenarios[0].id, "skip");
  assert.equal(parsed.scenarios[0].status, "differs");
});
