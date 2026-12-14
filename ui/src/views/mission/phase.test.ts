import { afterEach, beforeEach, describe, expect, it } from "vitest";
import {
  canCloseJoin,
  canStopQueue,
  queueTitlePassed,
  emptyTracksLine,
  nextSeedDeadline,
  passOnLine,
  gapReasonsLine,
  joinCard,
  missionPhaseLine,
  turnsLine,
  quietLine,
  timelineLine,
} from "./phase";
import { setNow } from "../../format";
import type { EventSummary, QueueOverview } from "../../types";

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
    hasPack: true,
    rotation: "Participants",
    openSchedule: false,
    handoffPolicy: "Strict",
    fillInFlow: "host_appoints",
    fillInWindowHours: 24,
    fillInClaimWindowHours: 6,
    roundWindowHours: 24,
    revealEstimateAt: null,
    ...overrides,
  };
}

describe("mission phase line", () => {
  // scenario: The reveal closes every open round
  it("shows no round deadline after the reveal", () => {
    expect(
      timelineLine(
        event({
          phase: "revealed",
          stage: "Reveal",
          seedRoundOpen: false,
          seedDeadlineAt: 1_795_798_800,
        }),
        "Europe/Stockholm",
      ),
    ).toBeNull();
  });

  beforeEach(() => setNow(1_795_798_800 - 6 * 3600));
  afterEach(() => setNow(null));
  // R1 #16: the timeline line states the instant, so the header states it
  // only as a relative time, and one instant never prints twice.
  it("names the current round and its deadline once", () => {
    expect(missionPhaseLine(event({}), "Europe/Stockholm")).toBe("Round 3 closes in 6h");
    expect(timelineLine(event({}), "Europe/Stockholm")).toContain("Fri 27 Nov · 18:00");
    const joining = event({
      phase: "seed-round",
      round: 1,
      seedRoundOpen: true,
      seedDeadlineAt: 1_795_798_800,
    });
    // D-116: classic keeps Round 1; joining names the signup inside it.
    expect(missionPhaseLine(joining, "Europe/Stockholm")).toBe(
      "Round 1 is open · joining · deadline in 6h",
    );
    expect(missionPhaseLine({ ...joining, mode: "Queue" }, "Europe/Stockholm")).toBe(
      "Joining is open · closes in 6h",
    );
  });

  // D-115/D-116: a queue event has joining, not a seed deadline.
  // scenario: A queue event names joining, not a seed deadline
  it("names joining, not a seed deadline, in every queue line", () => {
    const joining = event({
      mode: "Queue",
      stage: "Join phase",
      phase: "seed-round",
      round: 1,
      seedRoundOpen: true,
      seedDeadlineAt: 1_795_798_800,
    });
    expect(timelineLine(joining, "Europe/Stockholm")).toBe("Joining closes Fri 27 Nov · 18:00");
    expect(quietLine(joining, "Europe/Stockholm")).toBe(
      "Nothing needs you. Joining closes Fri 27 Nov · 18:00.",
    );
    expect(quietLine(event({ mode: "Queue", phase: "setup", stage: "Setup" }))).toBe(
      "Choose when joining closes, then open joining.",
    );
    const passed = { ...joining, seedDeadlineAt: 1_795_798_800 - 9 * 3600 };
    expect(missionPhaseLine(passed, "Europe/Stockholm")).toBe("Joining deadline passed 3h ago");
    expect(timelineLine(passed, "Europe/Stockholm")).toBe(
      "Joining deadline passed Fri 27 Nov · 09:00",
    );
    expect(joinCard(passed).meta).toBe("Joining deadline passed");
    // A late seed is a decision, so the calm line never says nothing needs you.
    expect(quietLine({ ...passed, lateSeedCount: 2 }, "Europe/Stockholm")).toBe(
      "The joining deadline passed. 2 late seeds wait for you. Close joining when you are ready.",
    );
    // After the start the old joining deadline is history: the header names the queue.
    const running = event({
      mode: "Queue",
      phase: "exchange-round",
      seedDeadlineAt: 1_795_700_000,
    });
    for (const state of [joining, passed, running]) {
      for (const line of [
        missionPhaseLine(state, "Europe/Stockholm"),
        timelineLine(state, "Europe/Stockholm") ?? "",
        quietLine(state, "Europe/Stockholm"),
        joinCard(state).headline,
      ]) {
        expect(line).not.toMatch(/seed deadline/i);
      }
    }
    expect(timelineLine(running, "Europe/Stockholm")).toBeNull();
  });

  // MSW-113: a paused event says so in the phase line. No deadline runs.
  it("says to build the schedule in schedule review", () => {
    const review = event({ phase: "seed-complete", stage: "Schedule review", round: 1 });
    expect(missionPhaseLine(review, "Europe/Stockholm")).toBe(
      "Round 1 complete · build the schedule",
    );
  });

  it("says Paused for a paused event, classic and queue", () => {
    expect(missionPhaseLine(event({ phase: "paused", stage: "Paused" }))).toBe(
      "Paused · no deadline runs",
    );
    expect(missionPhaseLine(event({ mode: "Queue", phase: "paused", stage: "Paused" }))).toBe(
      "Paused · no deadline runs",
    );
    expect(quietLine(event({ phase: "paused", stage: "Paused" }))).toBe(
      "Nothing needs you. The event is paused.",
    );
    expect(quietLine(event({ mode: "Queue", phase: "paused", stage: "Paused" }))).toBe(
      "Nothing needs you. The event is paused.",
    );
  });

  // R9 #3: a paused stopped queue keeps the server's pause-aware window.
  // scenario: The paused title window reads the server answer
  it("keeps the paused title window on the phase line", () => {
    const paused = event({ mode: "Queue", phase: "paused", stage: "Paused" });
    const window = {
      done: false,
      stopped: true,
      openTurns: 1,
      titlesDueAt: 1_795_798_800 - 3_600,
      titlesPassed: false,
    } as QueueOverview;
    expect(missionPhaseLine(paused, "Europe/Stockholm", window)).toBe(
      "Paused · the queue is stopped · the title window waits until you resume",
    );
    expect(
      missionPhaseLine(paused, "Europe/Stockholm", { ...window, titlesPassed: true }),
    ).toContain("the title window ended at");
  });

  // R9 #4: a present server answer wins. The wall-clock fallback serves only
  // an older snapshot without the flag, and only while the event is not paused.
  it("falls back to the wall clock only without the flag and without a pause", () => {
    const due = { titlesDueAt: 1_795_798_800 - 9 * 3600 } as QueueOverview;
    expect(queueTitlePassed(event({ mode: "Queue" }), due)).toBe(true);
    expect(queueTitlePassed(event({ mode: "Queue", stage: "Paused" }), due)).toBe(false);
    expect(queueTitlePassed(event({ mode: "Queue" }), { ...due, titlesPassed: false })).toBe(false);
    expect(queueTitlePassed(event({ mode: "Queue" }), { ...due, titlesPassed: true })).toBe(true);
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
    expect(missionPhaseLine(seed, "Europe/Stockholm")).not.toMatch(/late seed/i);
    expect(missionPhaseLine({ ...seed, lateSeedCount: 1 }, "Europe/Stockholm")).toContain(
      "1 late seed waits for the host",
    );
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
    // D-116: Round 1 is a normal round; the later rounds pass the tracks on.
    expect(passOnLine(1)).toBe("Round 1 makes the first tracks.");
    expect(passOnLine(2)).toBe("Round 1 makes the first tracks; Round 2 passes them on.");
    expect(passOnLine(12)).toBe("Round 1 makes the first tracks; Rounds 2 to 12 pass them on.");
    for (const total of [0, 1, 2, 12]) {
      expect(passOnLine(total)).not.toMatch(/Rounds 2 to 1\b|exchange/);
    }
  });

  it("names each track that will stay empty by its seed owner", () => {
    expect(emptyTracksLine([])).toBeNull();
    expect(emptyTracksLine(["Mira's seed"])).toBe("Mira's seed will stay empty.");
    expect(emptyTracksLine(["Mira's seed", "Noor's seed"])).toBe(
      "Mira's seed and Noor's seed will stay empty.",
    );
    expect(emptyTracksLine(["a track", "Noor's seed", "Kai's seed"])).toBe(
      "A track, Noor's seed and Kai's seed will stay empty.",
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

  // Before the schedule locks, Round 2 cannot open: the host task is the plan.
  it("names the schedule as the host task after joining closes", () => {
    expect(
      quietLine(
        event({ phase: "seed-complete", stage: "Schedule review", round: 1, nextRound: 2 }),
      ),
    ).toBe("Round 1 is complete. Build and lock the schedule, then open Round 2.");
    expect(
      quietLine(event({ phase: "seed-complete", stage: "Active", round: 1, nextRound: 2 })),
    ).toBe("Round 1 is complete. Open Round 2 when you are.");
  });

  it("names the next round as the host task, not as nothing to do", () => {
    expect(quietLine(event({ phase: "between-rounds", round: 3, nextRound: 4 }))).toBe(
      "Round 4 is ready. Open it when you are.",
    );
    expect(quietLine(event({ phase: "rounds-complete", round: 12, nextRound: null }))).toBe(
      "Every round is complete. Reveal the event when you are.",
    );
  });

  // R2 S11: a passed seed deadline is a host task, not "nothing needs you".
  // scenario: A passed seed deadline asks the host to close joining
  it("names closing joining as the host task once the seed deadline passed", () => {
    for (const mode of ["Classic", "Queue"] as const) {
      const line = quietLine(
        event({
          mode,
          phase: "seed-round",
          stage: "Join phase",
          seedRoundOpen: true,
          seedDeadlineAt: 1_795_798_800 - 7 * 3600,
        }),
        "Europe/Stockholm",
      );
      expect(line).toBe(
        mode === "Queue"
          ? "The joining deadline passed. Close joining when you are ready."
          : "The Round 1 deadline passed. Close Round 1 when you are ready.",
      );
    }
  });

  // scenario: Round 1 uses the round length
  it("starts the Round 1 deadline one round length ahead (D-118)", () => {
    expect(nextSeedDeadline(48)).toBe(1_795_798_800 - 6 * 3600 + 48 * 3600);
    expect(nextSeedDeadline(24)).toBe(1_795_798_800 - 6 * 3600 + 24 * 3600);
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
    /Joining is open|Make one track|before the (seed|Round 1|joining) deadline|Copy join instructions/.test(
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
    ["joining is closed", { phase: "seed-complete", seedRoundOpen: false }, "Nobody can join now"],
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

  // scenario: The join card stays open after the seed deadline until the host closes joining
  it("keeps the join card open after the seed deadline in both modes", () => {
    for (const mode of ["Classic", "Queue"] as const) {
      const card = joinCard(event({ ...joining, mode, seedDeadlineAt: now - 3 * 3600 }));
      expect(card.open).toBe(true);
      expect(card.meta).toBe(
        mode === "Queue" ? "Joining deadline passed" : "Round 1 deadline passed",
      );
      expect(card.note).toContain(
        `People can still join until you ${mode === "Queue" ? "close joining" : "close Round 1"}.`,
      );
      expect(card.headline).not.toMatch(/Nobody can join|intake is closed/i);
    }
  });

  // scenario: People can join a Draft before Round 1 opens
  it("keeps the join card open in Draft and says when the bot writes", () => {
    const draft = event({
      ...joining,
      phase: "setup",
      stage: "Setup",
      seedRoundOpen: false,
      participants: 3,
    });
    const card = joinCard(draft);
    expect(card.open).toBe(true);
    expect(card.seedStep).toBeNull();
    // R3 #8: the line under the title says what a sign-up does now.
    expect(card.detail).toBe("People can sign up now. The bot writes to them when Round 1 opens.");
    expect(card.note).toBe("3 people signed up so far.");
    expect(joinCard({ ...draft, mode: "Queue" }).detail).toContain("when you open joining");
  });

  it("keeps a queue join open while intake runs", () => {
    const card = joinCard(event({ ...joining, mode: "Queue" }));
    expect(card.open).toBe(true);
    expect(card.open).toBe(true);
  });

  // MSW-113, D-055 (R4 S4): a paused signup still takes seeds; the deadline waits.
  // scenario: A paused Round 1 still takes seeds
  it("keeps the join card open while a paused signup takes seeds", () => {
    const paused = joinCard(event({ ...joining, phase: "paused", stage: "Paused" }));
    expect(paused.open).toBe(true);
    expect(paused.meta).toBe("Joining is paused");
    expect(paused.note).toBe("Seeds still arrive. The deadline waits.");
    const card = joinCard(
      event({ ...joining, phase: "paused", stage: "Paused", seedRoundOpen: false }),
    );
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
    expect(joinCard(states[2]!).meta).toBe("Round 1 deadline passed");
    expect(canCloseJoin(states[2]!)).toBe(true);
  });

  it("names a late seed only when one waits for the host", () => {
    const closed = event({ ...joining, seedDeadlineAt: now - 3 * 3600 });
    const none = joinCard({ ...closed, lateSeedCount: 0 });
    expect(none.note).not.toMatch(/late seed/i);
    expect(none.note).toBe(
      "A seed sent now waits for your decision. People can still join until you close Round 1.",
    );

    const one = joinCard({ ...closed, lateSeedCount: 1 });
    expect(one.note).toMatch(/^1 late seed waits for your decision\. /);

    const two = joinCard({ ...closed, lateSeedCount: 2 });
    expect(two.note).toMatch(/^2 late seeds wait for your decision\. /);
  });
});

describe("queue wave lines", () => {
  const overview = {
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
  const queue = event({ mode: "Queue", phase: "exchange-round" });

  it("says the queue has not started before its first batch", () => {
    const before = event({ mode: "Queue", phase: "seed-complete", stage: "Schedule review" });
    expect(missionPhaseLine(before, "Europe/Stockholm", overview)).toBe("Queue · not started");
  });

  it("names the wave, not a bare number", () => {
    expect(quietLine(queue, "Europe/Stockholm", overview)).toMatch(
      /^Nothing needs you\. Batch 2 goes out by itself on /,
    );
    expect(missionPhaseLine(queue, "Europe/Stockholm", overview)).toMatch(
      /^Queue · batch 2 is next$/,
    );
  });

  // D-124: after the last turn the queue is done, not "batch 3 is next".
  it("says the queue is done instead of naming another batch", () => {
    const done = { ...overview, done: true };
    expect(quietLine(queue, "Europe/Stockholm", done)).toBe(
      "Nothing needs you. The queue is done. Reveal the event when you are.",
    );
    expect(missionPhaseLine(queue, "Europe/Stockholm", done)).toBe(
      "Queue done · the reveal is ready",
    );
  });
});

// R9 #1: Stop is offered only after the queue starts. A paused signup still
// takes people and seeds (D-126), so it has no offers to stop.
describe("the queue stop offer", () => {
  const active = event({ mode: "Queue", phase: "exchange-round" });
  const overview = { done: false, stopped: false } as QueueOverview;

  it("accepts a running or a paused started queue", () => {
    expect(canStopQueue(active, overview)).toBe(true);
    expect(canStopQueue({ ...active, stage: "Paused", phase: "paused" }, overview)).toBe(true);
  });

  it("refuses a paused signup and a finished or stopped queue", () => {
    expect(
      canStopQueue({ ...active, stage: "Paused", phase: "paused", seedRoundOpen: true }, overview),
    ).toBe(false);
    expect(canStopQueue(active, { ...overview, done: true })).toBe(false);
    expect(canStopQueue(active, { ...overview, stopped: true })).toBe(false);
    expect(canStopQueue(event({ mode: "Classic" }), null)).toBe(false);
  });
});

describe("queue turn counts (R1 #7)", () => {
  // scenario: The queue counts exposed, offered, and possible pairs
  it("uses one noun and three counts that add up to the total", () => {
    expect(
      turnsLine({
        exposedPairs: 8,
        offeredPairs: 2,
        waitingClaims: 30,
        targetHandoffs: 40,
      } as never),
    ).toBe("8 claimed · 2 offered, not claimed yet · 30 still to offer · 40 in all");
  });

  it("labels each open-pair reason, or says nothing when no pair is open", () => {
    expect(
      gapReasonsLine({
        gapReasons: [
          { reason: "expired", count: 2 },
          { reason: "claim cap", count: 3 },
        ],
      } as never),
    ).toBe("Expired: 2 · Claim cap reached: 3");
    expect(gapReasonsLine({ gapReasons: [] } as never)).toBeNull();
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
    expect(card.note).not.toMatch(/late seed/i);
    expect(card.headline).not.toContain("late seed");
  });

  it("names the one late seed with a singular verb", () => {
    const card = joinCard(event({ ...closedJoin, lateSeedCount: 1 }));
    expect(card.note).toMatch(/^1 late seed waits for your decision\. /);
  });

  it("names two late seeds with a plural verb", () => {
    const card = joinCard(event({ ...closedJoin, lateSeedCount: 2 }));
    expect(card.note).toMatch(/^2 late seeds wait for your decision\. /);
  });

  it("drops the late seed sentence from the phase line", () => {
    expect(
      missionPhaseLine(event({ ...closedJoin, lateSeedCount: 0 }), "Europe/Stockholm"),
    ).toContain("close Round 1 when you are ready");
    expect(
      missionPhaseLine(event({ ...closedJoin, lateSeedCount: 1 }), "Europe/Stockholm"),
    ).toContain("1 late seed waits for the host");
  });
});
