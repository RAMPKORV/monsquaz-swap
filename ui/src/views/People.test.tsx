import type { ComponentProps } from "react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { EventSummary, PeopleData, PersonRow } from "../types";
import {
  STATUS_FILTERS,
  STATUS_LEGEND,
  shownStatus,
  statusCounts,
  statusTone,
} from "../peopleStatus";
import { TrackNamesContext } from "../trackNames";
import {
  addSeedForParticipant,
  cancelRestore,
  claimForParticipant,
  extendForParticipant,
  skipForParticipant,
} from "../data/client";
import { pickFile } from "../pick";
import { addPersonRefusal, PeopleView } from "./People";

vi.mock("../data/client", async (importOriginal) => {
  const original = await importOriginal<typeof import("../data/client")>();
  return {
    ...original,
    addSeedForParticipant: vi.fn(original.addSeedForParticipant),
    cancelRestore: vi.fn(original.cancelRestore),
    claimForParticipant: vi.fn(original.claimForParticipant),
    extendForParticipant: vi.fn(original.extendForParticipant),
    skipForParticipant: vi.fn(original.skipForParticipant),
  };
});

vi.mock("../pick", () => ({ pickFile: vi.fn() }));

beforeEach(() => {
  vi.clearAllMocks();
});

function event(over: Partial<EventSummary> = {}): EventSummary {
  return {
    id: "evt",
    name: "Mid-event",
    mode: "Classic",
    stage: "Active",
    participants: 3,
    seeded: 3,
    fillIns: 0,
    tracks: 3,
    round: 3,
    exchangeRounds: 10,
    totalRounds: 11,
    ...over,
  } as EventSummary;
}

function row(over: Partial<PersonRow>): PersonRow {
  return {
    id: "u-1",
    displayName: "Noor",
    role: "Participant",
    status: "Ready",
    seedTrack: "SCZ7MH",
    timezone: "Europe/Stockholm",
    maxHandoffs: 20,
    handoffsUsed: 2,
    joinedAt: 1_794_859_200,
    deliveryRisk: false,
    away: [],
    expiryCount: 0,
    late: false,
    holding: null,
    nudge: { allowed: false, reason: "No turn is due now.", lastAt: null },
    ...over,
  };
}

const held = {
  trackCode: "SUENNZ",
  roundNo: 3,
  state: "Claimed",
  dueAt: null,
  lateAddedByHost: false,
};

// One person in each of the seven shown statuses, including a fill-in turn.
const roster: PersonRow[] = [
  row({ id: "ana", displayName: "Ana" }),
  row({ id: "bo", displayName: "Bo", status: "Paused" }),
  row({ id: "cy", displayName: "Cy", late: true, holding: held }),
  row({ id: "dee", displayName: "Dee", holding: held }),
  row({ id: "eli", displayName: "Eli", expiryCount: 2 }),
  row({ id: "fay", displayName: "Fay", status: "Left" }),
  row({ id: "gus", displayName: "Gus", status: "Removed" }),
  row({ id: "hana", displayName: "Hana", role: "Fill-in", seedTrack: null, holding: held }),
];

function people(rows: PersonRow[] = roster): PeopleData {
  return { event: event(), rows };
}

function renderPeople(
  data: PeopleData = people(),
  onRestoreRemoved: (userId: string) => Promise<void> | void = vi.fn(),
  over: Partial<ComponentProps<typeof PeopleView>> = {},
) {
  return render(
    <PeopleView
      data={data}
      onAction={vi.fn()}
      onSetPaused={vi.fn()}
      onAddAvailability={vi.fn()}
      onRemoveAvailability={vi.fn()}
      onRestoreRemoved={onRestoreRemoved}
      timezone="Europe/Stockholm"
      {...over}
    />,
  );
}

