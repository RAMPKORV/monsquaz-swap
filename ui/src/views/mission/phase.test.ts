import { afterEach, beforeEach, describe, expect, it } from "vitest";
import {
  canCloseJoin,
  emptyTracksLine,
  exchangeRangeLine,
  gapLine,
  joinCard,
  missionPhaseLine,
  pairsLine,
  quietLine,
  seedTracksLine,
} from "./phase";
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
    claimCap: 11,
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

  // MSW-113: a paused event says so in the phase line. No deadline runs.
  it("says Paused for a paused event, classic and async", () => {
    expect(missionPhaseLine(event({ phase: "paused", stage: "Paused" }))).toBe(
      "Paused · no deadline runs",
    );
    expect(
      missionPhaseLine(event({ mode: "Async", phase: "paused", stage: "Paused" })),
    ).toBe("Paused · no deadline runs");
    expect(quietLine(event({ phase: "paused", stage: "Paused" }))).toBe(
      "Nothing needs you. The event is paused.",
    );
    expect(
      quietLine(event({ mode: "Async", phase: "paused", stage: "Paused" })),
    ).toBe("Nothing needs you. The event is paused.");
  });

  it("uses the explicit phase after the seed round", () => {
    expect(
      missionPhaseLine(
        event({ phase: "seed-complete", round: 1, nextRound: 2 }),
        "Europe/Stockholm",
      ),
    ).toBe("Round 1 complete · Round 2 is ready");
  });

  it("names the next round between rounds", () => {
    expect(
      missionPhaseLine(
        event({ phase: "between-rounds", round: 3, nextRound: 4 }),
        "Europe/Stockholm",
      ),
    ).toBe("Round 3 complete · Round 4 is ready");
  });

  it("names no control that is not on the screen", () => {
    setNow(1_795_798_800 + 2 * 3600);
    // The deadline passed: the next step owns the decision. The line must not
    // tell the host to use Open Round 4, because no such control is shown.
    const line = missionPhaseLine(event({}), "Europe/Stockholm");
    expect(line).toContain("Round 3 deadline passed");
    expect(line).not.toMatch(/Open Round|closes it|Reveal event/);
  });
  // scenario: The join card names a late seed only when one waits

  it("names a late seed only when one waits", () => {
    setNow(1_795_798_800 + 1);
    const seed = event({
      round: 1,
      phase: "seed-round",
      seedRoundOpen: true,
      seedDeadlineAt: 1_795_700_000,
    });
    expect(missionPhaseLine(seed, "Europe/Stockholm")).not.toMatch(
      /late seed/i,
    );
    expect(
      missionPhaseLine({ ...seed, lateSeedCount: 1 }, "Europe/Stockholm"),
    ).toContain("1 late seed waits for the host");
  });

  it("does not read as not started when all rounds are complete", () => {
    expect(
      missionPhaseLine(
        event({ phase: "rounds-complete", round: 12, nextRound: null }),
        "Europe/Stockholm",
      ),
    ).toContain("reveal is ready");
  });

  // MSW-253: the first round is Round 1, never Round 0.
  it("names the completed seed round as Round 1", () => {
    expect(
      missionPhaseLine(
        event({ phase: "between-rounds", round: 0, nextRound: 2 }),
        "Europe/Stockholm",
      ),
    ).toBe("Round 1 complete · Round 2 is ready");
  });

  it("never renders an empty round range", () => {
    expect(exchangeRangeLine(1)).toBe("There are no exchange rounds.");
    expect(exchangeRangeLine(2)).toBe("Round 2 is an exchange.");
    expect(exchangeRangeLine(12)).toBe("Rounds 2 to 12 are exchanges.");
    for (const total of [0, 1, 2]) {
      expect(exchangeRangeLine(total)).not.toMatch(/Rounds 2 to 1\b/);
    }
  });

  it("names each track that will stay empty", () => {
    expect(emptyTracksLine([])).toBeNull();
    expect(emptyTracksLine(["S5D658"])).toBe(
      "Track S5D658 will stay empty.",
    );
    expect(emptyTracksLine(["S5D658", "S3HP9J"])).toBe(
      "Track S5D658 and Track S3HP9J will stay empty.",
    );
    expect(emptyTracksLine(["S5D658", "S3HP9J", "SXPNS2"])).toBe(
      "Track S5D658, Track S3HP9J and Track SXPNS2 will stay empty.",
    );
  });
});

