import { createElement } from "react";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { Decision, MissionControl, QueueOverview, RoundRow } from "../../types";
import { Queue, buildQueue, outageWindowLine, type QueueHandlers } from "./Queue";
import { botState, type BotState } from "../../botState";

/** The one online state the pill would show. */
const botOk = botState({
  configured: true,
  restored: false,
  gateway: {
    state: "online",
    attempt: 0,
    lastError: null,
    connectedAt: 1,
    handlerErrors: 0,
  },
});

function build(mission: MissionControl, bot: BotState = botOk) {
  return buildQueue(mission, bot);
}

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

function mission(decisions: Decision[], rounds: RoundRow[] = []): MissionControl {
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
      claimCap: 2,
      roundDeadlineAt: null,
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
    queueOverview: null,
    audio: {
      available: true,
      origin: "bundled",
      version: "openmpt123 0.8.9",
      detail: "Bundled",
    },
  };
}

describe("buildQueue", () => {
  // TODO(scenario): map "The bot card and the pill agree" after approval.
  it("takes the bot card from the same state as the pill", () => {
    const base = mission([]);
    const reconnecting = botState({
      configured: true,
      restored: false,
      gateway: {
        state: "reconnecting",
        attempt: 3,
        lastError: "Discord is not answering",
        connectedAt: null,
        handlerErrors: 0,
      },
    });
    // The event snapshot may lag the gateway. The pill is the truth.
    const items = build({ ...base, bot: { ...base.bot!, status: "Online" } }, reconnecting);
    expect(items.map((item) => item.title)).toEqual(["The bot is reconnecting"]);
    expect(items[0]!.consequence).toContain("The bot cannot send now. Its messages stay queued.");
    // And an online gateway shows no bot card, whatever the snapshot says.
    expect(build({ ...base, bot: { ...base.bot!, status: "Reconnecting" } })).toEqual([]);
  });
  it("asks the host to review a queue late seed with its quotas", () => {
    const base = mission([]);
    const queueMission: MissionControl = {
      ...base,
      event: { ...base.event!, mode: "Queue" },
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
            claimCap: 1,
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
            claimCap: 1,
            lateJoinerQuota: 2,
            trackMinEditors: 1,
          },
        },
      ],
    };
    const queue = build(queueMission);
    expect(queue.map((item) => item.kind)).toEqual(["Late seed", "Late seed"]);
    expect(queue[0].consequence).toContain("Accept adds a track and Lou to the queue.");
    expect(queue[0].consequence).toContain(
      "Lou gets 2 claims: the claim cap of 1 plus one late-join allowance.",
    );
    expect(queue[0].consequence).toContain("needs 1 editor");
    expect(queue[0].personName).toBe("Lou");
    // Both outcomes name the track and what the person is told.
    expect(queue[0].summary).toBe("A track waits for your review");
    expect(queue[0].consequence).toContain("Decline sends Lou a short note.");
    expect(queue[1].consequence).toContain("You cannot accept this seed.");
    const refused = build({
      ...queueMission,
      lateSeeds: queueMission.lateSeeds.slice(1),
    });
    const onLateSeed = vi.fn();
    const handlers = { onLateSeed } as unknown as QueueHandlers;
    render(createElement(Queue, { items: refused, handlers, empty: null }));
    expect(screen.getByRole("button", { name: "Accept seed" })).toBeDisabled();
    expect(screen.getByText(/claim cap reached/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Decline" }));
    expect(onLateSeed).toHaveBeenCalledWith(refused[0], false);
  });

  it("numbers masked late-seed and hole rows so each is distinct", () => {
    const base = mission([]);
    const late = (id: string, code: string, at: number) => ({
      id,
      displayName: `Person ${id}`,
      trackCode: code,
      createdAt: at,
      feasibility: {
        allowed: true,
        reasonCode: null,
        reason: null,
        claimCap: null,
        lateJoinerQuota: null,
        trackMinEditors: null,
      },
    });
    const queueMission: MissionControl = {
      ...base,
      event: { ...base.event!, mode: "Queue" },
      lateSeeds: [late("1", "SA", 1), late("2", "SB", 2)],
      holes: [
        {
          roundNo: 3,
          trackCode: "T1",
          participantId: "p1",
          displayName: "Ana",
          reason: "left",
        },
        {
          roundNo: 3,
          trackCode: "T2",
          participantId: "p2",
          displayName: "Bo",
          reason: "left",
        },
      ],
      rounds: [
        {
          round: 3,
          kind: "exchange",
          state: "current",
          deadlineAt: 0,
          cells: ["gap", "gap"],
          trackCodes: ["T1", "T2"],
        },
      ],
    } as MissionControl;
    const items = buildQueue(queueMission, botOk, {
      names: {
        owners: {},
        people: ["Person 1", "Person 2", "Ana", "Bo"],
        hidden: true,
      },
    });
    const seeds = items.filter((item) => item.kind === "Late seed");
    expect(seeds.map((item) => item.title)).toEqual([
      "A person sent a late seed (1 of 2)",
      "A person sent a late seed (2 of 2)",
    ]);
    const holes = items.filter((item) => item.kind === "Fill-in");
    expect(holes).toHaveLength(2);
    expect(holes[0]!.summary).toContain("(1 of 2)");
    expect(holes[1]!.summary).toContain("(2 of 2)");
  });

  // R5 S3: rounds mode has no queue. A late seed joins the event.
  // scenario: A rounds late seed joins the event
  it("sends a rounds late seed to the event, not to the queue", () => {
    const base = mission([]);
    const rounds: MissionControl = {
      ...base,
      event: { ...base.event!, stage: "Join phase", phase: "seed-round", seedRoundOpen: true },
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
            claimCap: 1,
            lateJoinerQuota: 1,
            trackMinEditors: 1,
          },
        },
      ],
    };
    const item = build(rounds).find((entry) => entry.kind === "Late seed")!;
    expect(item.consequence).toContain("Accept adds a track and Lou to the event.");
    expect(item.consequence).not.toContain("to the queue");
  });

  // MSW-253: a closing round has no rescue left. The gap cards go away and
  // the next step names the tracks that stay empty.
  it("asks for a gap only while the round is open", () => {
    const current: RoundRow = {
      round: 3,
      kind: "exchange",
      state: "current",
      deadlineAt: null,
      cells: ["gap", "gap", "gap"],
      trackCodes: ["S1", "S2", "S3"],
    };
    const open = mission([], [current]);
    expect(build(open)).toHaveLength(3);
    const closing: MissionControl = {
      ...open,
      event: { ...open.event!, phase: "between-rounds", nextRound: 4 },
    };
    expect(build({ ...closing, unresolved: [] })).toHaveLength(0);
    const mixed = build({
      ...open,
      unresolved: [
        { trackCode: "S2", roundNo: 3, passOnly: true },
        { trackCode: "S3", roundNo: 3, passOnly: false },
      ],
    });
    expect(mixed.map((item) => item.passOnly)).toEqual([false, true, false]);
  });

  it("offers the pass inline when no person can take the track", () => {
    const current: RoundRow = {
      round: 3,
      kind: "exchange",
      state: "current",
      deadlineAt: null,
      cells: ["gap"],
      trackCodes: ["S1"],
    };
    const items = build({
      ...mission([], [current]),
      unresolved: [{ trackCode: "S1", roundNo: 3, passOnly: true }],
    });
    const handlers = { onPassFillIn: vi.fn() } as unknown as QueueHandlers;
    render(createElement(Queue, { items, handlers, empty: null }));
    fireEvent.click(screen.getByRole("button", { name: "Pass the track unchanged" }));
    expect(handlers.onPassFillIn).toHaveBeenCalledWith(items[0]);
    expect(screen.queryByRole("button", { name: "Appoint a fill-in" })).not.toBeInTheDocument();
  });

  it("puts an expiry before an extension", () => {
    const queue = build(
      mission([
        decision({ id: "extension", kind: "Extension" }),
        decision({ id: "expiry", kind: "Expiry", trackCode: "S1", roundNo: 3 }),
      ]),
    );
    expect(queue.map((item) => item.kind)).toEqual(["Expiry", "Extension"]);
  });

  it("states the facts of a missed deadline and leaves the choices to the buttons", () => {
    const queue = build(
      mission([
        decision({
          id: "d",
          kind: "Deadline",
          holderName: "Ada",
          deadline: "Fri 27 Nov · 18:00",
          extensionsUsed: 1,
        }),
        decision({ id: "plain", kind: "Deadline", holderName: "Bo" }),
        decision({ id: "e", kind: "Expiry", detail: "Pause or re-offer." }),
      ]),
    );
    const deadline = queue.find((item) => item.id === "d");
    const expiry = queue.find((item) => item.id === "e");
    expect(deadline?.consequence).toBe(
      "Ada still has the track and can still send a file. The deadline was Fri 27 Nov · 18:00. You used 1 of 2 extensions on this turn.",
    );
    // The buttons say what they do. The line above them does not say it again.
    expect(deadline?.consequence).not.toMatch(/Extend:|Mark missed:|Dismiss:/);
    expect(deadline?.missedConsequence).toBe(
      "Ada never gets this track again. It becomes an empty spot until you choose a fill-in, or pass the track on unchanged.",
    );
    expect(queue.find((item) => item.id === "plain")?.consequence).toBe(
      "Bo still has the track and can still send a file.",
    );
    expect(expiry?.consequence).toBe("Pause or re-offer.");
  });

  // R9 #5: a stopped queue sends no more offers, so a missed track stays out.
  // scenario: Mark missed on a stopped queue keeps the track out
  it("keeps a missed track out when the queue is stopped", () => {
    const stopped = mission([decision({ id: "d", kind: "Deadline", holderName: "Ada" })]);
    stopped.event = { ...stopped.event!, mode: "Queue" };
    stopped.queueOverview = {
      tracks: 2,
      people: 2,
      exposedPairs: 0,
      possiblePairs: 2,
      offeredPairs: 0,
      claimedHandoffs: 0,
      targetHandoffs: 2,
      waitingClaims: 2,
      paused: 0,
      gapCount: 0,
      gapReasons: [],
      gaps: [],
      nextWave: 2,
      nextReleaseAt: 0,
      stopped: true,
      done: false,
    } as QueueOverview;
    const deadline = build(stopped).find((item) => item.id === "d");
    expect(deadline?.missedConsequence).toBe(
      "Ada never gets this track again. The queue is stopped, so the track stays out.",
    );
  });

  it("names the kind of the expanded card, and Next step only for the phase step", () => {
    const deadline = build(mission([decision({ id: "deadline", kind: "Deadline" })]));
    const { unmount } = render(
      createElement(Queue, {
        items: deadline,
        handlers: {} as QueueHandlers,
        empty: null,
      }),
    );
    expect(document.querySelector(".next-call .eyebrow")?.textContent).toBe("Deadline");
    // The eyebrow names the kind once: the line beside it does not repeat it.
    expect(document.querySelector(".next-call__head")?.textContent).toBe("Deadline");
    unmount();
    const expiry = build(mission([decision({ id: "expiry", kind: "Expiry" })]));
    const second = render(
      createElement(Queue, {
        items: expiry,
        handlers: {} as QueueHandlers,
        empty: null,
      }),
    );
    expect(document.querySelector(".next-call .eyebrow")?.textContent).toBe("Expiry");
    second.unmount();
    const next = buildQueue(mission([]), botOk, {
      nextStep: {
        title: "Open Round 4",
        detail: null,
        actionLabel: "Open Round 4",
      },
    });
    render(
      createElement(Queue, {
        items: next,
        handlers: {} as QueueHandlers,
        empty: null,
      }),
    );
    expect(document.querySelector(".next-call .eyebrow")?.textContent).toBe("Next step");
  });

  // scenario: The deadline decision card offers clear actions
  it("offers extend, mark missed, and keep waiting on a deadline card", () => {
    const items = build(
      mission([
        decision({
          id: "deadline",
          kind: "Deadline",
          title: "Tove's deadline passed",
          holderName: "Tove",
          assignmentId: "assignment-1",
        }),
      ]),
    );
    const onMarkMissed = vi.fn();
    const handlers = { onMarkMissed } as unknown as QueueHandlers;
    render(createElement(Queue, { items, handlers, empty: null }));
    expect(screen.getByRole("button", { name: "Extend 6 hours" })).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Mark missed" }));
    expect(onMarkMissed).toHaveBeenCalledWith(items[0]);
    // The card names the person and the consequence before the confirm.
    expect(
      screen.getByText(
        "Tove never gets this track again. It becomes an empty spot until you choose a fill-in, or pass the track on unchanged.",
      ),
    ).toBeInTheDocument();
    // D-117: no "Decide later" button.
    expect(screen.queryByRole("button", { name: "Decide later" })).toBeNull();
  });

  // scenario: The extension decision card offers clear actions
  it("offers approve and refuse on an extension card", () => {
    const items = build(
      mission([
        decision({
          id: "extension",
          kind: "Extension",
          title: "Tove asks for 6 more hours",
          holderName: "Tove",
          requestedHours: 6,
          newDeadline: "Fri 27 Nov · 18:00",
        }),
      ]),
    );
    const onDecision = vi.fn();
    const handlers = { onDecision } as unknown as QueueHandlers;
    render(createElement(Queue, { items, handlers, empty: null }));
    fireEvent.click(screen.getByRole("button", { name: "Approve 6 hours" }));
    expect(onDecision).toHaveBeenCalledWith(items[0], "approve");
    // The answered card closes. A second action is a deliberate new open.
    fireEvent.click(
      screen.getByRole("button", {
        name: /^(Open|Needs your decision): Tove asks for 6 more hours/,
      }),
    );
    const refuse = screen.getByRole("button", { name: "Refuse" });
    // Refuse keeps the deadline, so it is not a destructive action.
    expect(refuse).toHaveClass("button--secondary");
    expect(screen.getByText(/The deadline moves to Fri 27 Nov · 18:00/)).toBeInTheDocument();
    fireEvent.click(refuse);
    expect(onDecision).toHaveBeenCalledWith(items[0], "refuse");
  });

  it("keeps the extension request above the overdue card for one turn", () => {
    const queue = build(
      mission([
        decision({
          id: "deadline",
          kind: "Deadline",
          title: "Tove missed the deadline",
          trackCode: "S1",
          roundNo: 2,
        }),
        decision({
          id: "extension",
          kind: "Extension",
          title: "Tove asks for 6 more hours",
          trackCode: "S1",
          roundNo: 2,
          holderName: "Tove",
          requestedHours: 6,
        }),
      ]),
    );
    expect(queue.map((item) => item.kind)).toEqual(["Extension"]);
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
    expect(
      build({
        ...mission([decisionItem], [current]),
        unresolved: [{ trackCode: "S1", roundNo: 3, passOnly: false }],
      }),
    ).toHaveLength(1);
    const next: RoundRow = { ...current, round: 4 };
    expect(
      build({
        ...mission([decisionItem], [next]),
        unresolved: [{ trackCode: "S1", roundNo: 4, passOnly: false }],
      }),
    ).toHaveLength(2);
  });

  // TODO(scenario): map "The destructive late-seed choice is not the default"
  // after approval.
  it("offers Accept first and keeps Decline secondary", () => {
    const base = mission([]);
    const queueMission: MissionControl = {
      ...base,
      event: { ...base.event!, mode: "Queue" },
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
            claimCap: 4,
            lateJoinerQuota: 5,
            trackMinEditors: 4,
          },
        },
      ],
    };
    const items = build(queueMission);
    const handlers = {} as unknown as QueueHandlers;
    render(createElement(Queue, { items, handlers, empty: null }));
    const buttons = screen.getAllByRole("button").map((button) => button.textContent?.trim());
    // The irreversible choice must never read as the default: Accept leads,
    // Decline is a plain secondary.
    expect(buttons.indexOf("Accept seed")).toBeLessThan(buttons.indexOf("Decline"));
    expect(screen.getByRole("button", { name: "Accept seed" })).toHaveClass("button--primary");
    expect(screen.getByRole("button", { name: "Decline" })).toHaveClass("button--secondary");
    expect(screen.getByRole("button", { name: "Decline" })).not.toHaveClass("button--danger");
    expect(screen.getByText(/This cannot be undone\./)).toBeInTheDocument();
    expect(screen.getByText(/the claim cap of 4 plus one late-join allowance/)).toBeInTheDocument();
  });

  it("puts the welcome-back card first and extends with one action", () => {
    const queue = build(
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
    fireEvent.click(screen.getByRole("button", { name: "Extend by the outage length" }));
    expect(onDecision).toHaveBeenCalledWith(queue[0], "extend");
  });

  it("names the join window and offers the message beside Extend", () => {
    const from = 1_795_797_000;
    const to = 1_795_807_800;
    const queue = build(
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
    expect(outage.consequence).toContain("the bot tells each holder the new deadline");
    expect(outageWindowLine(from, to, "Europe/Stockholm")).toBe(
      "Outage window for /swap join: Fri 27 Nov · 17:30 to Fri 27 Nov · 20:30.",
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
      screen.getByText(/Outage window for \/swap join: Fri 27 Nov · 17:30 to Fri 27 Nov · 20:30\./),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Post in the announcement channel" }));
    expect(onSendRejoinNote).toHaveBeenCalledWith(outage);
    fireEvent.click(screen.getByRole("button", { name: "Extend 3 hours" }));
    expect(onDecision).toHaveBeenCalledWith(outage, "extend");
  });
});

describe("restore decisions", () => {
  // A participant's restore ask used to open a host decision no screen read.
  it("offers Restore and Decline on the person's ask", () => {
    const ask = decision({
      id: "restore:u1",
      kind: "Restore",
      title: "Mira asked to come back",
      detail: "Restore puts the person back in the event.",
      holderId: "u1",
      holderName: "Mira",
    });
    const onDecision = vi.fn();
    const handlers = { onDecision } as unknown as QueueHandlers;
    render(createElement(Queue, { items: build(mission([ask])), handlers, empty: null }));
    const card = screen.getByRole("region", { name: "Mira asked to come back" });
    fireEvent.click(within(card).getByRole("button", { name: "Restore Mira" }));
    expect(onDecision).toHaveBeenCalledWith(
      expect.objectContaining({ id: "restore:u1" }),
      "restore",
    );
    fireEvent.click(
      screen.getByRole("button", { name: /^(Open|Needs your decision): Mira asked to come back/ }),
    );
    fireEvent.click(
      within(screen.getByRole("region", { name: "Mira asked to come back" })).getByRole("button", {
        name: "Decline",
      }),
    );
    expect(onDecision).toHaveBeenCalledWith(
      expect.objectContaining({ id: "restore:u1" }),
      "decline",
    );
  });
});

describe("decision guard and focus", () => {
  it("applies one action once when the button is double-clicked", () => {
    const items = build(
      mission([
        decision({
          id: "extension",
          kind: "Extension",
          title: "Tove asks for 6 more hours",
          holderName: "Tove",
          requestedHours: 6,
        }),
      ]),
    );
    const onDecision = vi.fn();
    const handlers = { onDecision } as unknown as QueueHandlers;
    render(createElement(Queue, { items, handlers, empty: null }));
    const approve = screen.getByRole("button", { name: "Approve 6 hours" });
    fireEvent.click(approve);
    fireEvent.click(approve);
    expect(onDecision).toHaveBeenCalledTimes(1);
  });

  it("moves focus to the card when a waiting row opens", async () => {
    const items = build(
      mission([
        decision({ id: "first", kind: "Extension", title: "Tove asks", holderName: "Tove" }),
        decision({ id: "second", kind: "Expiry", title: "Noor missed", holderName: "Noor" }),
      ]),
    );
    const handlers = { onDecision: vi.fn() } as unknown as QueueHandlers;
    render(createElement(Queue, { items, handlers, empty: null }));
    const row = screen
      .getAllByRole("button")
      .find((button) => button.textContent?.includes("Tove asks"));
    expect(row).toBeDefined();
    fireEvent.click(row!);
    await waitFor(() => expect(screen.getByRole("heading", { name: "Tove asks" })).toHaveFocus());
  });
});
