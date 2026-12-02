// MSW-285: one number, one source. The mission card, the People totals, and
// the planner read the same count for one fixture event.
import { describe, expect, it } from "vitest";
import asyncFixture from "./data/fixtures/async.json";
import denseFixture from "./data/fixtures/dense.json";
import flexibleFixture from "./data/fixtures/flexible.json";
import { statusCounts } from "./peopleStatus";
import { gapLine, pairsLine } from "./views/mission/phase";
import { claimCapLimit, shownClaimCap } from "./views/People";
import { plannerGapCount } from "./views/Planner";
import type { AsyncOverview, EventSummary, PeopleData, PlanData } from "./types";

const view = <T,>(fixture: unknown, name: string): T =>
  (fixture as { views: Record<string, T> }).views[name]!;

describe("the numbers agree across surfaces", () => {
  it("counts the same people on the mission card and the roster", () => {
    for (const fixture of [asyncFixture, denseFixture]) {
      const mission = view<{ event: EventSummary; asyncOverview: AsyncOverview | null }>(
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
    const mission = view<{ event: EventSummary; asyncOverview: AsyncOverview }>(
      asyncFixture,
      "mission",
    );
    const people = view<PeopleData>(asyncFixture, "people");
    const cap = claimCapLimit(people.event);
    expect(cap).toBe(4);
    // The mission's claim target is the same cap for every person.
    expect(mission.asyncOverview.targetHandoffs).toBe(cap * mission.asyncOverview.people);
    for (const row of people.rows) {
      expect(shownClaimCap(row, people.event)).toBe(cap);
    }
  });

  it("uses the same waiting number for both queue lines", () => {
    const mission = view<{ asyncOverview: AsyncOverview }>(asyncFixture, "mission");
    const overview = mission.asyncOverview;
    const waiting = pairsLine(overview).match(/, (\d+) waiting\.$/)![1];
    const head = gapLine(overview).match(/^(\d+) claims? wait/)![1];
    expect(waiting).toBe(String(overview.waitingClaims));
    expect(head).toBe(String(overview.waitingClaims));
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