// MSW-285: one status source drives the summary, the filter, the legend, and
// the chip tone. A fill-in turn is a real turn, so the Editing count matches
// the Editing filter.
describe("participant status model", () => {
  it("shows the same Editing count as the Editing filter", () => {
    renderPeople();
    const totals = screen.getByLabelText("Participant totals");
    expect(totals).toHaveTextContent("5 active");
    expect(totals).toHaveTextContent("1 late");
    expect(totals).toHaveTextContent("1 editing");
    // D-117: an expired offer is not a status and not a total.
    expect(totals).not.toHaveTextContent(/expired/);
    expect(totals).toHaveTextContent("1 paused");
    expect(totals).toHaveTextContent("1 fill-in");

    fireEvent.change(screen.getByLabelText("Filter by status"), {
      target: { value: "Editing" },
    });
    expect(screen.getByText("2 of 8")).toBeInTheDocument();
    expect(screen.getByText("Dee")).toBeInTheDocument();
    expect(screen.getByText("Hana")).toBeInTheDocument();
    expect(screen.queryByText("Ana")).not.toBeInTheDocument();
  });

  it("prints one legend definition for every status", () => {
    renderPeople();
    const legend = screen.getByLabelText("Status legend");
    for (const status of STATUS_FILTERS) {
      expect(legend).toHaveTextContent(`${status}: ${STATUS_LEGEND[status]}`);
    }
    expect(legend).not.toHaveTextContent("due now");
    expect(legend).not.toHaveTextContent("everyone who has not left");
  });

  it("gives every chip the tone of its shown status", () => {
    renderPeople();
    const counts = statusCounts(roster);
    expect(counts.editing).toBe(1);
    for (const person of roster) {
      const line = screen.getByText(person.displayName).closest("tr")!;
      const chip = within(line).getByText(shownStatus(person)).closest(".status-chip")!;
      const tone = statusTone(shownStatus(person));
      expect(chip).toHaveClass(`status-chip--${tone === "neutral" ? "muted" : tone}`);
    }
  });

  it("names the delivery risk with a count and filters to those people", () => {
    renderPeople(
      people([
        row({ id: "risk-a", displayName: "Ana", deliveryRisk: true }),
        row({ id: "risk-b", displayName: "Bo", deliveryRisk: true }),
        row({ id: "safe", displayName: "Cy" }),
      ]),
    );
    const banner = screen
      .getByText(/2 participants did not get a direct message from the bot/)
      .closest("p")!;
    expect(banner).toHaveTextContent("2 participants did not get a direct message from the bot");
    const filter = within(banner).getByRole("button", { name: "Show these people" });
    expect(filter).toHaveAttribute("aria-pressed", "false");
    fireEvent.click(filter);
    expect(filter).toHaveAttribute("aria-pressed", "true");
    expect(screen.getByText("2 of 3")).toBeInTheDocument();
    expect(screen.getByText("Ana")).toBeInTheDocument();
    expect(screen.getByText("Bo")).toBeInTheDocument();
    expect(screen.queryByText("Cy")).not.toBeInTheDocument();
  });
});

// D-127: a removed person is not a dead end. The host restores them from the
// row after one confirmation. A block still wins (D-110).
describe("restoring a removed person", () => {
  // scenario: The host restores a removed person
  it("restores an unblocked removed person after one confirmation", async () => {
    const restore = vi.fn().mockResolvedValue(undefined);
    renderPeople(
      people([row({ id: "gus", displayName: "Gus", status: "Removed", seedTrack: null })]),
      restore,
    );
    fireEvent.click(screen.getByRole("button", { name: "Restore" }));
    const dialog = screen.getByRole("dialog", { name: "Restore Gus?" });
    expect(dialog).toHaveTextContent("The audit log records this.");
    fireEvent.click(within(dialog).getByRole("button", { name: "Restore person" }));
    expect(restore).toHaveBeenCalledWith("gus");
  });

  it("points a blocked removed person at Settings first", () => {
    renderPeople(
      people([
        row({ id: "gus", displayName: "Gus", status: "Removed", blocked: true, seedTrack: null }),
      ]),
    );
    const unblock = screen.getByRole("button", { name: "Unblock in Settings" });
    expect(unblock).toBeDisabled();
    expect(screen.getByText("Unblock first in Settings")).toBeInTheDocument();
  });

  // R9 #6: a pre-lock restore returns a signed-up person, so the dialog names
  // the seed requirement the bot asks for.
  it("names the seed rule for a pre-lock restore with no seed", () => {
    renderPeople({
      event: event({ stage: "Join phase", phase: "seed-round", seedRoundOpen: true }),
      rows: [row({ id: "gus", displayName: "Gus", status: "Removed", seedTrack: null })],
    });
    fireEvent.click(screen.getByRole("button", { name: "Restore" }));
    const dialog = screen.getByRole("dialog", { name: "Restore Gus?" });
    expect(dialog).toHaveTextContent("They need a first track to stay in the event.");
  });

  // R9 #6: the engine refuses a restore after the reveal.
  // scenario: A removed person cannot be restored after the reveal
  it("disables Restore after the reveal", () => {
    renderPeople(
      {
        event: event({ stage: "Reveal" }),
        rows: [row({ id: "gus", displayName: "Gus", status: "Removed", seedTrack: null })],
      },
      vi.fn(),
    );
    const restore = screen.getByRole("button", { name: "Restore" });
    expect(restore).toBeDisabled();
    expect(screen.getByText("The event is revealed. Nobody can return now.")).toBeInTheDocument();
  });
});

