import { describe, expect, it } from "vitest";
import type { PersonRow } from "./types";
import {
  STATUS_FILTERS,
  STATUS_LEGEND,
  matchesStatus,
  peopleCsv,
  shownStatus,
  statusCounts,
  statusTone,
} from "./peopleStatus";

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
    joinedAt: 1794859200,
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

// One person in each state the roster can show.
const roster: PersonRow[] = [
  row({ id: "ready", displayName: "Ready" }),
  row({ id: "paused", displayName: "Paused", status: "Paused" }),
  row({
    id: "late",
    displayName: "Late",
    late: true,
    holding: {
      trackCode: "SP6SB8",
      roundNo: 3,
      state: "Claimed",
      dueAt: null,
      lateAddedByHost: false,
    },
  }),
  row({
    id: "editing",
    displayName: "Editing",
    holding: {
      trackCode: "SUENNZ",
      roundNo: 3,
      state: "Claimed",
      dueAt: null,
      lateAddedByHost: false,
    },
  }),
  row({ id: "expired", displayName: "Expired", expiryStrikes: 2 }),
  row({ id: "left", displayName: "Left", status: "Left" }),
  row({
    id: "fill",
    displayName: "Fill",
    role: "Fill-in",
    seedTrack: null,
    holding: {
      trackCode: "SV76T6",
      roundNo: 3,
      state: "Claimed",
      dueAt: null,
      lateAddedByHost: false,
    },
  }),
];

describe("people status", () => {
  it("derives one status per person", () => {
    expect(roster.map(shownStatus)).toEqual([
      "Ready",
      "Paused",
      "Late",
      "Editing",
      "Offer expired",
      "Left",
      "Editing",
    ]);
  });

  it("counts the derived statuses, never the stored one", () => {
    // The engine gives a fill-in one role total and never adds it to active
    // or editing; the fallback must agree.
    expect(statusCounts(roster)).toEqual({
      active: 5,
      ready: 1,
      paused: 1,
      late: 1,
      editing: 1,
      expired: 1,
      gone: 1,
      fillIns: 1,
    });
  });

  it("gives every status one legend definition", () => {
    expect(STATUS_FILTERS).toHaveLength(7);
    for (const status of STATUS_FILTERS) {
      expect(STATUS_LEGEND[status]).toBeTruthy();
    }
    expect(STATUS_LEGEND.Editing).toBe("holds a turn now.");
    expect(STATUS_LEGEND.Ready).not.toBe(STATUS_LEGEND.Paused);
    expect(STATUS_LEGEND.Ready).not.toBe(STATUS_LEGEND["Offer expired"]);
    expect(Object.values(STATUS_LEGEND).join(" ")).not.toContain("due now");
  });

  it("gives every status one tone", () => {
    expect(STATUS_FILTERS.map(statusTone)).toEqual([
      "neutral",
      "warn",
      "info",
      "warn",
      "warn",
      "muted",
      "muted",
    ]);
  });

  it("offers every derived status as a filter and selects it", () => {
    expect(STATUS_FILTERS).toEqual([
      "Ready",
      "Late",
      "Editing",
      "Offer expired",
      "Paused",
      "Left",
      "Removed",
    ]);
    const counts = STATUS_FILTERS.map(
      (status) => roster.filter((person) => matchesStatus(person, status)).length,
    );
    expect(counts).toEqual([1, 1, 2, 1, 1, 1, 0]);
    expect(roster.filter((person) => matchesStatus(person, "all"))).toHaveLength(roster.length);
    expect(
      roster
        .filter((person) => matchesStatus(person, "Offer expired"))
        .map((person) => person.displayName),
    ).toEqual(["Expired"]);
  });

  it("writes the derived status and the role to the CSV", () => {
    const csv = peopleCsv(roster, "Europe/Stockholm");
    const lines = csv.split("\n");
    expect(lines[0]).toBe('"Person","Role","Status","Claim cap","Timezone","Joined"');
    expect(lines).toContain(
      '"Fill","Fill-in","Editing","at most 20","Europe/Stockholm","16 Nov 2026"',
    );
    expect(lines).toContain(
      '"Expired","Participant","Offer expired","at most 20","Europe/Stockholm","16 Nov 2026"',
    );
    expect(lines).toContain(
      '"Late","Participant","Late","at most 20","Europe/Stockholm","16 Nov 2026"',
    );
  });
});
