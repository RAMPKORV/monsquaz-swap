// One plain line for the mission-control header. No status pills.
//
// The line names the phase and the next moment that matters. R1 is the seed
// round; R2..RN are exchanges. The event phase is explicit in the host DTO, so
// "seed complete before R2" never reads as "not started".

import type { EventSummary } from "../../types";
import { formatInstant, formatRelative, nowSecs } from "../../format";

export function roundName(round: number): string {
  return `R${String(round).padStart(2, "0")}`;
}

export function missionPhaseLine(
  event: EventSummary,
  timezone?: string,
): string {
  const relative = (at: number) => formatRelative(at);
  const instant = (at: number) => formatInstant(at, timezone);
  switch (event.phase) {
    case "setup":
      return "Setup · open the seed round when the pack is ready";
    case "seed-round":
      if (!event.seedDeadlineAt) {
        return "Seed round is open";
      }
      return event.seedDeadlineAt <= nowSecs()
        ? `Seed round closed ${instant(event.seedDeadlineAt)} (${relative(event.seedDeadlineAt)})`
        : `Seed round closes ${instant(event.seedDeadlineAt)} (${relative(event.seedDeadlineAt)})`;
    case "seed-complete":
      return `${roundName(1)} complete · next ${roundName(2)}`;
    case "exchange-round":
      if (!event.roundDeadlineAt) {
        return `${roundName(event.round)} is open`;
      }
      return event.roundDeadlineAt <= nowSecs()
        ? `${roundName(event.round)} closed ${instant(event.roundDeadlineAt)} (${relative(event.roundDeadlineAt)})`
        : `${roundName(event.round)} closes ${instant(event.roundDeadlineAt)} (${relative(event.roundDeadlineAt)})`;
    case "between-rounds": {
      const next = event.nextRound ?? event.round + 1;
      return `${roundName(event.round)} complete · next ${roundName(next)}`;
    }
    case "rounds-complete":
      return "All rounds complete · the reveal is ready";
    case "paused":
      return "Paused · no deadline runs";
    case "revealed":
      return "Reveal published";
  }
}

/** The calm line when the decision queue is empty. */
export function quietLine(event: EventSummary, timezone?: string): string {
  const instant = (at: number) => formatInstant(at, timezone);
  switch (event.phase) {
    case "seed-round":
      return event.seedDeadlineAt
        ? `Nothing needs you. The seed round closes ${instant(event.seedDeadlineAt)}.`
        : "Nothing needs you. The seed round is open.";
    case "exchange-round":
      return event.roundDeadlineAt
        ? `Nothing needs you. ${roundName(event.round)} closes ${instant(event.roundDeadlineAt)}.`
        : `Nothing needs you. ${roundName(event.round)} is open.`;
    case "between-rounds":
      return `Nothing needs you. ${roundName(event.nextRound ?? event.round + 1)} is ready when you are.`;
    case "rounds-complete":
      return "Nothing needs you. The reveal is ready when you are.";
    case "paused":
      return "Nothing needs you. The event is paused.";
    case "revealed":
      return "Nothing needs you. The reveal is published.";
    case "seed-complete":
      return `Nothing needs you. ${roundName(1)} is complete and ${roundName(2)} can open.`;
    case "setup":
      return "Nothing needs you. Open the seed round when the pack is ready.";
  }
}
