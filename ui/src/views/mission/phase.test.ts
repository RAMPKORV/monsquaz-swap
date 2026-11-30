import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { gapLine, missionPhaseLine, pairsLine, quietLine } from "./phase";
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
      "Round 3 closes Fri 27 Nov · 18:00 (in 6h)",
    );
  });

  it("uses the explicit phase after the seed round", () => {
    expect(
      missionPhaseLine(
        event({ phase: "seed-complete", round: 1, nextRound: 2 }),
        "Europe/Stockholm",
      ),
    ).toBe("Round 1 complete · next Round 2");
  });

  it("names the next round between rounds", () => {
    expect(
      missionPhaseLine(
        event({ phase: "between-rounds", round: 3, nextRound: 4 }),
        "Europe/Stockholm",
      ),
    ).toBe("Round 3 complete · next Round 4");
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
      "Round 4 is ready. Open it when you are.",
    );
    expect(quietLine(event({ phase: "rounds-complete", round: 12, nextRound: null }))).toBe(
      "Every round is complete. Reveal the event when you are.",
    );
  });

  it("keeps the current round deadline in one calm sentence", () => {
    expect(quietLine(event({}), "Europe/Stockholm")).toBe(
      "Nothing needs you. Round 3 deadline passed; close the round when the work is in.",
    );
  });
});

describe("async wave lines", () => {
  const overview = {
    expectedSongs: null,
    tracks: 10,
    people: 10,
    exposedPairs: 0,
    possiblePairs: 80,
    offeredPairs: 0,
    claimedHandoffs: 0,
    targetHandoffs: 0,
    paused: 0,
    gapCount: 0,
    gapReasons: [],
    gaps: [],
    nextWave: 2,
    nextReleaseAt: 1_795_798_800,
  };
  const async = event({ mode: "Async", phase: "exchange-round" });

  it("names the wave, not a bare number", () => {
    expect(quietLine(async, "Europe/Stockholm", overview)).toMatch(
      /^Nothing needs you\. Wave 2 releases /,
    );
    expect(missionPhaseLine(async, "Europe/Stockholm", overview)).toMatch(
      /^Async queue · wave 2 · next release /,
    );
  });
});

describe("gap line", () => {
  const base = { gapCount: 80, gapReasons: [{ reason: "not offered", count: 80 }] };

  it("drops the count when one reason covers every gap", () => {
    expect(gapLine(base as never)).toBe(
      "80 pairs wait for an offer. Not offered yet.",
    );
  });

  it("labels each reason in sentence case", () => {
    expect(
      gapLine({
        gapCount: 5,
        gapReasons: [
          { reason: "expired", count: 2 },
          { reason: "claim cap", count: 3 },
        ],
      } as never),
    ).toBe("5 pairs wait for an offer. Expired: 2 · Claim cap reached: 3");
  });

  it("adds exposed, offered, and waiting to the possible count", () => {
    expect(
      pairsLine({
        exposedPairs: 8,
        offeredPairs: 2,
        possiblePairs: 90,
      } as never),
    ).toBe("8 exposed · 2 offered of 90 possible.");
  });
});
