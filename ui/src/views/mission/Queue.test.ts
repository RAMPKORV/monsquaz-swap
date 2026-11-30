import { createElement } from "react";
import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { Decision, MissionControl, RoundRow } from "../../types";
import { Queue, buildQueue, rejoinLine, type QueueHandlers } from "./Queue";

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
      packType: "Module template + samples",
      packNeeded: true,
      rotation: "Participants",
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
  // scenario: A late async seed waits for host review
  it("asks the host to review an async late seed with its quotas", () => {
    const base = mission([]);
    const asyncMission: MissionControl = {
      ...base,
      event: { ...base.event!, mode: "Async" },
      lateSeeds: [
        {
          id: "late-1",
          displayName: "Lou",
          trackCode: "SLATE",
          createdAt: 1,
          feasibility: {
            allowed: true,
            reasonCode: null,
            reason: null,
            lateJoinerQuota: 2,
            trackMinEditors: 1,
          },
        },
        {
          id: "late-2",
          displayName: "Kim",
          trackCode: "SFULL",
          createdAt: 2,
          feasibility: {
            allowed: false,
            reasonCode: "capacity_full",
            reason: "No participant can claim another track (claim cap reached).",
            lateJoinerQuota: 2,
            trackMinEditors: 1,
          },
        },
      ],
    };
    const queue = buildQueue(asyncMission);
    expect(queue.map((item) => item.kind)).toEqual(["Late seed", "Late seed"]);
    expect(queue[0].consequence).toContain("Accept adds track SLATE and Lou to the event.");
    expect(queue[0].consequence).toContain("Lou gets 2 claims");
    expect(queue[0].consequence).toContain("needs 1 editor");
    // Both outcomes name the track and what the person is told.
    expect(queue[0].summary).toBe("Track SLATE waits for your review");
    expect(queue[0].consequence).toContain(
      "Decline tells Lou the host could not add the seed; Lou can still get a track to edit later.",
    );
    expect(queue[1].consequence).toContain("Track SFULL stays out of the event");
    const refused = buildQueue({
      ...asyncMission,
      lateSeeds: asyncMission.lateSeeds.slice(1),
    });
    const onLateSeed = vi.fn();
    const handlers = { onLateSeed } as unknown as QueueHandlers;
    render(createElement(Queue, { items: refused, handlers, empty: null }));
    expect(screen.getByRole("button", { name: "Accept seed" })).toBeDisabled();
    expect(screen.getByText(/claim cap reached/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Decline" }));
    expect(onLateSeed).toHaveBeenCalledWith(refused[0], false);
  });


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

  it("names who must join again and offers the message beside Extend", () => {
    const from = 1_795_797_000;
    const to = 1_795_807_800;
    const queue = buildQueue(
      mission([
        decision({
          id: "outage",
          kind: "Outage",
          decisionId: "evt:outage:1",
          title: "The bot was offline for 3 hours",
          detail:
            "1 deadline passed while the bot was offline: track SP6SB8. It is on hold, so nothing expired. Extend 3 hours gives the time back, and the bot tells each holder the new deadline.",
          actionLabel: "Extend 3 hours",
          outageFrom: from,
          outageTo: to,
        }),
      ]),
    );
    const outage = queue[0];
    expect(outage.consequence).toContain(
      "the bot tells each holder the new deadline",
    );
    expect(rejoinLine(from, to, "Europe/Stockholm")).toBe(
      "Everyone who ran /swap join between Fri 27 Nov · 17:30 and Fri 27 Nov · 20:30, and got no answer, must run it again.",
    );
    const onDecision = vi.fn();
    const onSendRejoinNote = vi.fn();
    const handlers = { onDecision, onSendRejoinNote } as unknown as QueueHandlers;
    render(
      createElement(Queue, {
        items: queue,
        handlers,
        empty: null,
        timezone: "Europe/Stockholm",
      }),
    );
    expect(
      screen.getByText(
        /Everyone who ran \/swap join between Fri 27 Nov · 17:30 and Fri 27 Nov · 20:30, and got no answer, must run it again\./,
      ),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Send them the message" }));
    expect(onSendRejoinNote).toHaveBeenCalledWith(outage);
    fireEvent.click(screen.getByRole("button", { name: "Extend 3 hours" }));
    expect(onDecision).toHaveBeenCalledWith(outage, "extend");
  });
});
