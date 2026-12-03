import { createElement } from "react";
import { render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { demoPlan } from "../data/demo";
import type { PlanData } from "../types";
import { infeasibleFix, planChip, planLegend, plannerGapCount, PlannerView } from "./Planner";

function view(data: PlanData) {
  const noop = vi.fn();
  return createElement(PlannerView, {
    data,
    onAction: noop,
    onGeneratePlan: noop,
    onEditAssignment: vi.fn(async () => {}),
    onLoadCandidates: vi.fn(async () => []),
    onLoadFillInReview: vi.fn(async () => ({}) as never),
    onAssignFillIn: vi.fn(async () => {}),
    onPassFillIn: vi.fn(async () => {}),
    onRepairGroups: noop,
    onStartEvent: noop,
    onRedactionChange: noop,
    onLoadHandover: vi.fn(async () => ({}) as never),
    onExportHandover: vi.fn(async () => true),
  });
}

describe("plannerGapCount", () => {
  it("counts the larger of the plan tally and the lock check", () => {
    // MSW-285: the banner and the chip print one number.
    expect(
      plannerGapCount({
        committed: false,
        gaps: 3,
        lockCheck: { holes: [1, 2, 3, 4, 5] },
      }),
    ).toBe(5);
    expect(plannerGapCount({ committed: false, gaps: 3, lockCheck: { holes: [1] } })).toBe(3);
    expect(plannerGapCount({ committed: true, gaps: 3, lockCheck: null })).toBe(3);
    expect(plannerGapCount({ committed: false, gaps: 0, lockCheck: null })).toBe(0);
  });
});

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
    ).toEqual({ label: "Locked · 2 empty spots", tone: "warn" });
  });

  it("stays neutral when a locked plan has no empty cell", () => {
    expect(
      planChip({
        infeasible: false,
        noPlan: false,
        status: "Committed",
        committed: true,
        holeCount: 0,
      }),
    ).toEqual({ label: "Locked", tone: "muted" });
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
    expect(lines).toContain("An empty spot means that no person edits");
    expect(lines).toContain("shuffle mark");
  });

  it("drops the fill-in mark when a fill-in cannot start", () => {
    expect(planLegend(false).join(" ")).not.toContain("shuffle mark");
  });
});

describe("the R1 seed band", () => {
  beforeEach(() => {
    window.history.pushState({}, "", "/");
  });

  // scenario: The host planner shows the R1 seed band
  it("shows one R1 seed owner per track and hides the band from participants", async () => {
    const data = await demoPlan("default");
    const host = render(view(data));
    // One R1 seed row per track, and each cell names the seed owner.
    expect(screen.getAllByTitle(/^Seeded by /)).toHaveLength(data.matrix.length);
    // The seed column is R01, and the exchange matrix starts at R02.
    const headers = screen.getAllByRole("columnheader").map((header) => header.textContent ?? "");
    expect(headers.some((header) => header.startsWith("R01"))).toBe(true);
    expect(headers).toContain("R02");
    host.unmount();
    // The same band is host-only: the participant preview hides every owner.
    window.history.pushState({}, "", "/?participant=1");
    render(view(data));
    expect(screen.queryAllByTitle(/^Seeded by /)).toHaveLength(0);
    expect(screen.getAllByText("Seed owner hidden").length).toBeGreaterThan(0);
  });
});

describe("infeasibleFix", () => {
  it("opens the claim cap control named as the cause", () => {
    const fix = infeasibleFix(
      "Kwame's claim cap is 3, but full coverage needs 11 turns from everyone. Raise Kwame's claim cap in Participants, or set Participation to \"Each person edits up to their claim cap\" in Event setup.",
    );
    expect(fix.label).toBe("Open participants");
    expect(fix.detail).toMatch(/claim cap/i);
  });

  it("opens the participation setting when no cap is named", () => {
    const fix = infeasibleFix("An away range blocks the plan. Switch Participation.");
    expect(fix.label).toBe("Open participation settings");
    // R2 S5: the fix names the option label that the setup shows.
    expect(fix.detail).toBe(
      'Set Participation to "Each person edits up to their claim cap" in Event setup.',
    );
  });
});
