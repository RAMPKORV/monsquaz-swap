// One plain line for the mission-control header. No status pills.
//
// The line names the phase and the next moment that matters. R1 is the seed
// round; R2..RN are exchanges. The event phase is explicit in the host DTO, so
// "seed complete before R2" never reads as "not started".

import type { AsyncOverview, EventSummary } from "../../types";
import { formatInstant, formatRelative, nowSecs } from "../../format";
import { countOf, messages } from "../../i18n";

/** What the host uploads for the pack type (D-044). */
export function packNoun(packType: EventSummary["packType"]): string {
  return packType === "Reference track" ? "reference track" : "starter pack";
}

/** How a participant makes a seed for the pack type, with a leading space. */
export function packMake(packType: EventSummary["packType"]): string {
  switch (packType) {
    case "None":
      return "";
    case "Samples only":
      return " with the starter pack samples";
    case "Reference track":
      return " in the style of the reference track";
    default:
      return " from the starter pack";
  }
}

/** The round in prose. The round grid alone uses the short R01 code. */
export function roundName(round: number): string {
  return `Round ${round}`;
}

/** What the join card may offer, derived from the event state (never a literal). */
export type JoinCardCopy = {
  /** A person can join and send a seed now. */
  open: boolean;
  /** The state word in the card header. */
  meta: string;
  /** Step 3, or null when seed intake has closed. */
  seedStep: string | null;
  /** The line that replaces the seed step, when intake has closed. */
  note: string | null;
  /** The state word and its note, for one-line assertions. */
  headline: string;
};

/**
 * The join card state. Seed intake closes on the seed deadline, on the roster
 * lock, and when every expected seed is in. A closed card never sells a join.
 */
export function joinCard(event: EventSummary): JoinCardCopy {
  const card = (
    meta: string,
    note: string | null,
    seedStep: string | null,
  ): JoinCardCopy => ({
    open: seedStep !== null,
    meta,
    seedStep,
    note,
    headline: [meta, note ?? ""].filter(Boolean).join(" "),
  });
  if (event.phase === "setup" || (!event.seedRoundOpen && event.phase === "seed-round")) {
    return card("Joining has not opened", "Open the seed round to start intake.", null);
  }
  if (event.phase !== "seed-round") {
    return card(
      "Joining is closed",
      "The roster is locked. Nobody can join now.",
      null,
    );
  }
  if (event.seedDeadlineAt !== null && event.seedDeadlineAt <= nowSecs()) {
    // The chip reads the same state as the live close action, so it never
    // says "Joining is closed" beside "Close joining" (MSW-252).
    // The card names a late seed only when one waits (MSW-236).
    return card(
      "Seed deadline passed",
      event.lateSeedCount > 0
        ? `Seed intake is closed. ${countOf(event.lateSeedCount, "late seed")} ${
            event.lateSeedCount === 1 ? "waits" : "wait"
          } for your decision.`
        : "Seed intake is closed. Close joining when you are ready.",
      null,
    );
  }
  if (allSeedsIn(event)) {
    return card(
      "Every seed is in",
      "Every expected seed is in. Close joining to lock the roster.",
      null,
    );
  }
  return card("Joining is open", null, messages.join.seedLabel);
}

/** The close action is live exactly while the join phase is open. */
export function canCloseJoin(event: EventSummary): boolean {
  return event.stage === "Join phase" && event.seedRoundOpen;
}

/** Every expected seed is in: the people without a track count is zero. */
export function allSeedsIn(event: EventSummary): boolean {
  const expectedSeeders = Math.max(0, event.participants - event.fillIns);
  return expectedSeeders > 0 && event.seeded >= expectedSeeders;
}

