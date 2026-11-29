// One plain line for the mission-control header. No status pills.
//
// The line names the phase and the next moment that matters. R1 is the seed
// round; R2..RN are exchanges. The event phase is explicit in the host DTO, so
// "seed complete before R2" never reads as "not started".

import type { AsyncOverview, EventSummary } from "../../types";
import { formatInstant, formatRelative, nowSecs } from "../../format";

/** The round in prose. The round grid alone uses the short R01 code. */
export function roundName(round: number): string {
  return `Round ${round}`;
}

export function missionPhaseLine(
  event: EventSummary,
  timezone?: string,
  overview?: AsyncOverview | null,
): string {
  const relative = (at: number) => formatRelative(at);
  const instant = (at: number) => formatInstant(at, timezone);
  if (event.mode === "Async") {
    if (event.phase === "seed-round" && event.seedDeadlineAt) {
      return event.seedDeadlineAt <= nowSecs()
        ? `Async seed intake closed ${instant(event.seedDeadlineAt)} · late seeds wait for the host`
        : `Async seed intake closes ${instant(event.seedDeadlineAt)} (${relative(event.seedDeadlineAt)})`;
    }
    if (overview) {
      return `Async queue · wave ${overview.nextWave} · next release ${instant(overview.nextReleaseAt)}`;
    }
    return "Async queue";
  }
  switch (event.phase) {
    case "setup":
      return "Setup · open the seed round when the pack is ready";
    case "seed-round":
      if (!event.seedDeadlineAt) {
        return "Seed round is open";
      }
      return event.seedDeadlineAt <= nowSecs()
        ? `Seed deadline passed ${instant(event.seedDeadlineAt)} (${relative(event.seedDeadlineAt)}) · late seeds wait for the host`
        : `Seed round closes ${instant(event.seedDeadlineAt)} (${relative(event.seedDeadlineAt)})`;
    case "seed-complete":
      return `${roundName(1)} complete · next ${roundName(2)}`;
    case "exchange-round":
      if (!event.roundDeadlineAt) {
        return `${roundName(event.round)} is open`;
      }
      return event.roundDeadlineAt <= nowSecs()
        ? `${roundName(event.round)} deadline passed ${instant(event.roundDeadlineAt)} (${relative(event.roundDeadlineAt)}) · the round stays open`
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
export function quietLine(
  event: EventSummary,
  timezone?: string,
  overview?: AsyncOverview | null,
): string {
  const instant = (at: number) => formatInstant(at, timezone);
  if (event.mode === "Async") {
    if (event.phase === "seed-round" && event.seedDeadlineAt) {
      return `Nothing needs you. Async seed intake closes ${instant(event.seedDeadlineAt)}.`;
    }
    return overview
      ? `Nothing needs you. Wave ${overview.nextWave} releases ${instant(overview.nextReleaseAt)}.`
      : "Nothing needs you. The async queue is open.";
  }
  switch (event.phase) {
    case "seed-round":
      return event.seedDeadlineAt
        ? event.seedDeadlineAt <= nowSecs()
          ? "Nothing needs you. The seed deadline passed; late seeds wait for you."
          : `Nothing needs you. The seed round closes ${instant(event.seedDeadlineAt)}.`
        : "Nothing needs you. The seed round is open.";
    case "exchange-round":
      return event.roundDeadlineAt
        ? event.roundDeadlineAt <= nowSecs()
          ? `Nothing needs you. ${roundName(event.round)} deadline passed; close the round when the work is in.`
          : `Nothing needs you. ${roundName(event.round)} closes ${instant(event.roundDeadlineAt)}.`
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
      return event.packId
        ? "The starter pack is ready. Choose the seed deadline, then open Round 1."
        : "Upload the starter pack.";
  }
}

const gapReasonLabels: Record<string, string> = {
  "not offered": "Not offered yet",
  expired: "Expired",
  "claim cap": "Claim cap reached",
  "skipped before claim": "Skipped before claim",
};

/** The async coverage gap line. One reason that covers every gap needs no count. */
export function gapLine(overview: AsyncOverview): string {
  const head = `${overview.gapCount} pairs are not exposed.`;
  const label = (reason: string) => gapReasonLabels[reason] ?? reason;
  const [only, ...rest] = overview.gapReasons;
  if (!only) {
    return head;
  }
  if (rest.length === 0 && only.count === overview.gapCount) {
    return `${head} ${label(only.reason)}.`;
  }
  return `${head} ${overview.gapReasons
    .map((gap) => `${label(gap.reason)}: ${gap.count}`)
    .join(" · ")}`;
}
