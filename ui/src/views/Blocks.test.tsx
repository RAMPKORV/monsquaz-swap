// D-110: ban, block in advance, unblock, and the blocked row.
import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { BlockEntry, EventSummary, PeopleData, PersonRow } from "../types";
import { PeopleView } from "./People";
import { BlockedPeopleCard } from "./Blocks";
import {
  blockPerson,
  listBlocks,
  loadPeople,
  resolveBotMember,
  searchBotMembers,
  unblockPerson,
} from "../data/client";

vi.mock("../data/client", async (importOriginal) => {
  const original = await importOriginal<typeof import("../data/client")>();
  return {
    ...original,
    blockPerson: vi.fn(),
    unblockPerson: vi.fn(),
    listBlocks: vi.fn(),
    searchBotMembers: vi.fn(),
    resolveBotMember: vi.fn(),
    loadPeople: vi.fn(),
  };
});

function row(over: Partial<PersonRow>): PersonRow {
  return {
    id: "284019376512385024",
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

function people(rows: PersonRow[] = [row({})]): PeopleData {
  return {
    event: { id: "evt", name: "Winter Swap", mode: "Classic", stage: "Active" } as EventSummary,
    rows,
  };
}

/** R14: after the reveal the block changes no removal and no credits. */
function revealedPeople(rows: PersonRow[] = [row({})]): PeopleData {
  const data = people(rows);
  return {
    ...data,
    event: { ...data.event!, stage: "Reveal", phase: "revealed" } as EventSummary,
  };
}

function entry(over: Partial<BlockEntry>): BlockEntry {
  return {
    userId: "391204857720193024",
    displayName: "nightjar",
    eventId: null,
    eventName: null,
    note: "",
    createdAt: 1_800_000_000,
    ...over,
  };
}

function renderPeople(data: PeopleData, onOpenSettings?: () => void) {
  return render(
    <PeopleView
      data={data}
      onAction={vi.fn()}
      onSetPaused={vi.fn()}
      onAddAvailability={vi.fn()}
      onRemoveAvailability={vi.fn()}
      onOpenSettings={onOpenSettings}
      timezone="Europe/Stockholm"
    />,
  );
}

beforeEach(() => {
  vi.mocked(blockPerson).mockReset();
  vi.mocked(unblockPerson).mockReset();
  vi.mocked(listBlocks).mockReset().mockResolvedValue({ entries: [] });
  vi.mocked(searchBotMembers).mockReset().mockResolvedValue({ members: [], truncated: false });
  vi.mocked(resolveBotMember).mockReset();
  vi.mocked(loadPeople).mockReset().mockResolvedValue(people());
  window.history.pushState({}, "", "/");
});

describe("block from the Participants row (D-110)", () => {
  // scenario: The host bans a participant during the event
  it("states the scope and the credit before the click and sends them", async () => {
    vi.mocked(blockPerson).mockResolvedValue({ entries: [] });
    vi.mocked(loadPeople).mockResolvedValue(people([row({ status: "Removed", blocked: true })]));
    renderPeople(people());
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    fireEvent.click(within(screen.getByRole("menu")).getByRole("menuitem", { name: /Block…/ }));

    // R1 #10: one word, Block, in the menu, the title, and the button.
    const dialog = screen.getByRole("dialog", { name: "Block Noor" });
    expect(within(dialog).getByText("Noor cannot join this event again.")).toBeInTheDocument();
    expect(within(dialog).getByText("Linked accounts are blocked too.")).toBeInTheDocument();
    // D-115: the credit has no default. Block waits for the host's pick.
    expect(within(dialog).getByRole("radio", { name: /Keep their name/ })).not.toBeChecked();
    expect(within(dialog).getByRole("radio", { name: /Removed participant/ })).not.toBeChecked();
    expect(within(dialog).getByRole("button", { name: "Block Noor" })).toBeDisabled();

    fireEvent.click(within(dialog).getByRole("radio", { name: /Every event/ }));
    fireEvent.click(within(dialog).getByRole("radio", { name: /Removed participant/ }));
    expect(
      within(dialog).getByText("Noor cannot join this event or any event you host later.", {
        selector: "li",
      }),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText(
        "The public credits show “Removed participant” in place of their name.",
      ),
    ).toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText("Note (optional)"), {
      target: { value: "Shared a track in public" },
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Block Noor" }));

    await waitFor(() =>
      expect(blockPerson).toHaveBeenCalledWith({
        account: "284019376512385024",
        displayName: "Noor",
        everyEvent: true,
        hideCredit: true,
        note: "Shared a track in public",
      }),
    );
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(screen.getByText("Blocked")).toBeInTheDocument();
  });

  // R14: after the reveal the engine only writes the block. The dialog names
  // future joins and asks for no credit.
  // scenario: The revealed block dialog blocks future joins only
  it("asks for no credit and names future joins after the reveal", async () => {
    vi.mocked(blockPerson).mockResolvedValue({ entries: [] });
    vi.mocked(loadPeople).mockResolvedValue(revealedPeople());
    renderPeople(revealedPeople());
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    fireEvent.click(within(screen.getByRole("menu")).getByRole("menuitem", { name: /Block…/ }));

    const dialog = screen.getByRole("dialog", { name: "Block Noor" });
    expect(dialog).toHaveTextContent("This blocks Noor from future joins.");
    expect(dialog).toHaveTextContent(
      "The event is revealed, so their name and credits stay in the album.",
    );
    expect(dialog).toHaveTextContent("Noor cannot join this event again.");
    expect(dialog).not.toHaveTextContent(/leaves the event/);
    expect(dialog).not.toHaveTextContent(/removal stays/);
    expect(dialog).not.toHaveTextContent(/public credits/i);
    expect(within(dialog).queryByRole("radio", { name: /Keep their name/ })).toBeNull();
    expect(within(dialog).queryByRole("radio", { name: /Removed participant/ })).toBeNull();

    const block = within(dialog).getByRole("button", { name: "Block Noor" });
    expect(block).toBeEnabled();
    fireEvent.click(block);
    await waitFor(() =>
      expect(blockPerson).toHaveBeenCalledWith({
        account: "284019376512385024",
        displayName: "Noor",
        everyEvent: false,
        hideCredit: false,
        note: "",
      }),
    );
  });

  it("offers Remove and Block for a person who left", () => {
    renderPeople(people([row({ status: "Left" })]));
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    const menu = within(screen.getByRole("menu"));
    expect(menu.getByRole("menuitem", { name: /Remove from the event/ })).toBeInTheDocument();
    expect(menu.getByRole("menuitem", { name: /Block…/ })).toBeInTheDocument();
  });
});

describe("a blocked row (D-110)", () => {
  // scenario: A blocked person cannot be restored until the host unblocks them
  it("offers no working Restore while the person is blocked", () => {
    renderPeople(people([row({ status: "Left", blocked: true })]));
    expect(screen.getByText("Blocked")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    const restore = within(screen.getByRole("menu")).getByRole("menuitem", { name: /Restore/ });
    expect(restore).toBeDisabled();
    expect(restore).toHaveTextContent("Unblock first in Settings");
  });

  it("offers no Restore for a removed blocked person", () => {
    renderPeople(people([row({ status: "Removed", blocked: true })]));
    expect(screen.getByText("Blocked")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Actions for Noor" })).not.toBeInTheDocument();
  });

  // scenario: A blocked row never offers a file replacement
  it("keeps the last file, never says replace, and points to Settings", () => {
    const openSettings = vi.fn();
    renderPeople(
      people([
        row({
          status: "Removed",
          blocked: true,
          submitted: {
            trackCode: "SUENNZ",
            roundNo: 2,
            state: "Submitted",
            dueAt: 1_800_000_000,
            lateAddedByHost: false,
          },
        }),
      ]),
      openSettings,
    );
    expect(screen.getByText("Their last file stays until the track moves.")).toBeInTheDocument();
    expect(screen.queryByText(/You can replace the file until the track moves/)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Unblock in Settings" }));
    expect(openSettings).toHaveBeenCalledTimes(1);
  });
});

describe("the Blocked people card (D-110)", () => {
  // scenario: The host unblocks a person
  it("lists each entry and unblocks it in its own scope", async () => {
    vi.mocked(listBlocks).mockResolvedValue({
      entries: [
        entry({}),
        entry({
          userId: "284019376512385024",
          displayName: "Noor",
          eventId: "evt",
          eventName: "Winter Swap",
          note: "Shared a track in public",
        }),
      ],
    });
    vi.mocked(unblockPerson).mockResolvedValue({ entries: [entry({})] });
    render(<BlockedPeopleCard timezone="Europe/Stockholm" />);

    expect(await screen.findByText(/^Every event · blocked/)).toBeInTheDocument();
    expect(screen.getByText(/^Winter Swap · blocked/)).toBeInTheDocument();
    expect(screen.getByText(/Note: Shared a track in public/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Unblock Noor (Winter Swap)" }));

    await waitFor(() => expect(unblockPerson).toHaveBeenCalledWith("284019376512385024", "evt"));
    await waitFor(() => expect(screen.queryByText(/^Winter Swap/)).not.toBeInTheDocument());
  });

  it("explains an empty list", async () => {
    render(<BlockedPeopleCard />);
    expect(await screen.findByText("No one is blocked.")).toBeInTheDocument();
  });

  // R9 #2: the People snapshot holds the old blocked flag until it reloads.
  it("refreshes the roster after an unblock", async () => {
    vi.mocked(listBlocks).mockResolvedValue({ entries: [entry({})] });
    vi.mocked(unblockPerson).mockResolvedValue({ entries: [] });
    const onUnblocked = vi.fn();
    render(<BlockedPeopleCard onUnblocked={onUnblocked} />);
    fireEvent.click(await screen.findByRole("button", { name: "Unblock nightjar (Every event)" }));
    await waitFor(() => expect(unblockPerson).toHaveBeenCalled());
    expect(onUnblocked).toHaveBeenCalledTimes(1);
  });

  // scenario: The host blocks a person in advance with a pasted link
  // scenario: Blocking starts in this event and offers every event
  it("blocks a pasted link for a person outside the server", async () => {
    const person = {
      id: "391204857720193024",
      name: "nightjar",
      username: "nightjar",
      bot: false,
      pending: false,
    };
    vi.mocked(resolveBotMember).mockResolvedValue({ person, isMember: false });
    vi.mocked(blockPerson).mockResolvedValue({ entries: [entry({})] });
    render(<BlockedPeopleCard />);
    fireEvent.click(await screen.findByRole("button", { name: "Block someone…" }));
    const dialog = screen.getByRole("dialog", { name: "Block someone" });
    await waitFor(() =>
      expect(within(dialog).getByRole("radio", { name: /^This event/ })).toBeChecked(),
    );
    expect(within(dialog).getByRole("radio", { name: /Every event/ })).not.toBeChecked();
    fireEvent.click(within(dialog).getByText("Paste a user id, mention, or profile link"));
    fireEvent.change(within(dialog).getByLabelText("User id, mention, or profile link"), {
      target: { value: "https://discord.com/users/391204857720193024" },
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Check account" }));
    await waitFor(() =>
      expect(within(dialog).getByRole("button", { name: "Block nightjar" })).toBeEnabled(),
    );
    fireEvent.click(within(dialog).getByRole("button", { name: "Block nightjar" }));
    await waitFor(() =>
      expect(blockPerson).toHaveBeenCalledWith({
        account: "391204857720193024",
        displayName: "nightjar",
        everyEvent: false,
        hideCredit: false,
        note: "",
      }),
    );
  });

  it("asks the credit when the picked person is in the event", async () => {
    vi.mocked(searchBotMembers).mockResolvedValue({
      members: [
        {
          id: "284019376512385024",
          name: "Noor",
          username: "noor",
          bot: false,
          pending: false,
        },
      ],
      truncated: false,
    });
    render(<BlockedPeopleCard />);
    fireEvent.click(await screen.findByRole("button", { name: "Block someone…" }));
    const dialog = screen.getByRole("dialog", { name: "Block someone" });
    const picker = within(dialog).getByRole("combobox", { name: "Person" });
    fireEvent.change(picker, { target: { value: "No" } });
    fireEvent.click(await within(dialog).findByRole("option", { name: /Noor/ }));
    expect(
      await within(dialog).findByText("Noor is in this event. The block removes them now."),
    ).toBeInTheDocument();
    // D-115: no default credit. The block waits until the host picks one.
    expect(within(dialog).getByRole("button", { name: "Block Noor" })).toBeDisabled();
    fireEvent.click(within(dialog).getByRole("radio", { name: /Removed participant/ }));
    expect(within(dialog).getByRole("button", { name: "Block Noor" })).toBeEnabled();
  });

  // R15: after the reveal the Settings block dialog is block-only, exactly as
  // the Participants dialog, so no credit choice stands between the host and
  // the block.
  // scenario: The Settings block dialog blocks future joins only after the reveal
  it("asks for no credit in the revealed Settings block dialog", async () => {
    vi.mocked(loadPeople).mockResolvedValue(revealedPeople());
    vi.mocked(searchBotMembers).mockResolvedValue({
      members: [
        {
          id: "284019376512385024",
          name: "Noor",
          username: "noor",
          bot: false,
          pending: false,
        },
      ],
      truncated: false,
    });
    vi.mocked(blockPerson).mockResolvedValue({ entries: [] });
    render(<BlockedPeopleCard />);
    fireEvent.click(await screen.findByRole("button", { name: "Block someone…" }));
    const dialog = screen.getByRole("dialog", { name: "Block someone" });
    const picker = within(dialog).getByRole("combobox", { name: "Person" });
    fireEvent.change(picker, { target: { value: "No" } });
    fireEvent.click(await within(dialog).findByRole("option", { name: /Noor/ }));

    expect(
      await within(dialog).findByText(
        "This blocks Noor from future joins. The event is revealed, so the block changes no credits.",
      ),
    ).toBeInTheDocument();
    expect(within(dialog).getByText("Noor cannot join this event again.")).toBeInTheDocument();
    expect(within(dialog).queryByText(/removes them now/)).toBeNull();
    expect(within(dialog).queryByText(/open turn is revoked/)).toBeNull();
    expect(within(dialog).queryByText(/public credits/i)).toBeNull();
    expect(within(dialog).queryByRole("radio", { name: /Keep their name/ })).toBeNull();
    expect(within(dialog).queryByRole("radio", { name: /Removed participant/ })).toBeNull();

    const block = within(dialog).getByRole("button", { name: "Block Noor" });
    expect(block).toBeEnabled();
    fireEvent.click(block);
    await waitFor(() =>
      expect(blockPerson).toHaveBeenCalledWith({
        account: "284019376512385024",
        displayName: "Noor",
        everyEvent: false,
        hideCredit: false,
        note: "",
      }),
    );
  });
});