export function missionPhaseLine(
  event: EventSummary,
  timezone?: string,
  overview?: AsyncOverview | null,
): string {
  const relative = (at: number) => formatRelative(at);
  const instant = (at: number) => formatInstant(at, timezone);
  if (event.mode === "Async") {
    if (event.phase === "setup") {
      return event.packNeeded && !event.packId
        ? `Setup · upload the ${packNoun(event.packType)} to open seed intake`
        : "Setup · open seed intake";
    }
    if (event.phase === "seed-round" && event.seedDeadlineAt) {
      return event.seedDeadlineAt <= nowSecs()
        ? `Async seed intake closed ${instant(event.seedDeadlineAt)}${
            event.lateSeedCount > 0
              ? ` · ${countOf(event.lateSeedCount, "late seed")} ${
                  event.lateSeedCount === 1 ? "waits" : "wait"
                } for the host`
              : ""
          }`
        : `Async seed intake closes ${instant(event.seedDeadlineAt)} (${relative(event.seedDeadlineAt)})`;
    }
    if (overview) {
      return `Queue · wave ${overview.nextWave} · next release ${instant(overview.nextReleaseAt)}`;
    }
    return "Queue";
  }
  switch (event.phase) {
    case "setup":
      return event.packNeeded
        ? `Setup · open the seed round when the ${packNoun(event.packType)} is ready`
        : "Setup · open the seed round";
    case "seed-round":
      if (!event.seedDeadlineAt) {
        return "Seed round is open";
      }
      return event.seedDeadlineAt <= nowSecs()
        ? `Seed deadline passed ${instant(event.seedDeadlineAt)} (${relative(event.seedDeadlineAt)}) · ${
            event.lateSeedCount > 0
              ? `${countOf(event.lateSeedCount, "late seed")} ${
                  event.lateSeedCount === 1 ? "waits" : "wait"
                } for the host`
              : "close joining when you are ready"
          }`
        : `Seed round closes ${instant(event.seedDeadlineAt)} (${relative(event.seedDeadlineAt)})`;
    case "seed-complete":
      return `${roundName(1)} complete · ${roundName(2)} is ready`;
    case "exchange-round":
      if (!event.roundDeadlineAt) {
        return `${roundName(event.round)} is open`;
      }
      // The overdue decision sits in the next step. The line never names a
      // control that is not on the screen (MSW-236).
      return event.roundDeadlineAt <= nowSecs()
        ? `${roundName(event.round)} deadline passed ${instant(event.roundDeadlineAt)} (${relative(event.roundDeadlineAt)})`
        : `${roundName(event.round)} closes ${instant(event.roundDeadlineAt)} (${relative(event.roundDeadlineAt)})`;
    case "between-rounds": {
      const next = event.nextRound ?? event.round + 1;
      return `${roundName(event.round)} complete · ${roundName(next)} is ready`;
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
    if (event.phase === "setup") {
      return event.packNeeded && !event.packId
        ? `Upload the ${packNoun(event.packType)} to open seed intake.`
        : "Choose the seed deadline, then open seed intake.";
    }
    if (event.phase === "seed-round" && event.seedDeadlineAt) {
      return `Nothing needs you. Seed intake closes ${instant(event.seedDeadlineAt)}.`;
    }
    return overview
      ? `Nothing needs you. Wave ${overview.nextWave} releases ${instant(overview.nextReleaseAt)}.`
      : "Nothing needs you. The queue is open.";
  }
  switch (event.phase) {
    case "seed-round":
      return event.seedDeadlineAt
        ? event.seedDeadlineAt <= nowSecs()
          ? event.lateSeedCount > 0
            ? `Nothing needs you. The seed deadline passed; ${countOf(event.lateSeedCount, "late seed")} ${
                event.lateSeedCount === 1 ? "waits" : "wait"
              } for you.`
            : "Nothing needs you. The seed deadline passed; close joining when you are ready."
          : `Nothing needs you. The seed round closes ${instant(event.seedDeadlineAt)}.`
        : "Nothing needs you. The seed round is open.";
    case "exchange-round":
      return event.roundDeadlineAt
        ? event.roundDeadlineAt <= nowSecs()
          ? `Nothing needs you. ${roundName(event.round)} is past its deadline.`
          : `Nothing needs you. ${roundName(event.round)} closes ${instant(event.roundDeadlineAt)}.`
        : `Nothing needs you. ${roundName(event.round)} is open.`;
    case "between-rounds":
      return `${roundName(event.nextRound ?? event.round + 1)} is ready. Open it when you are.`;
    case "rounds-complete":
      return "Every round is complete. Reveal the event when you are.";
    case "paused":
      return "Nothing needs you. The event is paused.";
    case "revealed":
      return "Nothing needs you. The reveal is published.";
    case "seed-complete":
      return `${roundName(1)} is complete. Open ${roundName(2)} when you are.`;
    case "setup":
      if (!event.packNeeded) {
        return "Choose the seed deadline, then open R01.";
      }
      return event.packId
        ? `The ${packNoun(event.packType)} is ready. Choose the seed deadline, then open Round 1.`
        : `Upload the ${packNoun(event.packType)}.`;
  }
}

const gapReasonLabels: Record<string, string> = {
  "not offered": "Not offered yet",
  expired: "Expired",
  "claim cap": "Claim cap reached",
  "skipped before claim": "Skipped before claim",
};

/** The exposed and offered pairs, beside the possible count. */
export function pairsLine(overview: AsyncOverview): string {
  return `${overview.exposedPairs} exposed · ${overview.offeredPairs} offered of ${overview.possiblePairs} possible.`;
}

/** The async coverage gap line. One reason that covers every gap needs no count. */
export function gapLine(overview: AsyncOverview): string {
  const head = `${overview.gapCount} pairs wait for an offer.`;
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