describe("quiet line", () => {
  beforeEach(() => setNow(1_795_798_800 - 6 * 3600));
  afterEach(() => setNow(null));

  it("names the deadline while the round is open", () => {
    expect(quietLine(event({}), "Europe/Stockholm")).toBe(
      "Nothing needs you. Round 3 closes Fri 27 Nov · 18:00.",
    );
  });

  it("names the next round as the host task, not as nothing to do", () => {
    expect(quietLine(event({ phase: "between-rounds", round: 3, nextRound: 4 }))).toBe(
      "Round 4 is ready. Open it when you are.",
    );
    expect(quietLine(event({ phase: "rounds-complete", round: 12, nextRound: null }))).toBe(
      "Every round is complete. Reveal the event when you are.",
    );
  });

  it("says the round is past its deadline without naming a missing control", () => {
    setNow(1_795_798_800 + 2 * 3600);
    const line = quietLine(event({}), "Europe/Stockholm");
    expect(line).toBe("Nothing needs you. Round 3 is past its deadline.");
    expect(line).not.toMatch(/Open Round|closes it/);
  });
});

describe("join card phase", () => {
  const now = 1_795_798_800;
  beforeEach(() => setNow(now));
  afterEach(() => setNow(null));

  /** A phrase that sells a join the event no longer offers. */
  const sellsJoin = (text: string) =>
    /Joining is open|Make one track|before the seed deadline|Copy join instructions/.test(
      text,
    );

  const joining = event({
    stage: "Join phase",
    phase: "seed-round",
    round: 1,
    seedRoundOpen: true,
    seeded: 6,
    participants: 12,
    seedDeadlineAt: now + 3 * 86_400,
  });

  it("offers the seed step and the copy action while a person can join", () => {
    const card = joinCard(joining);
    expect(card.open).toBe(true);
    expect(card.meta).toBe("Joining is open");
    expect(card.open).toBe(true);
    expect(card.seedStep).toContain("Make one track from the starter pack");
    expect(card.note).toBeNull();
  });

  // Every seed in is a hint, not a gate: the bot still accepts a joining
  // person until the host closes, so the card stays open (cold-start review).
  it("keeps the card open when every expected seed is in", () => {
    const card = joinCard({ ...joining, seeded: 12 });
    expect(card.open).toBe(true);
    expect(card.meta).toBe("Every seed is in");
    expect(card.note).toBe("Every expected seed is in. Joining stays open until you close it.");
  });

  // Every closed state, with the phrase each one must never show.
  const closed: Array<[string, Partial<EventSummary>, string]> = [
    [
      "the seed deadline passed",
      { seedDeadlineAt: now - 3 * 3600 },
      "Seed intake is closed",
    ],
    ["the participants are fixed", { phase: "seed-complete", seedRoundOpen: false }, "participants are fixed"],
    ["the seed round has not opened", { phase: "setup", seedRoundOpen: false }, "not opened"],
    [
      "async intake closed",
      { mode: "Async", seedDeadlineAt: now - 3 * 3600 },
      "Seed intake is closed",
    ],
  ];

  it.each(closed)("closes the join card when %s", (_name, overrides, note) => {
    const card = joinCard(event({ ...joining, ...overrides }));
    expect(card.open).toBe(false);
    expect(card.open).toBe(false);
    expect(card.seedStep).toBeNull();
    expect(card.headline).toContain(note);
    const shown = [card.meta, card.note ?? "", card.headline].join(" ");
    expect(sellsJoin(shown)).toBe(false);
  });

  it("keeps an async join open while intake runs", () => {
    const card = joinCard(event({ ...joining, mode: "Async" }));
    expect(card.open).toBe(true);
    expect(card.open).toBe(true);
  });

  // MSW-113: a paused event is not a locked roster, and it takes no seed.
  it("closes the join card while the event is paused", () => {
    const card = joinCard(event({ ...joining, phase: "paused", stage: "Paused" }));
    expect(card.open).toBe(false);
    expect(card.note).toBe("The event is paused.");
    expect(card.headline).not.toContain("participants are fixed");
    expect(canCloseJoin({ ...joining, phase: "paused", stage: "Paused" })).toBe(false);
  });

  // The chip and the close control read one state (MSW-252).
  it("never says joining is closed beside a live close action", () => {
    const states = [
      joining,
      { ...joining, seeded: 12 },
      { ...joining, seedDeadlineAt: now - 3 * 3600 },
      { ...joining, seedDeadlineAt: now - 3 * 3600, lateSeedCount: 2 },
      { ...joining, seedRoundOpen: false, phase: "seed-complete" as const },
    ];
    for (const state of states) {
      const card = joinCard(state);
      if (canCloseJoin(state)) {
        expect(card.meta).not.toBe("Joining is closed");
      } else {
        expect(card.meta).toBe("Joining is closed");
      }
    }
    expect(joinCard(states[2]!).meta).toBe("Seed deadline passed");
    expect(canCloseJoin(states[2]!)).toBe(true);
  });

  it("names a late seed only when one waits for the host", () => {
    const closed = event({ ...joining, seedDeadlineAt: now - 3 * 3600 });
    const none = joinCard({ ...closed, lateSeedCount: 0 });
    expect(none.note).not.toMatch(/late seed/i);
    expect(none.note).toBe("Seed intake is closed.");

    const one = joinCard({ ...closed, lateSeedCount: 1 });
    expect(one.note).toBe(
      "1 late seed waits for your decision.",
    );

    const two = joinCard({ ...closed, lateSeedCount: 2 });
    expect(two.note).toBe(
      "2 late seeds wait for your decision.",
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
    waitingClaims: 80,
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
      /^Nothing needs you\. Batch 2 releases /,
    );
    expect(missionPhaseLine(async, "Europe/Stockholm", overview)).toMatch(
      /^Queue · batch 2 · next release /,
    );
  });
});

