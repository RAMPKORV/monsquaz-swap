// MSW-173: every design-gate browser step needs a deadline, the gate reuses
// one browser with bounded concurrency, and --only runs one page.
import assert from "node:assert/strict";
import test from "node:test";
import {
  DesignStepError,
  runPool,
  runStep,
  selectPages,
} from "../design-runs.mjs";

const never = () => new Promise(() => {});

test("a stalled step fails with the page, the step, and the deadline", async () => {
  await assert.rejects(
    runStep("mission", "wait for data-app-status=ready", never, 40),
    (error) => {
      assert.ok(error instanceof DesignStepError);
      assert.match(error.message, /^mission: wait for data-app-status=ready/);
      assert.match(error.message, /within 0s/);
      return true;
    },
  );
});

test("a step that finishes under the deadline returns its value", async () => {
  const value = await runStep("mission", "audit", async () => "ok", 1000);
  assert.equal(value, "ok");
});

test("a real step error is not replaced by the deadline", async () => {
  await assert.rejects(
    runStep(
      "mission",
      "audit",
      async () => {
        throw new Error("horizontal overflow on .card");
      },
      1000,
    ),
    /mission: audit: horizontal overflow on \.card/,
  );
});

test("the pool bounds concurrency and keeps the input order", async () => {
  let active = 0;
  let peak = 0;
  const results = await runPool([1, 2, 3, 4, 5], 2, async (item) => {
    active += 1;
    peak = Math.max(peak, active);
    await new Promise((resolve) => setTimeout(resolve, 5));
    active -= 1;
    return item * 10;
  });
  assert.equal(peak, 2);
  assert.deepEqual(results, [10, 20, 30, 40, 50]);
});

test("the pool stops at the first failure instead of draining the queue", async () => {
  let started = 0;
  await assert.rejects(
    runPool([1, 2, 3, 4, 5, 6], 1, async (item) => {
      started += 1;
      if (item === 2) {
        throw new Error("page 2 is stuck");
      }
      return item;
    }),
    /page 2 is stuck/,
  );
  assert.equal(started, 2);
});

test("--only selects one page and rejects an unknown name", () => {
  const pages = [{ id: "mission" }, { id: "setup" }, { id: "people" }];
  assert.deepEqual(
    selectPages(pages, "setup").map((page) => page.id),
    ["setup"],
  );
  assert.deepEqual(
    selectPages(pages, "setup,people").map((page) => page.id),
    ["setup", "people"],
  );
  assert.equal(selectPages(pages, undefined).length, 3);
  assert.throws(() => selectPages(pages, "missions"), /unknown page missions/);
});
