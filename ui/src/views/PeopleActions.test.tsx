import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { EventSummary, PeopleData, PersonRow } from "../types";
import { PeopleView } from "./People";
import { linkAccounts, removeParticipant, unlinkAccounts } from "../data/client";

vi.mock("../data/client", async (importOriginal) => {
  const original = await importOriginal<typeof import("../data/client")>();
  return {
    ...original,
    removeParticipant: vi.fn().mockResolvedValue(people()),
    linkAccounts: vi.fn().mockResolvedValue(people()),
    unlinkAccounts: vi.fn().mockResolvedValue(people()),
  };
});

function row(over: Partial<PersonRow>): PersonRow {
  return {
    id: "100",
    displayName: "Noor",
    role: "Participant",
    status: "Ready",
    seedTrack: "SUENNZ",
    timezone: "Europe/Stockholm",
    maxHandoffs: 3,
    handoffsUsed: 1,
    joinedAt: 1_800_000_000,
    deliveryRisk: false,
    away: [],
    expiryStrikes: 0,
    cooldownUntil: null,
    holding: null,
    nudge: { allowed: false, reason: "No turn is due now.", lastAt: null },
    ...over,
  } as PersonRow;
}

function event(): EventSummary {
  return {
    id: "evt",
    name: "Mid-event",
    mode: "Classic",
    stage: "Active",
    participants: 3,
    seeded: 3,
    fillIns: 0,
    tracks: 8,
    round: 2,
    exchangeRounds: 3,
    totalRounds: 4,
    rounds: 4,
    exchangeCap: null,
    roundDeadlineAt: null,
    phase: "exchange-round",
    nextRound: 3,
    seedRoundOpen: false,
    seedDeadlineAt: null,
    lateSeedCount: 0,
    packId: null,
    packType: "None",
    packNeeded: false,
    rotation: "Participants",
    openSchedule: false,
    handoffPolicy: "Strict",
    fillInFlow: "host_appoints",
    fillInWindowHours: 24,
    fillInClaimWindowHours: 6,
    revealEstimateAt: null,
  } as EventSummary;
}

function people(): PeopleData {
  return {
    event: event(),
    rows: [
      row({}),
      row({ id: "200", displayName: "Priya", seedTrack: "PRIYA1" }),
      row({ id: "300", displayName: "Kai", seedTrack: "KAI333" }),
    ],
  };
}

function renderPeople(data: PeopleData = people()) {
  return render(
    <PeopleView
      data={data}
      onAction={vi.fn()}
      onSetPaused={vi.fn()}
      onAddAvailability={vi.fn()}
      onRemoveAvailability={vi.fn()}
      timezone="Europe/Stockholm"
    />,
  );
}

async function openMenu(name: string) {
  fireEvent.click(screen.getByRole("button", { name: `Actions for ${name}` }));
  return screen.getByRole("menu");
}

beforeEach(() => {
  vi.mocked(removeParticipant).mockClear();
  vi.mocked(linkAccounts).mockClear();
  vi.mocked(unlinkAccounts).mockClear();
  window.history.pushState({}, "", "/");
});

// TODO(scenario): map "The host uses a participant menu from the keyboard" after approval.
describe("row menu keyboard order", () => {
  it("skips a disabled item and wraps to the last item", async () => {
    renderPeople();
    const menu = await openMenu("Noor");
    const enabled = within(menu)
      .getAllByRole("menuitem")
      .filter((item) => !item.hasAttribute("disabled"));
    const file = within(menu).getByRole("menuitem", { name: /Add their file/ });
    expect(file).toBeDisabled();
    expect(document.activeElement).toBe(enabled[0]);
    expect(document.activeElement).not.toBe(file);

    fireEvent.keyDown(enabled[0]!, { key: "ArrowUp" });
    expect(document.activeElement).toHaveTextContent("Ban…");
  });

  it("puts Remove and Ban last, after a divider, in the danger tone", async () => {
    renderPeople();
    const menu = await openMenu("Noor");
    const items = within(menu).getAllByRole("menuitem");
    const labels = items.map((item) => item.textContent?.trim() ?? "");
    expect(labels.slice(-2)).toEqual(["Remove from the event…", "Ban…"]);
    for (const item of items.slice(-2)) {
      expect(item).toHaveClass("row-menu__danger");
    }
    for (const item of items.slice(0, -2)) {
      expect(item).not.toHaveClass("row-menu__danger");
    }
    const separator = within(menu).getByRole("separator");
    expect(separator.nextElementSibling).toBe(items[items.length - 2]);
  });

  it("leaves focus on an outside control when the pointer closes the menu", async () => {
    renderPeople();
    const menu = await openMenu("Noor");
    const search = screen.getByRole("textbox", { name: "Search participants" });
    search.focus();
    fireEvent.pointerDown(search);
    await waitFor(() => expect(menu).not.toBeInTheDocument());
    expect(search).toHaveFocus();
  });
});

