// MSW-285: one number, one source. The mission card, the People totals, and
// the planner read the same count for one fixture event.
import { describe, expect, it } from "vitest";
import queueFixture from "./data/fixtures/queue.json";
import denseFixture from "./data/fixtures/dense.json";
import flexibleFixture from "./data/fixtures/flexible.json";
import { statusCounts } from "./peopleStatus";
import { turnsLine } from "./views/mission/phase";
import { claimCapLimit, shownClaimCap } from "./views/People";
import { plannerGapCount } from "./views/Planner";
import type { QueueOverview, EventSummary, PeopleData, PlanData } from "./types";

const view = <T,>(fixture: unknown, name: string): T =>
  (fixture as { views: Record<string, T> }).views[name]!;

describe("the numbers agree across surfaces", () => {
  it("counts the same people on the mission card and the roster", () => {
    for (const fixture of [queueFixture, denseFixture]) {
      const mission = view<{ event: EventSummary; queueOverview: QueueOverview | null }>(
        fixture,
        "mission",
      );
      const people = view<PeopleData>(fixture, "people");
      const counts = statusCounts(people.rows);
      // The mission's participant total counts fill-ins; the People header
      // keeps them in their own total.
      expect(mission.event.participants).toBe(counts.active + counts.fillIns);
      expect(mission.event.fillIns).toBe(counts.fillIns);
    }
  });

  it("prints one claim cap on the queue event and in the roster", () => {
    const mission = view<{ event: EventSummary; queueOverview: QueueOverview }>(
      queueFixture,
      "mission",
    );
    const people = view<PeopleData>(queueFixture, "people");
    const cap = claimCapLimit(people.event);
    expect(cap).toBe(4);
    // The mission's claim target is the same cap for every person.
    expect(mission.queueOverview.targetHandoffs).toBe(cap * mission.queueOverview.people);
    for (const row of people.rows) {
      expect(shownClaimCap(row, people.event)).toBe(cap);
    }
  });

  it("uses the same waiting number for both queue lines", () => {
    const mission = view<{ queueOverview: QueueOverview }>(queueFixture, "mission");
    const overview = mission.queueOverview;
    const waiting = turnsLine(overview).match(/Not yet offered (\d+) /)![1];
    expect(waiting).toBe(String(overview.waitingClaims));
    // Waiting is the claims still reachable, not the whole pair space.
    expect(overview.waitingClaims).toBe(
      overview.targetHandoffs - overview.exposedPairs - overview.offeredPairs,
    );
    expect(overview.exposedPairs + overview.offeredPairs + overview.gapCount).toBe(
      overview.possiblePairs,
    );
  });

  it("prints one empty-cell number in the planner banner and the chip", () => {
    const plan = view<PlanData>(flexibleFixture, "plan");
    expect(plannerGapCount(plan)).toBe(plan.gaps);
    expect(plannerGapCount(plan)).toBe(plan.lockCheck?.holes.length ?? 0);
  });
});
