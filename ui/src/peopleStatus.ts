import { formatDate } from "./format";
import type { PersonRow } from "./types";

/**
 * The one status the participant surfaces show. The stored status is Ready
 * while the person is late, editing, or has an expired offer, so the view,
 * the counts, the filter, and the CSV export all read this function.
 */
export type ShownStatus =
  "Submitted" | "Waiting for a turn" | "Paused" | "Late" | "Editing" | "Left" | "Removed";

/**
 * Late and Editing come before a resting status. D-117: an expired offer is
 * not a status; it only lowers fill-in priority. A resting
 * person either submitted this turn or waits for one, and the two read
 * differently (R1 #11).
 */
export function shownStatus(row: PersonRow): ShownStatus {
  if (row.status === "Paused" || row.status === "Left" || row.status === "Removed") {
    return row.status;
  }
  if (row.late) {
    return "Late";
  }
  if (row.holding) {
    return "Editing";
  }
  if (row.submitted) {
    return "Submitted";
  }
  return "Waiting for a turn";
}

/** The status filter options, in the order the people view reads. */
export const STATUS_FILTERS: readonly ShownStatus[] = [
  "Waiting for a turn",
  "Submitted",
  "Late",
  "Editing",
  "Paused",
  "Left",
  "Removed",
];

export function matchesStatus(row: PersonRow, filter: string): boolean {
  return filter === "all" || shownStatus(row) === filter;
}

export type StatusCounts = {
  /** People who are not left or removed. A fill-in counts as active. */
  active: number;
  ready: number;
  paused: number;
  late: number;
  editing: number;
  gone: number;
  /** People whose role is Fill-in. Their held turn also counts as editing. */
  fillIns: number;
};

/**
 * The legend for the status the view shows. Each definition must say what makes
 * that status different from the other six.
 */
export const STATUS_LEGEND: Record<ShownStatus, string> = {
  "Waiting for a turn": "has no turn now and can get the next offer.",
  Submitted: "sent the file for this turn. You can replace it until the track moves.",
  Paused: "the host paused their offers.",
  Late: "holds a turn past its due time.",
  Editing: "holds a turn now.",
  Left: "left the event and can be asked back.",
  Removed: "the host removed them from the event.",
};

/**
 * The legend for this event. After the reveal the engine refuses a restore, so
 * the Left line must not promise that the host can ask the person back.
 */
export function statusLegend(revealed: boolean): Record<ShownStatus, string> {
  if (!revealed) {
    return STATUS_LEGEND;
  }
  return {
    ...STATUS_LEGEND,
    Left: "left the event. The event is revealed, so nobody can return.",
  };
}

/** The chip tone for each shown status. One place, so the table never drifts. */
export type PeopleTone = "neutral" | "info" | "warn" | "muted";

export function statusTone(status: ShownStatus): PeopleTone {
  // A resting state is not an action: neutral text, no green
  // (visual review, cycle 5; design rule 13 amended).
  if (status === "Waiting for a turn" || status === "Submitted") {
    return "neutral";
  }
  if (status === "Editing") {
    return "info";
  }
  if (status === "Left" || status === "Removed") {
    return "muted";
  }
  return "warn";
}

export function statusCounts(rows: PersonRow[]): StatusCounts {
  const counts: StatusCounts = {
    active: 0,
    ready: 0,
    paused: 0,
    late: 0,
    editing: 0,
    gone: 0,
    fillIns: 0,
  };
  for (const row of rows) {
    const status = shownStatus(row);
    if (status === "Left" || status === "Removed") {
      counts.gone += 1;
      continue;
    }
    // The engine gives a fill-in one role total and never adds it to the
    // active, ready, or editing counts. This fallback must agree.
    if (row.role === "Fill-in") {
      counts.fillIns += 1;
      continue;
    }
    counts.active += 1;
    switch (status) {
      case "Waiting for a turn":
      case "Submitted":
        counts.ready += 1;
        break;
      case "Paused":
        counts.paused += 1;
        break;
      case "Late":
        counts.late += 1;
        break;
      case "Editing":
        counts.editing += 1;
        break;
    }
  }
  return counts;
}

function csvCell(value: string): string {
  // A leading =, +, -, or @ is a formula to a spreadsheet.
  const safe = /^[=+\-@]/.test(value) ? `'${value}` : value;
  return `"${safe.replace(/"/g, '""')}"`;
}

/** The people CSV uses the same status the view shows. */
export function peopleCsv(rows: PersonRow[], timezone?: string, capLimit = 20): string {
  // D-117: no participant timezone. The event zone formats the join date.
  const header = ["Person", "Role", "Status", "Claim cap", "Joined"];
  const lines = rows.map((row) =>
    [
      row.displayName,
      row.role,
      shownStatus(row),
      `at most ${Math.min(row.maxHandoffs, capLimit)}`,
      formatDate(row.joinedAt, timezone),
    ]
      .map(csvCell)
      .join(","),
  );
  return [header.map(csvCell).join(","), ...lines].join("\n");
}
