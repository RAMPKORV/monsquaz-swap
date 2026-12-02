import { fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import {
  Queue,
  batchDismissable,
  buildQueue,
  type QueueHandlers,
  type QueueItem,
} from "./views/mission/Queue";
import { botState } from "./botState";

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

function expiry(
  id: string,
  name: string,
  strikes: number,
  canReoffer = true,
  holderId = `p-${name}`,
): QueueItem {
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
      holderStrikes: strikes,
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
    const items = [expiry("1", "Kwame", 1), expiry("2", "Noor", 1)];
    render(<Queue items={items} handlers={handlers()} empty={null} />);
    const list = screen.getByRole("region", { name: /Also waiting/ });
    expect(within(list).queryByRole("button", { name: "Open" })).toBeNull();
    // One row is open as the next call, so the list holds one unread row: the
    // heading carries the count and the row carries one dot.
    expect(within(list).getByRole("heading", { level: 3 })).toHaveTextContent(
      "Also waiting · 1 new",
    );
    expect(within(list).getAllByRole("button", { name: /Needs your decision:/ })).toHaveLength(1);
    fireEvent.click(within(list).getByRole("button", { name: "Open: Noor did not claim track T2" }));
    expect(
      screen.getByRole("region", { name: "Noor did not claim track T2" }),
    ).toBeInTheDocument();
  });

  // TODO(scenario): map "The Needs your decision badge opens its item" after approval.
  it("opens the item from the Needs your decision badge", () => {
    const items = [expiry("1", "Kwame", 1), expiry("2", "Noor", 1)];
    render(<Queue items={items} handlers={handlers()} empty={null} />);
    const list = screen.getByRole("region", { name: /Also waiting/ });
    const badge = within(list).getByRole("button", {
      name: "Needs your decision: Noor did not claim track T2",
    });
    // One small dot, not a pill and not a button fill.
    expect(badge).toHaveClass("queue-row__open");
    expect(badge).not.toHaveClass("button", "status-chip");
    fireEvent.click(badge);
    expect(
      screen.getByRole("region", { name: "Noor did not claim track T2" }),
    ).toBeInTheDocument();
  });

  // TODO(scenario): map "The badge leaves a row the host has opened" after approval.
  it("keeps the badge for unseen rows only", () => {
    const items = [expiry("1", "Kwame", 1), expiry("2", "Noor", 1)];
    render(<Queue items={items} handlers={handlers()} empty={null} />);
    // Open the second row, then move back to the first, so the second returns
    // to the list with its badge gone.
    fireEvent.click(
      screen.getByRole("button", { name: "Open: Noor did not claim track T2" }),
    );
    fireEvent.click(
      screen.getByRole("button", { name: "Open: Kwame did not claim track T1" }),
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

describe("expiry next step", () => {
  // scenario: The host decides an expired offer on the Next step card
  it("shows the three host choices with consequences and one close action", () => {
    const h = handlers();
    render(<Queue items={[expiry("1", "Kwame", 1)]} handlers={h} empty={null} />);
    const card = screen.getByRole("region", { name: "Kwame did not claim track T1" });
    for (const [name, consequence] of [
      ["Pause Kwame", "No offers until you resume them on Participants."],
      ["Pause Kwame 24 hours", /^Offers to Kwame start again on /],
      ["Offer again", "Kwame gets T1 again now."],
      ["Dismiss", "Dismiss this alert. The track stays in the queue."],
    ] as const) {
      expect(within(card).getByRole("button", { name })).toBeInTheDocument();
      expect(within(card).getByText(consequence)).toBeInTheDocument();
    }
    // When the host can re-offer, that is the one primary; otherwise none.
    expect(
      [...card.querySelectorAll(".button--primary")].map((button) =>
        button.textContent?.trim(),
      ),
    ).toEqual(["Offer again"]);
    // One dismiss action: Dismiss already closes the alert. No second Cancel,
    // and no "Decide later": that word is for a card that stays open (D-109).
    expect(within(card).queryByRole("button", { name: "Cancel" })).toBeNull();
    expect(within(card).queryByRole("button", { name: "Decide later" })).toBeNull();
    fireEvent.click(within(card).getByRole("button", { name: "Dismiss" }));
    expect(h.onDecision).toHaveBeenCalledTimes(1);
    expect(h.onDecision).toHaveBeenCalledWith(
      expect.objectContaining({ id: "1" }),
      "ignore",
    );
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  // scenario: The host decides an expired offer on the Next step card
  it("leaves out Offer again when the event does not let the host re-offer", () => {
    render(
      <Queue items={[expiry("1", "Kwame", 1, false)]} handlers={handlers()} empty={null} />,
    );
    expect(screen.queryByRole("button", { name: "Offer again" })).toBeNull();
    // Three choices, and Dismiss is the one close action.
    expect(screen.getAllByRole("button")).toHaveLength(3);
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  // scenario: The host dismisses all expired offers at once
  it("dismisses the listed expired offers once and says what stays", () => {
    const h = handlers();
    const items = [expiry("1", "Kwame", 1), expiry("2", "Noor", 1), expiry("3", "Aiko", 0)];
    render(<Queue items={items} handlers={h} empty={null} />);
    // The batch action sits in the list header, not among the four choices.
    const list = screen.getByRole("region", { name: /Also waiting/ });
    // Kwame is on the next-step card. Two waiting rows close, so the count is 2.
    const all = within(list).getByRole("button", { name: "Dismiss all 2 expired offers" });
    expect(all).toHaveClass("link-button");
    expect(
      document.getElementById(all.getAttribute("aria-describedby") ?? ""),
    ).toHaveTextContent(
      "Dismiss these alerts. The tracks stay in the queue. Each expired offer still counts for that person.",
    );
    const card = screen.getByRole("region", { name: "Kwame did not claim track T1" });
    // Four choices, no separate Cancel.
    expect(within(card).getAllByRole("button")).toHaveLength(4);
    fireEvent.click(all);
    expect(h.onDecision).toHaveBeenCalledTimes(2);
    for (const item of items.slice(1)) {
      expect(h.onDecision).toHaveBeenCalledWith(item, "ignore");
    }
    expect(h.onDecision).not.toHaveBeenCalledWith(items[0], "ignore");
  });

  // TODO(scenario): map "The dismiss count matches the rows it closes" after approval.
  it("counts only the waiting rows that the batch will close", () => {
    const items = [
      expiry("1", "Kwame", 1),
      expiry("2", "Noor", 2),
      expiry("3", "Aiko", 1),
      expiry("4", "Lena", 0),
      expiry("5", "Ivo", 1),
    ];
    render(<Queue items={items} handlers={handlers()} empty={null} />);
    const list = screen.getByRole("region", { name: /Also waiting/ });
    // Noor is a repeat offender and stays. Four rows wait, three can close.
    const all = within(list).getByRole("button", { name: "Dismiss all 3 expired offers" });
    const rows = within(list).getAllByRole("listitem");
    expect(rows).toHaveLength(4);
    expect(all).toBeInTheDocument();
    expect(within(list).getByText("Noor did not claim track T2")).toBeInTheDocument();
  });

  // scenario: Dismiss all leaves out a repeat offender
  it("leaves repeat offenders out of the batch", () => {
    const items = [
      expiry("1", "Kwame", 2),
      expiry("2", "Noor", 1),
      expiry("3", "Noor", 1, true, "p-Noor"),
      expiry("4", "Aiko", 1),
      expiry("5", "Lena", 0),
    ];
    expect(batchDismissable(items).map((item) => item.id)).toEqual(["4", "5"]);
  });

  it("offers no batch when fewer than two offers are safe to dismiss", () => {
    render(
      <Queue
        items={[expiry("1", "Kwame", 2), expiry("2", "Noor", 1)]}
        handlers={handlers()}
        empty={null}
      />,
    );
    expect(screen.queryByRole("button", { name: /^Dismiss all/ })).toBeNull();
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
    expect(
      within(card).getByText("A turn can be extended 2 times only."),
    ).toBeInTheDocument();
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

  // TODO(scenario): A card that stays open says Decide later (D-109, proposal pending approval)
  it("merges Keep waiting and Cancel into one Decide later on a deadline", () => {
    render(<Queue items={[deadline()]} handlers={handlers()} empty={null} />);
    const card = screen.getByRole("region", { name: "Tove's deadline passed" });
    expect(within(card).queryByRole("button", { name: "Keep waiting" })).toBeNull();
    expect(within(card).queryByRole("button", { name: "Cancel" })).toBeNull();
    // Dismiss is the word for an alert that closes. This card stays open.
    expect(within(card).queryByRole("button", { name: "Dismiss" })).toBeNull();
    const close = within(card).getByRole("button", { name: "Decide later" });
    expect(within(card).getByText(
      "The card goes back to the list. The deadline does not change.",
    )).toBeInTheDocument();
    fireEvent.click(close);
    expect(screen.queryByRole("heading", { name: "Tove's deadline passed" })).not.toBeInTheDocument();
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

describe("one primary per decision card", () => {
  function choices(card: HTMLElement): HTMLButtonElement[] {
    return Array.from(
      card.querySelectorAll<HTMLButtonElement>(".queue__choices button"),
    );
  }
  function primaries(card: HTMLElement): HTMLButtonElement[] {
    return choices(card).filter((button) =>
      button.classList.contains("button--primary"),
    );
  }

  it("gives an expiry one primary, one warning, and one way to do nothing", () => {
    render(
      <Queue items={[expiry("1", "Kwame", 1, true)]} handlers={handlers()} empty={null} />,
    );
    const card = screen.getByRole("region", {
      name: "Kwame did not claim track T1",
    });
    expect(primaries(card).map((button) => button.textContent)).toEqual([
      "Offer again",
    ]);
    // The warning is the reversible pause: the warn tone, not danger.
    expect(
      within(card).getByRole("button", { name: "Pause Kwame" }),
    ).toHaveClass("button--warn");
    // One do-nothing, at the bottom. "Cancel" never sits beside "Close".
    const last = choices(card)[choices(card).length - 1]!;
    expect(last).toHaveTextContent("Dismiss");
    expect(last).toHaveClass("button--quiet");
    expect(within(card).queryByRole("button", { name: "Cancel" })).toBeNull();
    expect(
      within(card).queryByRole("button", { name: "Keep waiting" }),
    ).toBeNull();
  });

  it("puts the primary on the safe choice when the track cannot be offered again", () => {
    render(
      <Queue
        items={[expiry("3", "Noor", 1, false)]}
        handlers={handlers()}
        empty={null}
      />,
    );
    const card = screen.getByRole("region", {
      name: "Noor did not claim track T3",
    });
    expect(primaries(card)).toHaveLength(1);
    expect(primaries(card)[0]!.textContent).toContain("Pause Noor 24 h");
    expect(within(card).queryByRole("button", { name: "Offer again" })).toBeNull();
  });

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
      expiry("4", "Sofia", 1, true),
    ];
    for (const item of items) {
      const { unmount } = render(
        <Queue items={[item]} handlers={handlers()} empty={null} />,
      );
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
    expect(
      screen.queryByRole("button", { name: "Appoint a fill-in" }),
    ).toBeNull();
    fireEvent.click(
      screen.getByRole("button", { name: "Pass the track unchanged" }),
    );
    expect(h.onPassFillIn).toHaveBeenCalledWith(items[0]);
    expect(h.onAppointFillIn).not.toHaveBeenCalled();
  });

  // TODO(scenario): A passed turn leaves the queue (proposal pending approval)
  it("hides the gap card after the host passes the turn unchanged", () => {
    const items = build(mission([{ round: 2, trackCode: "T1" }]));
    expect(items.filter((item) => item.trackCode === "T1")).toHaveLength(0);
    expect(items.filter((item) => item.trackCode === "T2")).toHaveLength(1);
  });
});
