import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, within } from "@testing-library/react";
import type { EventSummary, PeopleData, PersonRow } from "../types";
import {
  STATUS_FILTERS,
  STATUS_LEGEND,
  shownStatus,
  statusCounts,
  statusTone,
} from "../peopleStatus";
import { addPersonRefusal, PeopleView } from "./People";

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
    expiryStrikes: 0,
    cooldownUntil: null,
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
  row({ id: "eli", displayName: "Eli", expiryStrikes: 2 }),
  row({ id: "fay", displayName: "Fay", status: "Left" }),
  row({ id: "gus", displayName: "Gus", status: "Removed" }),
  row({ id: "hana", displayName: "Hana", role: "Fill-in", seedTrack: null, holding: held }),
];

function people(rows: PersonRow[] = roster): PeopleData {
  return { event: event(), rows };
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

// MSW-285: one status source drives the summary, the filter, the legend, and
// the chip tone. A fill-in turn is a real turn, so the Editing count matches
// the Editing filter.
describe("participant status model", () => {
  it("shows the same Editing count as the Editing filter", () => {
    renderPeople();
    const totals = screen.getByLabelText("Participant totals");
    expect(totals).toHaveTextContent("5 active");
    expect(totals).toHaveTextContent("1 ready");
    expect(totals).toHaveTextContent("1 late");
    expect(totals).toHaveTextContent("1 editing");
    expect(totals).toHaveTextContent("1 offer expired");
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
    const banner = screen.getByText(/2 participants did not get the join DM/).closest("p")!;
    expect(banner).toHaveTextContent("2 participants did not get the join DM");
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

describe("addPersonRefusal", () => {
  // TODO(scenario): map "Every disabled mid-event control names its reason" after approval.
  it("names the phase that cannot take a new person", () => {
    expect(addPersonRefusal(null)).toBe("There is no event yet.");
    expect(addPersonRefusal(event({ mode: "Async" }))).toContain("late seed");
    expect(addPersonRefusal(event({ stage: "Setup" }))).toBe("Open the join phase first.");
    expect(addPersonRefusal(event({ stage: "Join phase" }))).toBe(
      "Joining is open. People join by sending a seed.",
    );
    expect(addPersonRefusal(event({ stage: "Reveal" }))).toBe(
      "The event is revealed. The participants are fixed.",
    );
  });

  // TODO(scenario): map "A new person joins the rounds that have not opened" after approval.
  it("is open between rounds and closed after the last round", () => {
    expect(addPersonRefusal(event({ round: 3 }))).toBeNull();
    expect(addPersonRefusal(event({ round: 11, totalRounds: 11 }))).toBe(
      "No round is left. The event ends after Round 11.",
    );
    expect(addPersonRefusal(event({ stage: "Schedule review", round: 0 }))).toBeNull();
  });
});
