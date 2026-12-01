// The lint baseline must survive an edit that moves an old finding (MSW-146).
// A React Compiler diagnostic ends with a code frame, and the frame holds line
// numbers. A key that includes the frame turns every edit above the finding
// into a "new" finding, and the gate then fails for a line that only moved.
import assert from "node:assert/strict";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import test from "node:test";
import { runBaseline } from "../lint-baseline.mjs";

const diagnostic = (line) =>
  [
    "Error: Calling setState synchronously within an effect can trigger cascading renders",
    "",
    "Effects are intended to synchronize state between React and external systems.",
    "",
    `/home/someone/repo/ui/src/App.tsx:${line}:7`,
    `  ${line - 1} |     ) {`,
    `> ${line} |       setStreamSafe(true);`,
  ].join("\n");

const finding = (line) => ({
  file: "ui/src/App.tsx",
  rule: "react-hooks/set-state-in-effect",
  text: diagnostic(line),
});

function withBaseline(findings, check) {
  const directory = mkdtempSync(join(tmpdir(), "lint-baseline-"));
  const baselineFile = join(directory, "baseline.json");
  const log = console.log;
  console.log = () => {};
  try {
    runBaseline({ name: "test", baselineFile, reason: "test", findings, update: true });
    check((next) => runBaseline({ name: "test", baselineFile, findings: next }));
  } finally {
    console.log = log;
    rmSync(directory, { recursive: true, force: true });
  }
}

test("a finding that moves to another line stays in the baseline", () => {
  withBaseline([finding(640)], (run) => {
    assert.equal(run([finding(640)]), 0);
    assert.equal(run([finding(655)]), 0, "the same finding, 15 lines lower");
  });
});

test("a second finding of the same kind in the same file is new", () => {
  withBaseline([finding(640)], (run) => {
    assert.equal(run([finding(640), finding(700)]), 1);
  });
});

test("a one-line message keeps its whole text as the key", () => {
  const plain = { file: "a.ts", rule: "no-thing", text: "Do not use thing A." };
  const other = { file: "a.ts", rule: "no-thing", text: "Do not use thing B." };
  withBaseline([plain], (run) => {
    assert.equal(run([plain]), 0);
    assert.equal(run([other]), 1);
  });
});
