import { countOf } from "../../i18n";
import type { RoundRow } from "../../types";

type Cell = RoundRow["cells"][number];

const labels: Record<Exclude<Cell, "planned">, [string, string]> = {
  submitted: ["submitted", "submitted"],
  working: ["working", "working"],
  offered: ["offered", "offered"],
  gap: ["gap", "gaps"],
};

export function roundLabel(round: number): string {
  return `R${String(round).padStart(2, "0")}`;
}

/** The text status of one round: "9/12 · 2 working · 1 gap". */
export function roundCounts(row: RoundRow): string {
  if (row.kind === "seed") {
    return countOf(row.cells.length, "seed");
  }
  const count = (cell: Cell) => row.cells.filter((item) => item === cell).length;
  const parts = [`${count("submitted")}/${row.cells.length}`];
  for (const cell of ["working", "offered", "gap"] as const) {
    const value = count(cell);
    if (value > 0) {
      parts.push(countOf(value, labels[cell][0], labels[cell][1]));
    }
  }
  // D-123: a late file counts; the host sees how many came late.
  if (row.late) {
    parts.push(`${row.late} late`);
  }
  return parts.join(" · ");
}

function Bar({ row }: { row: RoundRow }) {
  return (
    <span className="round-bar" aria-hidden="true">
      {row.cells.map((cell, index) => (
        <span key={index} className={`round-cell round-cell--${cell}`} />
      ))}
    </span>
  );
}

export function RoundRows({
  rows,
  revealState,
}: {
  rows: RoundRow[];
  revealState: "planned" | "current" | "done";
}) {
  const visible: RoundRow[] = [];
  const planned: RoundRow[] = [];
  for (const row of rows) {
    if (row.state === "planned") {
      planned.push(row);
    } else {
      visible.push(row);
    }
  }
  const firstPlanned = planned[0];
  const lastPlanned = planned[planned.length - 1];
  return (
    <div>
      <ol className="rounds__list">
        {/* Column names for sighted hosts; each row already says its status. */}
        <li className="round-row round-row--head" aria-hidden="true">
          <span>Round</span>
          <span>Tracks</span>
          <span className="round-row__counts">Status</span>
        </li>
        {visible.map((row) => (
          <li
            key={row.round}
            className={`round-row round-row--${row.state}`}
            aria-current={row.state === "current" ? "step" : undefined}
          >
            <span className="round-row__label code">
              {roundLabel(row.round)}
              {row.kind === "seed" ? " SEEDS" : ""}
            </span>
            <Bar row={row} />
            <span className="round-row__counts">
              <span className="visually-hidden">
                {row.state === "current" ? "Current round. " : "Done. "}
              </span>
              {roundCounts(row)}
            </span>
          </li>
        ))}
        {firstPlanned && lastPlanned ? (
          <li className="round-row round-row--planned">
            <span className="round-row__label code">
              {firstPlanned === lastPlanned
                ? roundLabel(firstPlanned.round)
                : `${roundLabel(firstPlanned.round)}–${roundLabel(lastPlanned.round)}`}
            </span>
            <span className="round-row__planned">planned</span>
            <span className="round-row__counts" aria-hidden="true" />
          </li>
        ) : null}
        <li className={`round-row round-row--${revealState}`}>
          <span className="round-row__label code">REVEAL</span>
          <span className="round-row__planned">
            {revealState === "done"
              ? "The album is public"
              : revealState === "current"
                ? "Ready when you are"
                : "After the final round"}
          </span>
          <span className="round-row__counts">
            {revealState === "done" ? "Published" : revealState === "current" ? "Ready" : "Planned"}
          </span>
        </li>
      </ol>
      <ul className="round-legend" aria-label="Cell legend">
        {(["submitted", "working", "offered", "gap"] as const).map((cell) => (
          <li key={cell}>
            <span className={`round-cell round-cell--${cell}`} aria-hidden="true" />
            {labels[cell][0].charAt(0).toUpperCase() + labels[cell][0].slice(1)}
          </li>
        ))}
      </ul>
    </div>
  );
}
