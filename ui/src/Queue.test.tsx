import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import {
  Queue,
  batchDismissable,
  buildQueue,
  type QueueHandlers,
  type QueueItem,
} from "./views/mission/Queue";
import { botState } from "./botState";
import { TrackNamesContext } from "./trackNames";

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

function build(
  mission: Parameters<typeof buildQueue>[0],
  bot: Parameters<typeof buildQueue>[1] = botOk,
) {
  return buildQueue(mission, bot);
}

function expiry(id: string, name: string, canReoffer = false, holderId = `p-${name}`): QueueItem {
  return {
    id,
    kind: "Expiry",
    title: `${name} did not claim track T${id}`,
    summary: `${name} did not claim track T${id}`,
    consequence: "Choose what happens next.",
    at: 0,
    trackCode: `T${id}`,
    decision: {
      id,
      kind: "Expiry",
      title: "",
      detail: "",
      due: "",
      actionLabel: "Review",
      trackCode: `T${id}`,
      canReoffer,
      holderName: name,
      holderId,
    },
  };
}

function handlers(): QueueHandlers {
  return {
    onDecision: vi.fn(),
    onMarkMissed: vi.fn(),
    onAppointFillIn: vi.fn(),
    onPassFillIn: vi.fn(),
    onLateSeed: vi.fn(),
    onOpenSettings: vi.fn(),
    onOpenPlanner: vi.fn(),
    onReviewSeeds: vi.fn(),
  };
}

describe("queue rows", () => {
  // A row says its state as a badge; its summary opens it.
  it("shows a Needs your decision badge, not an Open button", () => {
    const items = [expiry("1", "Kwame"), expiry("2", "Noor")];
    render(<Queue items={items} handlers={handlers()} empty={null} />);
    const list = screen.getByRole("region", { name: /Also waiting/ });
    expect(within(list).queryByRole("button", { name: "Open" })).toBeNull();
    // One row is open as the next call, so the list holds one unread row: the
    // heading carries the count and the row carries one dot.
    expect(within(list).getByRole("heading", { level: 3 })).toHaveTextContent(
      "Also waiting · 1 new",
    );
    expect(within(list).getAllByRole("button", { name: /Needs your decision:/ })).toHaveLength(1);
    fireEvent.click(
      within(list).getByRole("button", {
        name: "Needs your decision: Noor did not claim track T2",
      }),
    );
    expect(screen.getByRole("region", { name: "Noor did not claim track T2" })).toBeInTheDocument();
  });

  // TODO(scenario): map "The Needs your decision badge opens its item" after approval.
  it("opens the item from the Needs your decision row", () => {
    const items = [expiry("1", "Kwame"), expiry("2", "Noor")];
    render(<Queue items={items} handlers={handlers()} empty={null} />);
    const list = screen.getByRole("region", { name: /Also waiting/ });
    // One control per row: the summary carries the state in its name, and the
    // dot beside it is a mark, not a second button.
    const row = within(list).getByRole("button", {
      name: "Needs your decision: Noor did not claim track T2",
    });
    expect(row).toHaveClass("queue-row__summary");
    expect(within(list).queryByRole("button", { name: /^Needs your decision:/ })).toBe(row);
    fireEvent.click(row);
    expect(screen.getByRole("region", { name: "Noor did not claim track T2" })).toBeInTheDocument();
  });

  // TODO(scenario): map "The badge leaves a row the host has opened" after approval.
  it("keeps the badge for unseen rows only", () => {
    const items = [expiry("1", "Kwame"), expiry("2", "Noor")];
    render(<Queue items={items} handlers={handlers()} empty={null} />);
    // Open the second row, then move back to the first, so the second returns
    // to the list with its badge gone.
    fireEvent.click(
      screen.getByRole("button", {
        name: "Needs your decision: Noor did not claim track T2",
      }),
    );
    fireEvent.click(
      screen.getByRole("button", {
        name: "Needs your decision: Kwame did not claim track T1",
      }),
    );
    const list = screen.getByRole("region", { name: /Also waiting/ });
    expect(
      within(list).queryByRole("button", {
        name: "Needs your decision: Noor did not claim track T2",
      }),
    ).toBeNull();
    expect(
      within(list).getByRole("button", {
        name: /Noor did not claim track T2/,
      }),
    ).toBeInTheDocument();
  });
});

