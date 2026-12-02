import { formatDate } from "./format";
import type { PersonRow } from "./types";

/**
 * The one status the participant surfaces show. The stored status is Ready
 * while the person is late, editing, or has an expired offer, so the view,
 * the counts, the filter, and the CSV export all read this function.
 */
export type ShownStatus =
  "Ready" | "Paused" | "Late" | "Editing" | "Offer expired" | "Left" | "Removed";

/** Late, Editing, and Offer expired come before a plain Ready. */
export function shownStatus(row: PersonRow): ShownStatus {
  if (row.status !== "Ready") {
    return row.status;
  }
  if (row.late) {
    return "Late";
  }
  if (row.holding) {
    return "Editing";
  }
  return row.expiryStrikes > 0 ? "Offer expired" : "Ready";
}

/** The status filter options, in the order the people view reads. */
export const STATUS_FILTERS: readonly ShownStatus[] = [
  "Ready",
  "Late",
  "Editing",
  "Offer expired",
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
  expired: number;
  gone: number;
  /** People whose role is Fill-in. Their held turn also counts as editing. */
  fillIns: number;
};

/**
 * The legend for the status the view shows. Each definition must say what makes
 * that status different from the other six.
 */
export const STATUS_LEGEND: Record<ShownStatus, string> = {
  Ready: "available for the next offer.",
  Paused: "the host paused their offers.",
  Late: "holds a turn past its due time.",
  Editing: "holds a turn now.",
  "Offer expired": "their last offer expired without an answer.",
  Left: "left the event and can be asked back.",
  Removed: "the host removed them from the event.",
};

/** The chip tone for each shown status. One place, so the table never drifts. */
export type PeopleTone = "neutral" | "info" | "warn" | "muted";

export function statusTone(status: ShownStatus): PeopleTone {
  // "Ready" is a resting state, not an action: neutral text, no green
  // (visual review, cycle 5; design rule 13 amended).
  if (status === "Ready") {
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
    expired: 0,
    gone: 0,
    fillIns: 0,
  };
  for (const row of rows) {
    // A fill-in holds real turns, so its shown status counts like any other.
    // The role total stays separate, and it never changes the status.
    if (row.role === "Fill-in") {
      counts.fillIns += 1;
    }
    switch (shownStatus(row)) {
      case "Ready":
        counts.active += 1;
        counts.ready += 1;
        break;
      case "Paused":
        counts.active += 1;
        counts.paused += 1;
        break;
      case "Late":
        counts.active += 1;
        counts.late += 1;
        break;
      case "Editing":
        counts.active += 1;
        counts.editing += 1;
        break;
      case "Offer expired":
        counts.active += 1;
        counts.expired += 1;
        break;
      default:
        counts.gone += 1;
    }
  }
  return counts;
}

function csvCell(value: string): string {
  return `"${value.replace(/"/g, '""')}"`;
}

/** The people CSV uses the same status the view shows. */
export function peopleCsv(rows: PersonRow[], timezone?: string, capLimit = 20): string {
  const header = ["Person", "Role", "Status", "Claim cap", "Timezone", "Joined"];
  const lines = rows.map((row) =>
    [
      row.displayName,
      row.role,
      shownStatus(row),
      `at most ${Math.min(row.maxHandoffs, capLimit)}`,
      row.timezone,
      formatDate(row.joinedAt, timezone),
    ]
      .map(csvCell)
      .join(","),
  );
  return [header.map(csvCell).join(","), ...lines].join("\n");
}