describe("row menu placement", () => {
  const height = 300;
  let triggerTop = 0;
  let restore: (() => void) | null = null;

  beforeEach(() => {
    const rect = HTMLElement.prototype.getBoundingClientRect;
    const offset = Object.getOwnPropertyDescriptor(HTMLElement.prototype, "offsetHeight");
    HTMLElement.prototype.getBoundingClientRect = function (this: HTMLElement) {
      if (this.classList.contains("row-menu__trigger")) {
        const scroller = this.closest<HTMLElement>(".content");
        const top = triggerTop - (scroller?.scrollTop ?? 0);
        return { top, bottom: top + 32, left: 1200, right: 1232, width: 32, height: 32 } as DOMRect;
      }
      return rect.call(this);
    };
    Object.defineProperty(HTMLElement.prototype, "offsetHeight", {
      configurable: true,
      get() {
        return (this as HTMLElement).classList.contains("row-menu__panel") ? height : 0;
      },
    });
    window.innerHeight = 800;
    restore = () => {
      HTMLElement.prototype.getBoundingClientRect = rect;
      if (offset) Object.defineProperty(HTMLElement.prototype, "offsetHeight", offset);
    };
  });

  afterEach(() => restore?.());

  function panelTop() {
    return parseFloat(screen.getByRole("menu").style.top);
  }

  it("opens downward when the menu fits below the trigger", async () => {
    triggerTop = 200;
    renderPeople();
    await openMenu("Noor");
    expect(panelTop()).toBe(236);
  });

  it("scrolls the content to open downward when the content can scroll", async () => {
    triggerTop = 560;
    const content = document.createElement("div");
    content.className = "content";
    document.body.appendChild(content);
    Object.defineProperty(content, "scrollHeight", { configurable: true, value: 2000 });
    Object.defineProperty(content, "clientHeight", { configurable: true, value: 750 });
    render(
      <PeopleView
        data={people()}
        onAction={vi.fn()}
        onSetPaused={vi.fn()}
        onAddAvailability={vi.fn()}
        onRemoveAvailability={vi.fn()}
        timezone="Europe/Stockholm"
      />,
      { container: content },
    );
    fireEvent.click(screen.getAllByRole("button", { name: "Actions for Noor" })[0]!);
    // 560 + 32 + 4 + 300 ends 104 px past 792: the content scrolls 104 + 8 px.
    expect(content.scrollTop).toBe(112);
    expect(panelTop()).toBe(560 - 112 + 32 + 4);
    content.remove();
  });

  it("opens upward only when there is no room below and no scroll left", async () => {
    triggerTop = 560;
    renderPeople();
    await openMenu("Noor");
    expect(panelTop()).toBe(560 - 300 - 4);
  });
});

// TODO(scenario): map "The host removes a participant" after approval.
// MSW-116: the host removes a person without consent, and the dialog says what
// happens to the open turn, the seed, the credits, and the reason.
describe("remove from the event", () => {
  it("names the consequence and the reason, then runs the audited command", async () => {
    renderPeople();
    const menu = await openMenu("Noor");
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Remove from the event…" }));

    const dialog = screen.getByRole("dialog", { name: /Remove Noor from the event/ });
    // Noor holds no turn, so the dialog never claims one is revoked.
    expect(dialog).toHaveTextContent("They hold no turn now, so no track changes.");
    expect(dialog).toHaveTextContent("seed and their past credits stay");
    expect(dialog).toHaveTextContent("sends one message");

    const confirm = within(dialog).getByRole("button", { name: "Remove Noor" });
    expect(confirm).toBeDisabled();
    expect(dialog).toHaveTextContent("Choose a reason first.");

    fireEvent.change(within(dialog).getByLabelText("Reason"), {
      target: { value: "inactive" },
    });
    expect(confirm).toBeEnabled();
    fireEvent.click(confirm);

    await waitFor(() => expect(removeParticipant).toHaveBeenCalledWith("100", "inactive"));
  });

  it("offers every short reason the engine accepts", async () => {
    renderPeople();
    const menu = await openMenu("Noor");
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Remove from the event…" }));
    const select = screen.getByLabelText("Reason");
    expect(
      within(select)
        .getAllByRole("option")
        .map((option) => option.textContent),
    ).toEqual([
      "Choose a reason",
      "They did not take part",
      "They asked to stop",
      "Their conduct broke the event rules",
      "Another reason",
    ]);
  });
});

// TODO(scenario): map "The host links two accounts of one person" after approval.
// MSW-116: the link merges the seen set and the own-track set, and it is
// reversible. The host picks both accounts from the roster and types no id.
describe("link another account", () => {
  it("picks a roster account, states the shared sets, and links the pair", async () => {
    renderPeople();
    const menu = await openMenu("Noor");
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Link another account…" }));

    const dialog = screen.getByRole("dialog", { name: /Link another account to Noor/ });
    expect(dialog).toHaveTextContent("share seen tracks and own-track exclusions");
    expect(dialog).toHaveTextContent("You can unlink them at any time.");
    const picker = within(dialog).getByLabelText("Other account");
    expect(within(picker).queryByText("Noor")).not.toBeInTheDocument();

    fireEvent.change(picker, { target: { value: "200" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Link Priya" }));
    await waitFor(() => expect(linkAccounts).toHaveBeenCalledWith("100", "200"));
  });

  it("offers Unlink with the linked name and runs the command", async () => {
    renderPeople({
      event: event(),
      rows: [row({ linkedName: "Priya" }), row({ id: "200", displayName: "Priya" })],
    });
    expect(screen.getByText("Linked to Priya (same person)")).toBeInTheDocument();
    const menu = await openMenu("Noor");
    fireEvent.click(within(menu).getByRole("menuitem", { name: "Unlink Priya" }));
    const confirm = await screen.findByRole("dialog", { name: /Unlink Priya/ });
    fireEvent.click(within(confirm).getByRole("button", { name: "Unlink" }));
    await waitFor(() => expect(unlinkAccounts).toHaveBeenCalledWith("100"));
  });
});