// R10 #1: the restore is dead after the reveal for a left person too, and
// the deep link opens no dialog that promises turns that cannot come.
describe("a left person after the reveal", () => {
  // scenario: A left person cannot return after the reveal
  it("disables a left person's Restore and refuses the restore deep link", () => {
    renderPeople({
      event: event({ stage: "Reveal" }),
      rows: [row({ id: "fay", displayName: "Fay", status: "Left", seedTrack: null })],
    });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Fay" }));
    const restore = screen.getByRole("menuitem", { name: /^Restore/ });
    expect(restore).toBeDisabled();
    expect(restore).toHaveTextContent("The event is revealed. Nobody can return now.");
  });

  it("opens no restore dialog from the link after the reveal", () => {
    window.history.pushState({}, "", "/?dialog=restore&person=fay");
    renderPeople({
      event: event({ stage: "Reveal" }),
      rows: [row({ id: "fay", displayName: "Fay", status: "Left", seedTrack: null })],
    });
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.body.textContent ?? "").not.toMatch(/planned turns|next batch/);
    window.history.pushState({}, "", "/");
  });
});

// R10 #2: after the reveal no People surface promises that a left person can
// return or a removed person can be restored.
describe("People after the reveal", () => {
  // scenario: People after the reveal names no return
  it("does not say a left person can return or a removed person can be restored", () => {
    renderPeople({
      event: event({ stage: "Reveal" }),
      rows: [
        row({ id: "fay", displayName: "Fay", status: "Left", seedTrack: null }),
        row({ id: "gus", displayName: "Gus", status: "Removed", seedTrack: null }),
      ],
    });
    const legend = screen.getByLabelText("Status legend");
    expect(legend).not.toHaveTextContent("can be asked back");
    expect(legend).toHaveTextContent(
      "left the event. The event is revealed, so nobody can return.",
    );
    const body = document.body.textContent ?? "";
    expect(body).not.toContain("A person who left can be asked back");
    expect(body).not.toContain("a removed person can be restored");
  });

  // scenario: A pending restore after the reveal names no expiry
  it("closes a pending restore without an expiry", () => {
    renderPeople({
      event: event({ stage: "Reveal" }),
      rows: [
        row({
          id: "fay",
          displayName: "Fay",
          status: "Left",
          seedTrack: null,
          restorePending: true,
          restoreExpiresAt: 1_800_000_000,
        }),
      ],
    });
    expect(screen.getByText("Restore ask closed")).toBeInTheDocument();
    expect(screen.queryByText(/Restore asked/)).toBeNull();
    expect(document.body.textContent ?? "").not.toMatch(/expires/);
  });

  it("shows no restore expiry in the pending row menu", () => {
    renderPeople({
      event: event({ stage: "Reveal" }),
      rows: [
        row({
          id: "fay",
          displayName: "Fay",
          status: "Left",
          seedTrack: null,
          restorePending: true,
          restoreExpiresAt: 1_800_000_000,
        }),
      ],
    });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Fay" }));
    const item = screen.getByRole("menuitem", { name: /Cancel the restore ask/ });
    expect(item).toHaveTextContent("The event is revealed. The ask cannot complete.");
    expect(item).not.toHaveTextContent("expires");
  });

  // R12 #3: leave and remove are dead after the reveal, so the menu does not
  // offer them. The old test opened the dead leave dialog.
  // scenario: People after the reveal offers no leave or remove
  it("offers no leave or remove after the reveal", () => {
    renderPeople({
      event: event({ stage: "Reveal" }),
      rows: [
        row({ id: "ana", displayName: "Ana" }),
        row({ id: "fay", displayName: "Fay", status: "Left", seedTrack: null }),
      ],
    });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Ana" }));
    expect(screen.queryByRole("menuitem", { name: /Mark as left…/ })).toBeNull();
    expect(screen.queryByRole("menuitem", { name: /Remove from the event…/ })).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Actions for Ana" }));
    fireEvent.click(screen.getByRole("button", { name: "Actions for Fay" }));
    expect(screen.queryByRole("menuitem", { name: /Remove from the event…/ })).toBeNull();
  });

  // scenario: A leave link after the reveal opens no dialog
  it("opens no leave dialog from the link after the reveal", () => {
    window.history.pushState({}, "", "/?dialog=leave&person=ana");
    renderPeople({
      event: event({ stage: "Reveal" }),
      rows: [row({ id: "ana", displayName: "Ana" })],
    });
    expect(screen.queryByRole("dialog")).toBeNull();
    window.history.pushState({}, "", "/");
  });

  // scenario: A remove link after the reveal opens no dialog
  it("opens no remove dialog from the link after the reveal", () => {
    window.history.pushState({}, "", "/?dialog=remove&person=ana");
    renderPeople({
      event: event({ stage: "Reveal" }),
      rows: [row({ id: "ana", displayName: "Ana" })],
    });
    expect(screen.queryByRole("dialog")).toBeNull();
    window.history.pushState({}, "", "/");
  });

  // R13: the engine refuses a link and a new file after the reveal too.
  // scenario: People after the reveal offers no link, unlink, or add file
  it("offers no link, unlink, or add file after the reveal", () => {
    renderPeople({
      event: event({ stage: "Reveal" }),
      rows: [
        row({ id: "ana", displayName: "Ana", submitted: held }),
        row({ id: "bo", displayName: "Bo", linkedName: "Ana" }),
      ],
    });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Ana" }));
    expect(screen.queryByRole("menuitem", { name: /Link another account…/ })).toBeNull();
    expect(screen.queryByRole("menuitem", { name: /Replace their file…/ })).toBeNull();
    expect(screen.queryByRole("menuitem", { name: /Add their file…/ })).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Actions for Ana" }));
    fireEvent.click(screen.getByRole("button", { name: "Actions for Bo" }));
    expect(screen.queryByRole("menuitem", { name: /Unlink Ana/ })).toBeNull();
    expect(screen.queryByRole("menuitem", { name: /Add their file…/ })).toBeNull();
  });

  // scenario: A link dialog after the reveal opens no dialog
  it("opens no link dialog from the link after the reveal", () => {
    window.history.pushState({}, "", "/?dialog=link&person=ana");
    renderPeople({
      event: event({ stage: "Reveal" }),
      rows: [row({ id: "ana", displayName: "Ana" })],
    });
    expect(screen.queryByRole("dialog")).toBeNull();
    window.history.pushState({}, "", "/");
  });
});