describe("an old expiry card (D-117)", () => {
  // scenario: An old expiry card only closes
  it("offers only Dismiss and says that an expiry lowers fill-in priority", () => {
    const h = handlers();
    render(<Queue items={[expiry("1", "Kwame")]} handlers={h} empty={null} />);
    const card = screen.getByRole("region", { name: "Kwame did not claim track T1" });
    for (const gone of [
      "Pause Kwame",
      "Pause Kwame 24 hours",
      "Offer again",
      "Cancel",
      "Decide later",
    ]) {
      expect(within(card).queryByRole("button", { name: gone })).toBeNull();
    }
    expect(within(card).getByText(/only lowers the person's fill-in priority/)).toBeInTheDocument();
    fireEvent.click(within(card).getByRole("button", { name: "Dismiss" }));
    expect(h.onDecision).toHaveBeenCalledWith(expect.objectContaining({ id: "1" }), "ignore");
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  // scenario: The host dismisses all expired offers at once
  it("dismisses every listed old expiry once, with no repeat-offender rule", () => {
    const h = handlers();
    const items = [expiry("1", "Kwame"), expiry("2", "Noor"), expiry("3", "Noor", false, "p-Noor")];
    expect(batchDismissable(items).map((item) => item.id)).toEqual(["1", "2", "3"]);
    render(<Queue items={items} handlers={h} empty={null} />);
    const list = screen.getByRole("region", { name: /Also waiting/ });
    fireEvent.click(within(list).getByRole("button", { name: "Dismiss all 2 expired offers" }));
    for (const item of items.slice(1)) {
      expect(h.onDecision).toHaveBeenCalledWith(item, "ignore");
    }
    expect(h.onDecision).not.toHaveBeenCalledWith(items[0], "ignore");
  });
});

describe("the bot card names its own control", () => {
  function mission(): Parameters<typeof buildQueue>[0] {
    return {
      event: {
        mode: "Classic",
        phase: "seed-round",
        round: 1,
        roundDeadlineAt: null,
      },
      bot: { lock: null, status: "Offline", detail: "" },
      decisions: [],
      lateSeeds: [],
      rounds: [],
    } as unknown as Parameters<typeof buildQueue>[0];
  }

  it("offers Open connection settings for a rejected key and never a retry", () => {
    const rejected = botState({
      configured: true,
      restored: false,
      writer: { state: "own", heartbeatAt: 1, lostLockAt: null },
      gateway: {
        state: "failed",
        attempt: 3,
        lastError: "Discord rejected the bot key",
        connectedAt: null,
        handlerErrors: 0,
      },
    });
    const items = build(mission(), rejected);
    expect(items[0]!.kind).toBe("Bot");
    expect(items[0]!.consequence).toContain("Open connection settings");
    expect(items[0]!.consequence).not.toMatch(/Check again|Reconnect bot|Retry/);

    render(<Queue items={items} handlers={handlers()} empty={null} />);
    const card = screen.getByRole("region", { name: "Discord rejected the bot key" });
    expect(
      within(card).getByRole("button", { name: "Open connection settings" }),
    ).toBeInTheDocument();
    expect(within(card).getByText(/add a new bot key/)).toBeInTheDocument();
  });

  it("keeps the Extend button and says why it is off at the limit", () => {
    const base = mission();
    const items = build({
      ...base,
      decisions: [
        {
          id: "deadline",
          kind: "Deadline",
          title: "Tove's deadline passed",
          detail: "",
          due: "",
          actionLabel: "Review",
          holderName: "Tove",
          holderId: "p-tove",
          extensionsUsed: 2,
        },
      ] as typeof base.decisions,
    });
    render(<Queue items={items} handlers={handlers()} empty={null} />);
    const card = screen.getByRole("region", { name: "Tove's deadline passed" });
    expect(within(card).getByRole("button", { name: "Extend 6 hours" })).toBeDisabled();
    expect(within(card).getByText("A turn can be extended 2 times only.")).toBeInTheDocument();
    expect(within(card).queryByRole("button", { name: "Extension limit reached" })).toBeNull();
  });
});

describe("one close action", () => {
  function deadline(): QueueItem {
    return {
      id: "deadline",
      kind: "Deadline",
      title: "Tove's deadline passed",
      summary: "Tove's deadline passed",
      consequence: "",
      at: 0,
      decision: {
        id: "deadline",
        kind: "Deadline",
        title: "",
        detail: "",
        due: "",
        actionLabel: "Review",
        trackCode: "T1",
        roundNo: 2,
        holderName: "Tove",
        holderId: "p-tove",
      },
    };
  }

  // D-117: the card has no "Decide later". Leaving it open is the same as
  // waiting, and the list stays one click away.
  it("offers no Decide later, Keep waiting, or Cancel on a deadline", () => {
    render(<Queue items={[deadline()]} handlers={handlers()} empty={null} />);
    const card = screen.getByRole("region", { name: "Tove's deadline passed" });
    for (const name of ["Decide later", "Keep waiting", "Cancel", "Dismiss"]) {
      expect(within(card).queryByRole("button", { name })).toBeNull();
    }
  });
});

describe("one card per turn", () => {
  function mission(decisions: QueueItem["decision"][]): Parameters<typeof buildQueue>[0] {
    return {
      event: {
        mode: "Classic",
        phase: "exchange-round",
        round: 2,
        roundDeadlineAt: 0,
      },
      bot: { lock: null, status: "Online", detail: "" },
      decisions: decisions ?? [],
      lateSeeds: [],
      rounds: [
        {
          round: 2,
          kind: "exchange",
          state: "current",
          deadlineAt: 0,
          cells: ["gap"],
          trackCodes: ["T1"],
        },
      ],
    } as unknown as Parameters<typeof buildQueue>[0];
  }

  it("keeps one card for a deadline and the gap it leaves", () => {
    const deadline = {
      id: "host-a:overdue:1",
      kind: "Deadline",
      title: "Kwame missed the deadline for track T1",
      detail: "",
      due: "",
      actionLabel: "Review",
      trackCode: "T1",
      roundNo: 2,
      holderName: "Kwame",
    } as QueueItem["decision"];
    const items = build(mission([deadline]));
    expect(items.filter((item) => item.trackCode === "T1")).toHaveLength(1);
    expect(items[0]!.kind).toBe("Deadline");
  });

  it("keeps one fill-in card when the engine also has a fill-in decision", () => {
    const decision = {
      id: "host-a:fill_in:1",
      kind: "Fill-in",
      title: "Track T1 needs a fill-in",
      detail: "",
      due: "",
      actionLabel: "Review",
      trackCode: "T1",
      roundNo: 2,
    } as QueueItem["decision"];
    const items = build(mission([decision]));
    expect(items.filter((item) => item.trackCode === "T1")).toHaveLength(1);
    expect(items[0]!.kind).toBe("Fill-in");
  });

  it("opens the fill-in launcher from the fill-in card", () => {
    const h = handlers();
    const decision = {
      id: "host-a:fill_in:1",
      kind: "Fill-in",
      title: "Track T1 needs a fill-in",
      detail: "",
      due: "",
      actionLabel: "Review",
      trackCode: "T1",
      roundNo: 2,
    } as QueueItem["decision"];
    const items = build(mission([decision]));
    render(<Queue items={items} handlers={h} empty={null} />);
    fireEvent.click(screen.getByRole("button", { name: "Appoint a fill-in" }));
    expect(h.onAppointFillIn).toHaveBeenCalledWith(items[0]);
  });
});

describe("a paused event holds manual fill-ins (D-125)", () => {
  function mission(): Parameters<typeof buildQueue>[0] {
    return {
      event: {
        mode: "Classic",
        phase: "exchange-round",
        stage: "Paused",
        round: 2,
        roundDeadlineAt: 0,
      },
      bot: { lock: null, status: "Online", detail: "" },
      decisions: [],
      lateSeeds: [],
      rounds: [
        {
          round: 2,
          kind: "exchange",
          state: "current",
          deadlineAt: 0,
          cells: ["gap"],
          trackCodes: ["T1"],
        },
      ],
      unresolved: [{ trackCode: "T1", roundNo: 2, passOnly: false }],
    } as unknown as Parameters<typeof buildQueue>[0];
  }

  it("keeps a late seed in the index while the event is paused", () => {
    const pausedMission = {
      ...mission(),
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
            claimCap: null,
            lateJoinerQuota: null,
            trackMinEditors: null,
          },
        },
      ],
    } as unknown as Parameters<typeof buildQueue>[0];
    const items = build(pausedMission);
    expect(items.some((item) => item.kind === "Late seed")).toBe(true);
  });

  it("shows no Appoint a fill-in while the event is paused", () => {
    const items = build(mission());
    const h = handlers();
    render(<Queue items={items} handlers={h} empty={null} paused />);
    expect(screen.queryByRole("button", { name: "Appoint a fill-in" })).toBeNull();
    expect(
      screen.getByText(
        /A pause stops every offer\. Resume the event from the banner above to choose someone/,
      ),
    ).toBeInTheDocument();
  });
});

describe("Hide names on the pack review (D-124, D-125)", () => {
  it("uses a count for the summary and keeps each row distinct", () => {
    const mission = {
      event: {
        mode: "Classic",
        phase: "exchange-round",
        round: 2,
        roundDeadlineAt: 0,
        seedRoundOpen: false,
      },
      bot: { lock: null, status: "Online", detail: "" },
      decisions: [],
      lateSeeds: [],
      rounds: [],
      seedReviews: [
        {
          trackCode: "SP6SB8",
          displayName: "Hana",
          reasons: ["It adds an instrument."],
          fix: "Ask for a file that uses only the pack, or keep it.",
          flaggedAt: 0,
          resendBlockedReason: "Round 1 is closed. Reopen Round 1 before you ask for a new seed.",
        },
        {
          trackCode: "SV76T6",
          displayName: "Tove",
          reasons: ["It changes a sample level."],
          fix: "Ask for the unedited sample, or keep it.",
          flaggedAt: 0,
          resendBlockedReason: "Round 1 is closed. Reopen Round 1 before you ask for a new seed.",
        },
      ],
    } as unknown as Parameters<typeof buildQueue>[0];
    const items = buildQueue(mission, botOk, {
      names: { owners: {}, hidden: true },
    });
    const pack = items.find((item) => item.kind === "Pack review")!;
    expect(pack.summary).toBe("2 people");
    expect(pack.resendBlockedReason).toBe(
      "Round 1 is closed. Reopen Round 1 before you ask for a new seed.",
    );
    render(
      <TrackNamesContext.Provider value={{ owners: {}, hidden: true }}>
        <Queue items={items} handlers={handlers()} empty={null} />
      </TrackNamesContext.Provider>,
    );
    const card = screen.getByRole("region", {
      name: "2 seeds differ from the starter pack",
    });
    expect(within(card).getByText(/the first person/)).toBeInTheDocument();
    expect(within(card).getByText(/the second person/)).toBeInTheDocument();
    expect(within(card).getAllByRole("button", { name: "Ask for a new file" })[0]).toBeDisabled();
  });
});

describe("one primary per decision card", () => {
  function choices(card: HTMLElement): HTMLButtonElement[] {
    return Array.from(card.querySelectorAll<HTMLButtonElement>(".queue__choices button"));
  }
  function primaries(card: HTMLElement): HTMLButtonElement[] {
    return choices(card).filter((button) => button.classList.contains("button--primary"));
  }

  it("never shows two primaries on a decision card", () => {
    const items: QueueItem[] = [
      {
        id: "deadline",
        kind: "Deadline",
        title: "A deadline",
        summary: "A deadline",
        consequence: "",
        at: 0,
        decision: {
          id: "deadline",
          kind: "Deadline",
          title: "",
          detail: "",
          due: "",
          actionLabel: "Review",
          trackCode: "T9",
          roundNo: 2,
          holderName: "Tove",
          holderId: "p-tove",
        },
      },
      {
        id: "extension",
        kind: "Extension",
        title: "An extension",
        summary: "An extension",
        consequence: "",
        at: 0,
        decision: {
          id: "extension",
          kind: "Extension",
          title: "",
          detail: "",
          due: "",
          actionLabel: "Review",
          trackCode: "T8",
          roundNo: 2,
          holderName: "Priya",
          requestedHours: 6,
        },
      },
      expiry("4", "Sofia"),
    ];
    for (const item of items) {
      const { unmount } = render(<Queue items={[item]} handlers={handlers()} empty={null} />);
      const card = screen.getByRole("region", { name: item.title });
      expect(primaries(card).length).toBeLessThanOrEqual(1);
      unmount();
    }
  });
});

describe("pass-only fill-in card", () => {
  function mission(passedTurns: { round: number; trackCode: string }[] = []) {
    return {
      event: {
        mode: "Classic",
        phase: "exchange-round",
        round: 2,
        roundDeadlineAt: 0,
      },
      bot: { lock: null, status: "Online", detail: "" },
      decisions: [],
      lateSeeds: [],
      rounds: [
        {
          round: 2,
          kind: "exchange",
          state: "current",
          deadlineAt: 0,
          cells: ["gap", "gap"],
          trackCodes: ["T1", "T2"],
        },
      ],
      passedTurns,
      unresolved: [
        { trackCode: "T1", roundNo: 2, passOnly: true },
        { trackCode: "T2", roundNo: 2, passOnly: false },
      ],
    } as unknown as Parameters<typeof buildQueue>[0];
  }

  // TODO(scenario): No fill-in candidate exists, so the card offers the pass (proposal pending approval)
  it("offers the pass instead of an appointment that cannot succeed", () => {
    const h = handlers();
    const decision = {
      id: "host-a:fill_in:1",
      kind: "Fill-in",
      title: "Track T1 needs a fill-in",
      detail: "",
      due: "",
      actionLabel: "Review",
      trackCode: "T1",
      roundNo: 2,
      passOnly: true,
    } as QueueItem["decision"];
    const items = build(mission());
    items[0] = { ...items[0]!, decision };
    render(<Queue items={items} handlers={h} empty={null} />);
    expect(screen.queryByRole("button", { name: "Appoint a fill-in" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Pass the track unchanged" }));
    expect(h.onPassFillIn).toHaveBeenCalledWith(items[0]);
    expect(h.onAppointFillIn).not.toHaveBeenCalled();
  });

  // TODO(scenario): map "Hidden names keep each fill-in card distinct" after approval.
  it("numbers two masked fill-in cards so each one is distinct", () => {
    const items = buildQueue(mission(), botOk, {
      names: { owners: {}, hidden: true },
    });
    const fillIns = items.filter((item) => item.kind === "Fill-in");
    expect(fillIns).toHaveLength(2);
    expect(fillIns[0]!.title).toContain("(1 of 2)");
    expect(fillIns[1]!.title).toContain("(2 of 2)");
    expect(new Set(fillIns.map((item) => item.summary)).size).toBe(2);
  });

  // TODO(scenario): A passed turn leaves the queue (proposal pending approval)
  it("hides the gap card after the host passes the turn unchanged", () => {
    const items = build(mission([{ round: 2, trackCode: "T1" }]));
    expect(items.filter((item) => item.trackCode === "T1")).toHaveLength(0);
    expect(items.filter((item) => item.trackCode === "T2")).toHaveLength(1);
  });
});

describe("the pack review guard", () => {
  it("sends one request when Ask for a new file is pressed twice", async () => {
    const packMission = {
      event: {
        mode: "Classic",
        phase: "exchange-round",
        round: 2,
        roundDeadlineAt: 0,
        seedRoundOpen: false,
      },
      bot: { lock: null, status: "Online", detail: "" },
      decisions: [],
      lateSeeds: [],
      rounds: [],
      seedReviews: [
        {
          trackCode: "SP6SB8",
          displayName: "Hana",
          reasons: ["It adds an instrument."],
          fix: "Ask for a file that uses only the pack, or keep it.",
          flaggedAt: 0,
          resendBlockedReason: null,
        },
      ],
    } as unknown as Parameters<typeof buildQueue>[0];
    const items = buildQueue(packMission, botOk);
    let finish: () => void = () => undefined;
    const pending = new Promise<void>((resolve) => {
      finish = resolve;
    });
    // The guard reads the returned promise, but the handler type is void.
    const onSeedReview = vi.fn((() => pending) as unknown as QueueHandlers["onSeedReview"]);
    render(
      <TrackNamesContext.Provider value={{ owners: {}, hidden: false }}>
        <Queue items={items} handlers={{ ...handlers(), onSeedReview }} empty={null} />
      </TrackNamesContext.Provider>,
    );
    const ask = await screen.findByRole("button", { name: "Ask for a new file" });
    fireEvent.click(ask);
    fireEvent.click(ask);
    expect(onSeedReview).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("button", { name: "Keep" }));
    expect(onSeedReview).toHaveBeenCalledTimes(1);
    await act(async () => finish());
  });
});
