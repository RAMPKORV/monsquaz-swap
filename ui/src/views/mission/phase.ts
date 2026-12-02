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
  return `Round ${Math.max(1, round)}`;
}

/**
 * The exchange rounds after the seed round. The range is empty when the plan
 * has no exchange round, so "Rounds 2 to 1" can never render (MSW-253).
 */
export function exchangeRangeLine(totalRounds: number): string {
  if (totalRounds <= 0) {
    return "The later rounds are exchanges.";
  }
  const exchanges = totalRounds - 1;
  if (exchanges === 0) {
    return "There are no exchange rounds.";
  }
  if (exchanges === 1) {
    return "Round 2 is an exchange.";
  }
  return `Rounds 2 to ${totalRounds} are exchanges.`;
}

/** The tracks that will stay empty when the host opens the next step. */
export function emptyTracksLine(tracks: string[]): string | null {
  if (tracks.length === 0) {
    return null;
  }
  const named = tracks.map((code) => `Track ${code}`);
  const list =
    named.length === 1
      ? named[0]
      : `${named.slice(0, -1).join(", ")} and ${named[named.length - 1]}`;
  return `${list} will stay empty.`;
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
  if (event.phase === "paused") {
    // A paused event takes no seed. The participants are not fixed; the clock waits.
    return card("Joining is closed", "The event is paused.", null);
  }
  if (event.phase !== "seed-round") {
    return card(
      "Joining is closed",
      "The participants are fixed. Nobody can join now.",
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
        ? `${countOf(event.lateSeedCount, "late seed")} ${
            event.lateSeedCount === 1 ? "waits" : "wait"
          } for your decision.`
        : "Seed intake is closed.",
      null,
    );
  }
  if (allSeedsIn(event)) {
    // Every seed is in, but joining stays open until the host closes it: a
    // seventh person can still join, so the card must not say otherwise
    // (cold-start review, cycle 5).
    return card(
      "Every seed is in",
      "Every expected seed is in. Joining stays open until you close it.",
      messages.join.seedLabel,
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
    if (event.phase === "paused") {
      return "Paused · no deadline runs";
    }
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
      return `Queue · batch ${overview.nextWave} · next release ${instant(overview.nextReleaseAt)}`;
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
      const next = event.nextRound ?? Math.max(1, event.round) + 1;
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

/**
 * The compact event timeline: the phases with the real times they turn
 * (MSW-240). Every time comes from the same event snapshot as the chips, so
 * the line never disagrees with the header.
 */
export function timelineLine(
  event: EventSummary,
  timezone?: string,
): string | null {
  const instant = (at: number) => formatInstant(at, timezone);
  const parts: string[] = [];
  if (event.phase === "paused") {
    return "Paused · every time is on hold until you resume.";
  }
  if (event.mode === "Async") {
    // Async has one queue and one release time. A wave is not a round.
    if (event.seedDeadlineAt !== null) {
      parts.push(
        event.seedDeadlineAt <= nowSecs()
          ? `Seed intake closed ${instant(event.seedDeadlineAt)}`
          : `Seed intake closes ${instant(event.seedDeadlineAt)}`,
      );
    } else if (event.seedRoundOpen) {
      parts.push("Seed intake is open");
    }
    if (event.revealEstimateAt !== null) {
      parts.push(`Reveal about ${instant(event.revealEstimateAt)}`);
    }
    return parts.length > 0 ? parts.join(" · ") : null;
  }
  if (event.seedDeadlineAt !== null) {
    parts.push(
      event.seedDeadlineAt <= nowSecs()
        ? `Seed round closed ${instant(event.seedDeadlineAt)}`
        : `Seed round closes ${instant(event.seedDeadlineAt)}`,
    );
  } else if (event.seedRoundOpen) {
    parts.push("Seed round is open");
  }
  if (event.phase === "exchange-round" && event.roundDeadlineAt !== null) {
    parts.push(
      `${roundName(event.round)} ${
        event.roundDeadlineAt <= nowSecs() ? "closed" : "closes"
      } ${instant(event.roundDeadlineAt)}`,
    );
  } else if (event.nextRound !== null) {
    parts.push(`${roundName(event.nextRound)} opens next`);
  }
  if (event.revealEstimateAt !== null) {
    parts.push(`Reveal about ${instant(event.revealEstimateAt)}`);
  }
  return parts.length > 0 ? parts.join(" · ") : null;
}

/** The calm line when the decision queue is empty. */
export function quietLine(
  event: EventSummary,
  timezone?: string,
  overview?: AsyncOverview | null,
): string {
  const instant = (at: number) => formatInstant(at, timezone);
  if (event.mode === "Async") {
    if (event.phase === "paused") {
      return "Nothing needs you. The event is paused.";
    }
    if (event.phase === "setup") {
      return event.packNeeded && !event.packId
        ? `Upload the ${packNoun(event.packType)} to open seed intake.`
        : "Choose the seed deadline, then open seed intake.";
    }
    if (event.phase === "seed-round" && event.seedDeadlineAt) {
      return `Nothing needs you. Seed intake closes ${instant(event.seedDeadlineAt)}.`;
    }
    return overview
      ? `Nothing needs you. Batch ${overview.nextWave} releases ${instant(overview.nextReleaseAt)}.`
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
      return `${roundName(event.nextRound ?? Math.max(1, event.round) + 1)} is ready. Open it when you are.`;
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

/** The seed track count with its target, or the fact that none is set. */
export function seedTracksLine(overview: AsyncOverview): string {
  return overview.expectedSongs == null
    ? `${overview.tracks} · no target set`
    : `${overview.tracks} of ${overview.expectedSongs}`;
}

/** Plain counts: claims taken, offers out, and claims still reachable. */
export function pairsLine(overview: AsyncOverview): string {
  const waiting = overview.waitingClaims;
  return `${overview.exposedPairs} ${
    overview.exposedPairs === 1 ? "claim" : "claims"
  }, ${overview.offeredPairs} ${
    overview.offeredPairs === 1 ? "offer" : "offers"
  } out, ${waiting} waiting.`;
}

/**
 * The async coverage line. Both queue lines read `waitingClaims`, so a leaver
 * changes both or neither (MSW-285).
 */
export function gapLine(overview: AsyncOverview): string {
  const waiting = overview.waitingClaims;
  const head = `${waiting} ${
    waiting === 1 ? "claim waits" : "claims wait"
  } for an offer.`;
  const open =
    overview.gapCount > waiting
      ? ` ${overview.gapCount} ${
          overview.gapCount === 1 ? "pair is" : "pairs are"
        } still open.`
      : "";
  const label = (reason: string) => gapReasonLabels[reason] ?? reason;
  const [only, ...rest] = overview.gapReasons;
  if (!only) {
    return `${head}${open}`;
  }
  if (rest.length === 0 && only.count === overview.gapCount) {
    return `${head}${open} ${label(only.reason)}.`;
  }
  return `${head}${open} ${overview.gapReasons
    .map((gap) => `${label(gap.reason)}: ${gap.count}`)
    .join(" · ")}`;
}
