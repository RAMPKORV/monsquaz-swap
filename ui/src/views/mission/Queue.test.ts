import { createElement } from "react";
import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { Decision, MissionControl, RoundRow } from "../../types";
import { Queue, buildQueue, type QueueHandlers } from "./Queue";

function decision(overrides: Partial<Decision>): Decision {
  return {
    id: "decision",
    kind: "Deadline",
    title: "A decision",
    detail: "A detail",
    due: "Now",
    actionLabel: "Review",
    ...overrides,
  };
}

function mission(
  decisions: Decision[],
  rounds: RoundRow[] = [],
): MissionControl {
  return {
    firstRun: false,
    event: {
      id: "event",
      name: "Event",
      mode: "Classic",
      stage: "Active",
      participants: 2,
      seeded: 2,
      fillIns: 0,
      tracks: 2,
      round: 3,
      exchangeRounds: 2,
      totalRounds: 3,
      rounds: 3,
      exchangeCap: null,
      roundDeadlineAt: null,
      phase: "exchange-round",
      nextRound: null,
      seedRoundOpen: false,
      seedDeadlineAt: null,
      lateSeedCount: 0,
      packId: null,
      openSchedule: false,
      handoffPolicy: "Strict",
      fillInFlow: "host_appoints",
      fillInWindowHours: 24,
      fillInClaimWindowHours: 6,
      revealEstimateAt: null,
    },
    bot: {
      status: "Online",
      label: "Bot",
      detail: "Online",
      lastSeen: null,
    },
    nextAction: null,
    decisions,
    activity: [],
    timeline: [],
    rounds,
    facts: [],
    join: { formats: ["it"], maxFileMib: 20 },
    lateSeeds: [],
    asyncOverview: null,
  };
}

describe("buildQueue", () => {
  it("puts an expiry before an extension", () => {
    const queue = buildQueue(
      mission([
        decision({ id: "extension", kind: "Extension" }),
        decision({ id: "expiry", kind: "Expiry", trackCode: "S1", roundNo: 3 }),
      ]),
    );
    expect(queue.map((item) => item.kind)).toEqual(["Expiry", "Extension"]);
  });

  it("uses the button verb for a missed deadline and does not repeat expiry options", () => {
    const queue = buildQueue(
      mission([
        decision({ id: "d", kind: "Deadline", holderName: "Ada" }),
        decision({ id: "e", kind: "Expiry", detail: "Pause or re-offer." }),
      ]),
    );
    const deadline = queue.find((item) => item.id === "d");
    const expiry = queue.find((item) => item.id === "e");
    expect(deadline?.consequence).toBe(
      "Extend: 6 more hours. Mark missed: the track moves on without Ada. Keep waiting: nothing changes.",
    );
    expect(deadline?.consequence).not.toMatch(/counts the pair as seen/);
    expect(expiry?.consequence).toBe("Pause or re-offer.");
  });

  it("dedupes a gap by track and round, not by track alone", () => {
    const decisionItem = decision({
      id: "fill-in",
      kind: "Fill-in",
      trackCode: "S1",
      roundNo: 3,
    });
    const current: RoundRow = {
      round: 3,
      kind: "exchange",
      state: "current",
      deadlineAt: null,
      cells: ["gap"],
      trackCodes: ["S1"],
    };
    expect(buildQueue(mission([decisionItem], [current]))).toHaveLength(1);
    const next: RoundRow = { ...current, round: 4 };
    expect(buildQueue(mission([decisionItem], [next]))).toHaveLength(2);
  });

  it("puts the welcome-back card first and extends with one action", () => {
    const queue = buildQueue(
      mission([
        decision({ id: "deadline", kind: "Deadline" }),
        decision({
          id: "outage",
          kind: "Outage",
          decisionId: "evt:outage:1",
          title: "The bot was offline for 10 minutes",
        }),
      ]),
    );
    expect(queue.map((item) => item.kind)).toEqual(["Outage", "Deadline"]);
    const onDecision = vi.fn();
    const handlers = { onDecision } as unknown as QueueHandlers;
    render(createElement(Queue, { items: queue, handlers, empty: null }));
    fireEvent.click(
      screen.getByRole("button", { name: "Extend by the outage length" }),
    );
    expect(onDecision).toHaveBeenCalledWith(queue[0], "extend");
  });
});