// R9 #7: before the roster lock a restore returns through the signup path.
// It never promises planned turns and it names the first-track rule.
describe("the restore copy before the roster lock", () => {
  // scenario: A pre-lock restore asks for a first track
  it("asks for a first track instead of promising planned turns", () => {
    window.history.pushState({}, "", "/?dialog=restore&person=fay");
    renderPeople({
      event: event({ stage: "Join phase", phase: "seed-round", seedRoundOpen: true }),
      rows: [row({ id: "fay", displayName: "Fay", status: "Left", seedTrack: null })],
    });
    const dialog = screen.getByRole("dialog", { name: "Restore Fay" });
    expect(dialog).not.toHaveTextContent("planned turns");
    expect(dialog).toHaveTextContent(
      "A person without a first track needs one to stay in the event.",
    );
    window.history.pushState({}, "", "/");
  });
});

// D-045: the open schedule shows assignments only: who edits which track. It
// never shows seed owners, titles, or comments.
describe("the open schedule banner", () => {
  it("names the assignments and no other disclosure", () => {
    const off = renderPeople(people([]));
    expect(off.container.textContent ?? "").not.toContain("Open schedule is on.");
    off.unmount();
    renderPeople({ ...people([]), event: event({ openSchedule: true }) });
    const banner = document.querySelector(".banner")!;
    expect(banner.textContent ?? "").toContain("who edits which track in each round");
    expect(banner.textContent ?? "").toContain("do not see seed owners, titles, or comments");
    expect(banner.textContent ?? "").not.toMatch(/also see the full matrix|group names/);
  });

  it("describes the queue history without owner or title leaks", () => {
    renderPeople({ ...people([]), event: event({ mode: "Queue", openSchedule: true }) });
    const banner = document.querySelector(".banner")!;
    expect(banner.textContent ?? "").toContain("who edited what so far");
    expect(banner.textContent ?? "").toContain("do not see seed owners, titles, or comments");
  });
});

