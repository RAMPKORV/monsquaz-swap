import { describe, expect, it } from "vitest";
import type { PersonRow } from "./types";
import {
  STATUS_FILTERS,
  STATUS_LEGEND,
  matchesStatus,
  peopleCsv,
  shownStatus,
  statusCounts,
  statusLegend,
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
    expiryCount: 0,
    late: false,
    holding: null,
    nudge: { allowed: false, reason: "No turn is due now.", lastAt: null },
    ...over,
  };
}

// One person in each state the roster can show.
const roster: PersonRow[] = [
  row({ id: "ready", displayName: "Ready" }),
  row({
    id: "done",
    displayName: "Done",
    submitted: {
      trackCode: "SQ1D2A",
      roundNo: 3,
      state: "Submitted",
      dueAt: null,
      lateAddedByHost: false,
    },
  }),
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
  row({ id: "expired", displayName: "Expired", expiryCount: 2 }),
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
    // R1 #11: a person who submitted and a person with no turn read apart.
    expect(roster.map(shownStatus)).toEqual([
      "Waiting for a turn",
      "Submitted",
      "Paused",
      "Late",
      "Editing",
      // D-117: an expired offer is not a status.
      "Waiting for a turn",
      "Left",
      "Editing",
    ]);
  });

  it("counts the derived statuses, never the stored one", () => {
    // The engine gives a fill-in one role total and never adds it to active
    // or editing; the fallback must agree.
    expect(statusCounts(roster)).toEqual({
      active: 6,
      ready: 3,
      paused: 1,
      late: 1,
      editing: 1,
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
    expect(STATUS_LEGEND["Waiting for a turn"]).not.toBe(STATUS_LEGEND.Submitted);
    expect(Object.values(STATUS_LEGEND).join(" ")).not.toContain("due now");
  });

  // R10 #2: after the reveal the legend must not say a left person can return.
  it("closes the Left legend after the reveal", () => {
    expect(statusLegend(false).Left).toBe(STATUS_LEGEND.Left);
    expect(statusLegend(true).Left).toContain("nobody can return");
    expect(statusLegend(true).Left).not.toContain("asked back");
  });

  it("gives every status one tone", () => {
    expect(STATUS_FILTERS.map(statusTone)).toEqual([
      "neutral",
      "neutral",
      "warn",
      "info",
      "warn",
      "muted",
      "muted",
    ]);
  });

  it("offers every derived status as a filter and selects it", () => {
    expect(STATUS_FILTERS).toEqual([
      "Waiting for a turn",
      "Submitted",
      "Late",
      "Editing",
      "Paused",
      "Left",
      "Removed",
    ]);
    const counts = STATUS_FILTERS.map(
      (status) => roster.filter((person) => matchesStatus(person, status)).length,
    );
    expect(counts).toEqual([2, 1, 1, 2, 1, 1, 0]);
    expect(roster.filter((person) => matchesStatus(person, "all"))).toHaveLength(roster.length);
  });

  it("writes the derived status and the role to the CSV", () => {
    const csv = peopleCsv(roster, "Europe/Stockholm");
    const lines = csv.split("\n");
    expect(lines[0]).toBe('"Person","Role","Status","Claim cap","Joined"');
    expect(lines).toContain('"Fill","Fill-in","Editing","at most 20","16 Nov 2026"');
    expect(lines).toContain(
      '"Expired","Participant","Waiting for a turn","at most 20","16 Nov 2026"',
    );
    expect(lines).toContain('"Late","Participant","Late","at most 20","16 Nov 2026"');
  });
});
