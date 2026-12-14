import { describe, expect, it } from "vitest";
import { lengthSummary } from "./length";

describe("lengthSummary", () => {
  it("uses seeds minus one without a cap", () => {
    expect(lengthSummary(6, null, "Classic")).toMatchObject({
      headline: "6 seeds so far → 6 rounds",
      rounds: "R01 seeds · R02–R06 editing",
      detail: "Each participant edits each of the 5 other tracks once.",
      warning: null,
      exchangeRounds: 5,
      totalRounds: 6,
    });
  });

  it("honors a valid cap", () => {
    expect(lengthSummary(6, 3, "Classic")).toMatchObject({
      headline: "6 seeds so far → 4 rounds",
      rounds: "R01 seeds · R02–R04 editing",
      detail: "You capped editing rounds at 3, so each participant edits 3 of the 5 other tracks.",
      warning: null,
      exchangeRounds: 3,
    });
  });

  it("says up to when each person chooses their tracks", () => {
    expect(lengthSummary(6, null, "Classic", undefined, true)?.detail).toBe(
      "Each participant edits up to 5 of the 5 other tracks.",
    );
    expect(lengthSummary(6, 3, "Classic", undefined, true)?.detail).toBe(
      "You capped editing rounds at 3, so each participant edits up to 3 of the 5 other tracks.",
    );
  });

  it("warns about a cap above seeds minus one", () => {
    const summary = lengthSummary(6, 8, "Classic");
    expect(summary?.exchangeRounds).toBe(5);
    expect(summary?.rounds).toBe("R01 seeds · R02–R06 editing");
    expect(summary?.warning).toBe(
      "You planned 8 editing rounds. 6 seeds allow at most 5. Lower the cap or wait for more seeds.",
    );
  });

  it("handles zero and one seed", () => {
    expect(lengthSummary(0, null, "Classic")).toMatchObject({
      headline: "No seeds yet",
      rounds: "R01 seeds",
      exchangeRounds: 0,
      totalRounds: 0,
    });
    expect(lengthSummary(1, null, "Classic")).toMatchObject({
      headline: "1 seed so far → 1 round",
      rounds: "R01 seeds",
      detail: "Editing rounds start when two seeds are in.",
      exchangeRounds: 0,
    });
  });

  it("has no rounds text for queue", () => {
    expect(lengthSummary(6, null, "Queue")).toBeNull();
  });

  it("never exceeds seeds minus one", () => {
    for (let seeds = 0; seeds < 30; seeds += 1) {
      for (const cap of [null, 0, 1, 5, 40]) {
        const summary = lengthSummary(seeds, cap, "Classic")!;
        expect(summary.exchangeRounds).toBeLessThanOrEqual(Math.max(0, seeds - 1));
      }
    }
  });
});