describe("addPersonRefusal", () => {
  it("only blocks the revealed event", () => {
    expect(addPersonRefusal(null)).toBe("There is no event yet.");
    expect(addPersonRefusal(event({ mode: "Queue" }))).toBeNull();
    expect(addPersonRefusal(event({ stage: "Setup" }))).toBeNull();
    expect(addPersonRefusal(event({ stage: "Join phase" }))).toBeNull();
    expect(addPersonRefusal(event({ stage: "Reveal" }))).toBe(
      "The event is revealed. Nobody can join now.",
    );
    expect(addPersonRefusal(event({ round: 11, totalRounds: 11 }))).toBeNull();
    expect(addPersonRefusal(event({ stage: "Schedule review", round: 0 }))).toBeNull();
  });
});

// D-117 drops signups without a first track, so no demo fixture holds a
// fill-in row any more. A host-added fill-in still exists; the leave dialog
// must still say it has no personal seed track.
describe("the leave dialog for a fill-in", () => {
  it("states that a fill-in has no personal seed track", () => {
    window.history.pushState({}, "", "/?dialog=leave&person=fillin");
    renderPeople(
      people([
        row({ id: "ana", displayName: "Ana" }),
        row({ id: "remy", displayName: "Remy", role: "Fill-in", seedTrack: null }),
      ]),
    );
    const dialog = screen.getByRole("dialog", { name: /Mark Remy as left/ });
    expect(within(dialog).getByText("This person has no personal seed track.")).toBeInTheDocument();
    expect(within(dialog).queryByText(/seed track stays in the event/)).not.toBeInTheDocument();
    window.history.pushState({}, "", "/");
  });
});

