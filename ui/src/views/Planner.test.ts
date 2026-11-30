import { describe, expect, it } from "vitest";
import { infeasibleFix, planChip, planLegend } from "./Planner";

describe("planChip", () => {
  // scenario: A committed schedule shows its empty cells
  it("never says Locked without the empty-cell count", () => {
    expect(
      planChip({
        infeasible: false,
        noPlan: false,
        status: "Committed",
        committed: true,
        holeCount: 2,
      }),
    ).toEqual({ label: "Locked · 2 empty cells", tone: "warn" });
  });

  it("stays green when a locked plan has no empty cell", () => {
    expect(
      planChip({
        infeasible: false,
        noPlan: false,
        status: "Committed",
        committed: true,
        holeCount: 0,
      }),
    ).toEqual({ label: "Locked", tone: "ok" });
  });
});

describe("planLegend", () => {
  it("says R01 shows the seeder, not an editor", () => {
    const lines = planLegend(true).join(" ");
    expect(lines).toContain("R01 shows who seeded the track");
    expect(lines).not.toContain("Each cell shows who edits");
  });

  it("defines Gap and the shuffle mark", () => {
    const lines = planLegend(true).join(" ");
    expect(lines).toContain("Gap means that no person holds");
    expect(lines).toContain("shuffle mark");
  });

  it("drops the fill-in mark when a fill-in cannot start", () => {
    expect(planLegend(false).join(" ")).not.toContain("shuffle mark");
  });
});

describe("infeasibleFix", () => {
  it("opens the claim cap control named as the cause", () => {
    const fix = infeasibleFix(
      "Kwame's claim cap is 3, but full coverage needs 11 editing rounds from everyone. Set Participation to Cap-limited in Event setup.",
    );
    expect(fix.label).toBe("Open participants");
    expect(fix.detail).toMatch(/claim cap/i);
  });

  it("opens the participation setting when no cap is named", () => {
    const fix = infeasibleFix(
      "An away range blocks the plan. Switch Participation to Cap-limited.",
    );
    expect(fix.label).toBe("Open participation settings");
  });
});
