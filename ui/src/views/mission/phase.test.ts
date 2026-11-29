import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { missionPhaseLine, quietLine } from "./phase";
import { setNow } from "../../format";
import type { EventSummary } from "../../types";

function event(overrides: Partial<EventSummary>): EventSummary {
  return {
    id: "e",
    name: "Night Shift Vol. 2",
    mode: "Classic",
    stage: "Active",
    participants: 12,
    seeded: 12,
    fillIns: 0,
    tracks: 12,
    round: 3,
    exchangeRounds: 11,
    totalRounds: 12,
    rounds: 12,
    exchangeCap: null,
    roundDeadlineAt: 1_795_798_800,
    phase: "exchange-round",
    nextRound: null,
    seedRoundOpen: false,
    seedDeadlineAt: null,
    lateSeedCount: 0,
    packId: null,
    packType: "Module template + samples",
    packNeeded: true,
    rotation: "Participants",
    openSchedule: false,
    handoffPolicy: "Strict",
    fillInFlow: "host_appoints",
    fillInWindowHours: 24,
    fillInClaimWindowHours: 6,
    revealEstimateAt: null,
    ...overrides,
  };
}

describe("mission phase line", () => {
  beforeEach(() => setNow(1_795_798_800 - 6 * 3600));
  afterEach(() => setNow(null));
  it("names the current round and its deadline", () => {
    expect(missionPhaseLine(event({}), "Europe/Stockholm")).toBe(
      "R03 closes Fri 27 Nov · 18:00 (in 6h)",
    );
  });

  it("uses the explicit phase after the seed round", () => {
    expect(
      missionPhaseLine(
        event({ phase: "seed-complete", round: 1, nextRound: 2 }),
        "Europe/Stockholm",
      ),
    ).toBe("R01 complete · next R02");
  });

  it("names the next round between rounds", () => {
    expect(
      missionPhaseLine(
        event({ phase: "between-rounds", round: 3, nextRound: 4 }),
        "Europe/Stockholm",
      ),
    ).toBe("R03 complete · next R04");
  });

  it("does not read as not started when all rounds are complete", () => {
    expect(
      missionPhaseLine(
        event({ phase: "rounds-complete", round: 12, nextRound: null }),
        "Europe/Stockholm",
      ),
    ).toContain("reveal is ready");
  });
});

describe("quiet line", () => {
  it("names the next round as the host task, not as nothing to do", () => {
    expect(quietLine(event({ phase: "between-rounds", round: 3, nextRound: 4 }))).toBe(
      "R04 is ready. Open it when you are.",
    );
    expect(quietLine(event({ phase: "rounds-complete", round: 12, nextRound: null }))).toBe(
      "Every round is complete. Reveal the event when you are.",
    );
  });

  it("keeps the current round deadline in one calm sentence", () => {
    expect(quietLine(event({}), "Europe/Stockholm")).toBe(
      "Nothing needs you. R03 deadline passed; close the round when the work is in.",
    );
  });
});