// R5 S1/S9, D-124: queue turns read Step N in every destructive dialog.
describe("queue-mode destructive dialogs name the step and the track", () => {
  // The engine stores a one-based round number for every turn. Queue Step 1
  // is the first edit after the seed: Round 2 in that stored numbering.
  const queueHeld = { ...held, roundNo: 2 };
  function renderQueuePeople(
    rows: PersonRow[],
    queueStopped = false,
    eventOver: Partial<EventSummary> = {},
    queueDone = false,
  ) {
    return render(
      <TrackNamesContext.Provider
        value={{ owners: { SUENNZ: "Mira" }, hidden: false, mode: "Queue" }}
      >
        <PeopleView
          data={{ ...people(rows), event: event({ mode: "Queue", ...eventOver }) }}
          onAction={vi.fn()}
          onSetPaused={vi.fn()}
          onAddAvailability={vi.fn()}
          onRemoveAvailability={vi.fn()}
          queueStopped={queueStopped}
          queueDone={queueDone}
          timezone="Europe/Stockholm"
        />
      </TrackNamesContext.Provider>,
    );
  }

  // scenario: Queue destructive dialogs name the step
  it("names the leave dialog track as Step 1, never Round 2", () => {
    window.history.pushState({}, "", "/?dialog=leave&person=dee");
    renderQueuePeople([row({ id: "dee", displayName: "Dee", holding: queueHeld })]);
    const dialog = screen.getByRole("dialog", { name: /Mark Dee as left/ });
    expect(dialog).toHaveTextContent("Dee is editing Mira's track · Step 1.");
    expect(dialog).not.toHaveTextContent(/Round/);
    expect(dialog).toHaveTextContent("goes back to the queue unchanged");
    window.history.pushState({}, "", "/");
  });

  // scenario: The skip confirmation names the track and the step
  it("names the exact track and step in the skip confirmation", () => {
    window.history.pushState({}, "", "/");
    renderQueuePeople([row({ id: "dee", displayName: "Dee", holding: queueHeld })]);
    fireEvent.click(screen.getByRole("button", { name: "Actions for Dee" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Skip their turn…" }));
    const dialog = screen.getByRole("dialog", {
      name: "Skip Dee's turn on Mira's track · Step 1?",
    });
    expect(dialog).toHaveTextContent("Dee never gets Mira's track · Step 1 again.");
  });

  it("names the remove dialog track as Step 1", () => {
    window.history.pushState({}, "", "/");
    renderQueuePeople([row({ id: "dee", displayName: "Dee", holding: queueHeld })]);
    fireEvent.click(screen.getByRole("button", { name: "Actions for Dee" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Remove from the event…" }));
    const dialog = screen.getByRole("dialog", { name: /Remove Dee from the event/ });
    expect(dialog).toHaveTextContent("Their turn on Mira's track · Step 1 is revoked.");
    expect(dialog).not.toHaveTextContent(/Round/);
  });

  // R9 #5: a stopped queue sends no more offers, so the track stays out.
  it("says the track stays out when the queue is stopped", () => {
    window.history.pushState({}, "", "/?dialog=leave&person=dee");
    renderQueuePeople([row({ id: "dee", displayName: "Dee", holding: queueHeld })], true);
    const dialog = screen.getByRole("dialog", { name: /Mark Dee as left/ });
    expect(dialog).toHaveTextContent("stays out. The queue is stopped.");
    expect(dialog).not.toHaveTextContent("goes back to the queue");
    window.history.pushState({}, "", "/");
  });

  // R9 #5: the block dialog revokes the turn too, so it uses the same line.
  it("says the track stays out in the block dialog when the queue is stopped", () => {
    window.history.pushState({}, "", "/");
    renderQueuePeople([row({ id: "dee", displayName: "Dee", holding: queueHeld })], true);
    fireEvent.click(screen.getByRole("button", { name: "Actions for Dee" }));
    fireEvent.click(screen.getByRole("menuitem", { name: /Block…/ }));
    const dialog = screen.getByRole("dialog", { name: /Block Dee/ });
    expect(dialog).toHaveTextContent("The queue is stopped, so the track stays out.");
  });

  // R10 #2: a queue join-phase restore returns through the signup path, so
  // the dialog names the first track and promises no offers before the start.
  // scenario: A pre-lock restore in queue mode asks for a first track
  it("applies the pre-lock copy in queue mode and promises no offers yet", () => {
    window.history.pushState({}, "", "/?dialog=restore&person=fay");
    renderQueuePeople(
      [row({ id: "fay", displayName: "Fay", status: "Left", seedTrack: null })],
      false,
      { stage: "Join phase", phase: "seed-round", seedRoundOpen: true },
    );
    const dialog = screen.getByRole("dialog", { name: "Restore Fay" });
    expect(dialog).toHaveTextContent(
      "A person without a first track needs one to stay in the event.",
    );
    expect(dialog).toHaveTextContent("The queue has not started, so no offers come yet.");
    expect(dialog).not.toHaveTextContent("Offers resume at the next batch");
    window.history.pushState({}, "", "/");
  });

  // R10 #3: a stopped queue sends no further offers, so the restore dialog
  // never says that offers resume at the next batch.
  // scenario: A restore in a stopped queue names no new offers
  it("says that no offers come unless the host starts a new queue", () => {
    window.history.pushState({}, "", "/?dialog=restore&person=fay");
    renderQueuePeople(
      [row({ id: "fay", displayName: "Fay", status: "Left", seedTrack: null })],
      true,
    );
    const dialog = screen.getByRole("dialog", { name: "Restore Fay" });
    expect(dialog).toHaveTextContent("The queue is stopped");
    expect(dialog).toHaveTextContent("No offers will come unless you start a new queue.");
    expect(dialog).not.toHaveTextContent("Offers resume at the next batch");
    window.history.pushState({}, "", "/");
  });

  // R10 #1: a done queue sends no further offers either.
  // scenario: A restore in a done queue names no next batch
  it("says that the queue is done and no further offers come", () => {
    window.history.pushState({}, "", "/?dialog=restore&person=fay");
    renderQueuePeople(
      [row({ id: "fay", displayName: "Fay", status: "Left", seedTrack: null })],
      false,
      { stage: "Active" },
      true,
    );
    const dialog = screen.getByRole("dialog", { name: "Restore Fay" });
    expect(dialog).toHaveTextContent("The queue is done, so no further offers will come.");
    expect(dialog).not.toHaveTextContent("Offers resume at the next batch");
    window.history.pushState({}, "", "/");
  });

  // R12 #2: a stopped queue that has also finished reads as done.
  // scenario: A restore in a stopped, done queue says the queue is done
  it("says the queue is done when a stopped queue has also finished", () => {
    window.history.pushState({}, "", "/?dialog=restore&person=fay");
    renderQueuePeople(
      [row({ id: "fay", displayName: "Fay", status: "Left", seedTrack: null })],
      true,
      { stage: "Active" },
      true,
    );
    const dialog = screen.getByRole("dialog", { name: "Restore Fay" });
    expect(dialog).toHaveTextContent("The queue is done, so no further offers will come.");
    expect(dialog).not.toHaveTextContent("The queue is stopped");
    window.history.pushState({}, "", "/");
  });

  // R10 #4: a queue in Schedule review is still before the roster lock, so a
  // restore with no seed names the first-track requirement.
  // scenario: A queue schedule-review restore asks for a first track
  it("names the first track in a queue schedule-review restore", () => {
    window.history.pushState({}, "", "/?dialog=restore&person=fay");
    renderQueuePeople(
      [row({ id: "fay", displayName: "Fay", status: "Left", seedTrack: null })],
      false,
      { stage: "Schedule review", phase: "seed-complete", seedRoundOpen: false },
    );
    const dialog = screen.getByRole("dialog", { name: "Restore Fay" });
    expect(dialog).toHaveTextContent(
      "A person without a first track needs one to stay in the event.",
    );
    expect(dialog).toHaveTextContent("The queue has not started, so no offers come yet.");
    window.history.pushState({}, "", "/");
  });
});

// D-123: the host sees a late file and the Step in opt-in on the row.
describe("People marks a late file and a Step in (D-123)", () => {
  // scenario: The host sees a late file marked late
  it("marks a late submitted turn late", () => {
    renderPeople(
      people([
        row({ id: "ivy", displayName: "Ivy", submitted: { ...held, late: true } }),
        row({ id: "jo", displayName: "Quinn", submitted: { ...held, late: false } }),
      ]),
    );
    const ivy = screen.getByRole("row", { name: /Ivy/ });
    expect(within(ivy).getByText("late")).toBeInTheDocument();
    expect(within(screen.getByRole("row", { name: /Quinn/ })).queryByText("late")).toBeNull();
  });

  // scenario: The host sees who will step in
  it("shows Will step in for a person who opted in", () => {
    renderPeople(
      people([
        row({ id: "kai", displayName: "Kai", stepIn: true }),
        row({ id: "lu", displayName: "Lu" }),
      ]),
    );
    expect(
      within(screen.getByRole("row", { name: /Kai/ })).getByText("Will step in"),
    ).toBeInTheDocument();
    expect(within(screen.getByRole("row", { name: /Lu/ })).queryByText("Will step in")).toBeNull();
  });

  it("offers Compare before/after in the row menu", () => {
    renderPeople(people([row({ id: "kai", displayName: "Kai" })]));
    fireEvent.click(screen.getByRole("button", { name: "Actions for Kai" }));
    expect(screen.getByRole("menuitem", { name: /Compare before\/after/ })).toBeInTheDocument();
  });
});

describe("row actions report their result", () => {
  const offer = {
    trackCode: "SUENNZ",
    roundNo: 3,
    state: "Offered",
    dueAt: null,
    lateAddedByHost: false,
  };

  it("shows a claim failure next to the row", async () => {
    vi.mocked(claimForParticipant).mockRejectedValue("The offer expired.");
    renderPeople(people([row({ id: "noor", displayName: "Noor", offer })]));
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    fireEvent.click(screen.getByRole("menuitem", { name: /Claim their offer/ }));
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("The offer expired.");
    expect(screen.getByRole("row", { name: /Noor/ })).toContainElement(alert);
  });

  it("shows an extension failure next to the row", async () => {
    vi.mocked(extendForParticipant).mockRejectedValue("Discord did not answer.");
    renderPeople(people([row({ id: "noor", displayName: "Noor", holding: held })]));
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Ask for 6 more hours" }));
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Discord did not answer.");
    expect(screen.getByRole("row", { name: /Noor/ })).toContainElement(alert);
  });

  it("shows an add-seed failure next to the row", async () => {
    vi.mocked(pickFile).mockResolvedValue("/tmp/seed.it");
    vi.mocked(addSeedForParticipant).mockRejectedValue("That file is not a module.");
    // The add-seed action is offered only before the roster lock.
    const data = people([row({ id: "noor", displayName: "Noor", seedTrack: null })]);
    data.event = event({ stage: "Join phase", phase: "seed-round", seedRoundOpen: true });
    renderPeople(data);
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Add their seed…" }));
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("That file is not a module.");
    expect(screen.getByRole("row", { name: /Noor/ })).toContainElement(alert);
  });

  it("shows a cancel-restore failure next to the row", async () => {
    vi.mocked(cancelRestore).mockRejectedValue("The restore ask already ended.");
    renderPeople(
      people([
        row({
          id: "fay",
          displayName: "Fay",
          status: "Left",
          seedTrack: null,
          restorePending: true,
        }),
      ]),
    );
    fireEvent.click(screen.getByRole("button", { name: "Actions for Fay" }));
    fireEvent.click(screen.getByRole("menuitem", { name: /Cancel the restore ask/ }));
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("The restore ask already ended.");
    expect(screen.getByRole("row", { name: /Fay/ })).toContainElement(alert);
  });

  it("reports the fresh roster after a successful claim", async () => {
    const before = people([row({ id: "noor", displayName: "Noor", offer })]);
    const after = people([row({ id: "noor", displayName: "Noor", status: "Paused" })]);
    vi.mocked(claimForParticipant).mockResolvedValue(after);
    const onRosterChanged = vi.fn();
    renderPeople(before, vi.fn(), { onRosterChanged });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    fireEvent.click(screen.getByRole("menuitem", { name: /Claim their offer/ }));
    await waitFor(() => expect(onRosterChanged).toHaveBeenCalledWith(after));
  });

  it("reports the fresh roster after a successful skip", async () => {
    const before = people([row({ id: "noor", displayName: "Noor", holding: held })]);
    const after = people([row({ id: "noor", displayName: "Noor", holding: null })]);
    vi.mocked(skipForParticipant).mockResolvedValue(after);
    const onRosterChanged = vi.fn();
    renderPeople(before, vi.fn(), { onRosterChanged });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Skip their turn…" }));
    fireEvent.click(screen.getByRole("button", { name: "Skip the turn" }));
    await waitFor(() => expect(onRosterChanged).toHaveBeenCalledWith(after));
  });
});

describe("the leave request keeps its confirmation", () => {
  it("stays open while the request runs and on a failure, and carries no track", async () => {
    let reject: (error: unknown) => void = () => undefined;
    const onLeaveChange = vi.fn(
      () =>
        new Promise<void>((_resolve, fail) => {
          reject = fail;
        }),
    );
    const onCarryFillIn = vi.fn();
    renderPeople(people([row({ id: "noor", displayName: "Noor", holding: held })]), vi.fn(), {
      onLeaveChange,
      onCarryFillIn,
    });
    fireEvent.click(screen.getByRole("button", { name: "Actions for Noor" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "Mark as left…" }));
    fireEvent.click(screen.getByRole("button", { name: "Mark as left" }));
    fireEvent.click(screen.getByRole("button", { name: "Mark as left and choose a fill-in" }));
    expect(onLeaveChange).toHaveBeenCalledWith("noor", true);
    // Escape cannot dismiss the dialog while the request runs.
    fireEvent.keyDown(document, { key: "Escape" });
    expect(screen.getByRole("dialog", { name: "Mark Noor as left" })).toBeInTheDocument();
    reject("Discord did not answer.");
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Discord did not answer.");
    expect(screen.getByRole("dialog", { name: "Mark Noor as left" })).toBeInTheDocument();
    expect(onCarryFillIn).not.toHaveBeenCalled();
  });
});

describe("the actions menu keeps focus across a refresh", () => {
  it("does not jump back to the first item when the roster reloads", () => {
    const view = (data: PeopleData) =>
      render(
        <PeopleView
          data={data}
          onAction={vi.fn()}
          onSetPaused={vi.fn()}
          onAddAvailability={vi.fn()}
          onRemoveAvailability={vi.fn()}
          timezone="Europe/Stockholm"
        />,
      );
    const { rerender } = view(people());
    fireEvent.click(screen.getByRole("button", { name: "Actions for Ana" }));
    const menu = screen.getByRole("menu");
    fireEvent.keyDown(document, { key: "ArrowDown" });
    const focused = document.activeElement as HTMLElement;
    expect(menu).toContainElement(focused);
    expect(focused).not.toBe(within(menu).getAllByRole("menuitem")[0]);
    rerender(
      <PeopleView
        data={people()}
        onAction={vi.fn()}
        onSetPaused={vi.fn()}
        onAddAvailability={vi.fn()}
        onRemoveAvailability={vi.fn()}
        timezone="Europe/Stockholm"
      />,
    );
    expect(document.activeElement).toBe(focused);
  });
});

describe("the empty roster", () => {
  it("offers the place where joining is managed", () => {
    const onAction = vi.fn();
    renderPeople({ event: event({ stage: "Join phase" }), rows: [] }, vi.fn(), { onAction });
    expect(screen.getByText("Nobody has seeded a track yet")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Open Mission control" }));
    expect(onAction).toHaveBeenCalledWith("Open Mission control");
  });
});

describe("the roster refresh", () => {
  it("reloads the page on request", () => {
    const onRefresh = vi.fn();
    renderPeople(people(), vi.fn(), { onRefresh });
    fireEvent.click(screen.getByRole("button", { name: "Refresh" }));
    expect(onRefresh).toHaveBeenCalledTimes(1);
  });
});