describe("gap line", () => {
  const base = {
    waitingClaims: 80,
    gapCount: 80,
    gapReasons: [{ reason: "not offered", count: 80 }],
  };

  it("drops the reason count when one reason covers every open pair", () => {
    expect(gapLine(base as never)).toBe(
      "80 claims wait for an offer. Not offered yet.",
    );
  });

  it("labels each reason in sentence case", () => {
    expect(
      gapLine({
        waitingClaims: 3,
        gapCount: 5,
        gapReasons: [
          { reason: "expired", count: 2 },
          { reason: "claim cap", count: 3 },
        ],
      } as never),
    ).toBe(
      "3 claims wait for an offer. 5 pairs are still open. Expired: 2 · Claim cap reached: 3",
    );
  });
  // scenario: The async queue counts exposed, offered, and possible pairs

  it("says claims, offers out, and waiting in plain words", () => {
    expect(
      pairsLine({
        exposedPairs: 8,
        offeredPairs: 2,
        waitingClaims: 30,
      } as never),
    ).toBe("8 claims, 2 offers out, 30 waiting.");
  });
});

describe("seed tracks line", () => {
  it("names the target, or says that none is set", () => {
    // MSW-285: an unset target must not read as 10 of 10.
    expect(seedTracksLine({ tracks: 10, expectedSongs: null } as never)).toBe(
      "10 · no target set",
    );
    expect(seedTracksLine({ tracks: 10, expectedSongs: 26 } as never)).toBe(
      "10 of 26",
    );
  });
});

describe("late seed count after a decision", () => {
  const now = 1_795_798_800;
  beforeEach(() => setNow(now));
  afterEach(() => setNow(null));

  const closedJoin = event({
    stage: "Join phase",
    phase: "seed-round",
    round: 1,
    seedRoundOpen: true,
    seeded: 6,
    participants: 12,
    seedDeadlineAt: now - 3 * 3600,
  });
  // scenario: The join card names no late seed when none waits

  // TODO(scenario): The join card drops a late seed that the host decided (proposal pending approval)
  it("does not claim a late seed waits when none is pending", () => {
    const card = joinCard(event({ ...closedJoin, lateSeedCount: 0 }));
    expect(card.note).toBe("Seed intake is closed.");
    expect(card.headline).not.toContain("late seed");
  });

  it("names the one late seed with a singular verb", () => {
    const card = joinCard(event({ ...closedJoin, lateSeedCount: 1 }));
    expect(card.note).toBe(
      "1 late seed waits for your decision.",
    );
  });

  it("names two late seeds with a plural verb", () => {
    const card = joinCard(event({ ...closedJoin, lateSeedCount: 2 }));
    expect(card.note).toBe(
      "2 late seeds wait for your decision.",
    );
  });

  it("drops the late seed sentence from the phase line", () => {
    expect(
      missionPhaseLine(
        event({ ...closedJoin, lateSeedCount: 0 }),
        "Europe/Stockholm",
      ),
    ).toContain("close joining when you are ready");
    expect(
      missionPhaseLine(
        event({ ...closedJoin, lateSeedCount: 1 }),
        "Europe/Stockholm",
      ),
    ).toContain("1 late seed waits for the host");
  });
});
