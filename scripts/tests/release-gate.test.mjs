// MSW-191: publish requires green CI on the exact tagged commit.
import assert from "node:assert/strict";
import test from "node:test";

import { decideCiGate } from "../release-gate.mjs";

const SHA = "a".repeat(40);
const OTHER = "b".repeat(40);

test("allows a tag whose commit has a successful CI run", () => {
  const decision = decideCiGate(
    [{ id: 7, head_sha: SHA, status: "completed", conclusion: "success" }],
    SHA,
  );
  assert.equal(decision.ok, true);
  assert.match(decision.reason, /succeeded/);
});

test("refuses a tag whose commit has no CI run", () => {
  const decision = decideCiGate(
    [{ id: 8, head_sha: OTHER, status: "completed", conclusion: "success" }],
    SHA,
  );
  assert.equal(decision.ok, false);
  assert.match(decision.reason, /has not run/);
});

test("refuses while CI is still running", () => {
  const decision = decideCiGate(
    [{ id: 9, head_sha: SHA, status: "in_progress", conclusion: null }],
    SHA,
  );
  assert.equal(decision.ok, false);
  assert.match(decision.reason, /not finished/);
});

test("refuses a failed, cancelled, or skipped CI run", () => {
  for (const conclusion of ["failure", "cancelled", "timed_out", "skipped", "neutral"]) {
    const decision = decideCiGate(
      [{ id: 10, head_sha: SHA, status: "completed", conclusion }],
      SHA,
    );
    assert.equal(decision.ok, false, conclusion);
    assert.match(decision.reason, new RegExp(conclusion));
  }
});

test("refuses when the newest run failed even if an older one passed", () => {
  const decision = decideCiGate(
    [
      { id: 11, head_sha: SHA, status: "completed", conclusion: "success" },
      { id: 12, head_sha: SHA, status: "completed", conclusion: "failure" },
    ],
    SHA,
  );
  assert.equal(decision.ok, false);
  assert.match(decision.reason, /failure/);
});

test("allows a retried commit when one run succeeded and none is pending", () => {
  const decision = decideCiGate(
    [
      { id: 13, head_sha: SHA, status: "completed", conclusion: "failure" },
      { id: 14, head_sha: SHA, status: "completed", conclusion: "success" },
    ],
    SHA,
  );
  assert.equal(decision.ok, true);
});

test("refuses an empty commit sha", () => {
  assert.equal(decideCiGate([], "").ok, false);
});
