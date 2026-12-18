// One plain line for the mission-control header. No status pills.
//
// The line names the phase and the next moment that matters. D-116: Round 1
// is a normal round that makes the first tracks. The event phase is explicit in the host DTO, so
// "seed complete before R2" never reads as "not started".

import type { QueueOverview, EventSummary } from "../../types";
import { formatInstant, formatRelative, nowSecs } from "../../format";
import { countOf, joinSeedLine } from "../../i18n";
import { capital } from "../../trackNames";

/** D-117: one pack kind. The host uploads a starter pack, or none. */
export function packNoun(): string {
  return "starter pack";
}

/** How a participant makes a seed, with a leading space. */
export function packMake(hasPack: boolean): string {
  return hasPack ? " from the starter pack" : "";
}

/** The round in prose. The round grid alone uses the short R01 code. */
export function roundName(round: number): string {
  return `Round ${Math.max(1, round)}`;
}

/**
 * D-116: Round 1 makes the first tracks and the later rounds pass them on.
 * The range is empty when the plan has one round, so "Rounds 2 to 1" can
 * never render (MSW-253).
 */
export function passOnLine(totalRounds: number): string {
  const first = "Round 1 makes the first tracks";
  if (totalRounds <= 0) {
    return `${first}; the later rounds pass them on.`;
  }
  if (totalRounds === 1) {
    return `${first}.`;
  }
  if (totalRounds === 2) {
    return `${first}; Round 2 passes them on.`;
  }
  return `${first}; Rounds 2 to ${totalRounds} pass them on.`;
}

/** D-118: Round 1 uses the round length, so the default is never in the past. */
export function nextSeedDeadline(roundWindowHours: number): number {
  return Math.floor(nowSecs()) + Math.max(1, roundWindowHours) * 60 * 60;
}

/**
 * The deadline that ends joining. D-115/D-116: a queue event has joining, not
 * a seed round, so it names the joining deadline.
 */
export function deadlineNoun(event: Pick<EventSummary, "mode">): string {
  return event.mode === "Queue" ? "joining deadline" : "Round 1 deadline";
}

/** R2 S11: a passed deadline asks the host to close the step (D-122). */
function deadlinePassedLine(event: EventSummary): string {
  return `The ${deadlineNoun(event)} passed. ${closeLabel(event)} when you are ready.`;
}

/** True when joining is open and its deadline is in the past. */
export function seedDeadlinePassed(event: EventSummary): boolean {
  return (
    event.phase === "seed-round" &&
    event.seedDeadlineAt !== null &&
    event.seedDeadlineAt <= nowSecs()
  );
}

/**
 * The tracks that will stay empty when the host opens the next step. Each
 * label is the host name of a track, such as "Mira's seed" (D-113).
 */
export function emptyTracksLine(tracks: string[]): string | null {
  if (tracks.length === 0) {
    return null;
  }
  const list =
    tracks.length === 1
      ? tracks[0]!
      : `${tracks.slice(0, -1).join(", ")} and ${tracks[tracks.length - 1]}`;
  return `${capital(list)} will stay empty.`;
}

/** What the join card may offer, derived from the event state (never a literal). */
export type JoinCardCopy = {
  /** A person can join and send a seed now. */
  open: boolean;
  /** The state word in the card header. */
  meta: string;
  /** Step 3, or null when joining has closed. */
  seedStep: string | null;
  /** The line that replaces the seed step, when intake has closed. */
  note: string | null;
  /** The state word and its note, for one-line assertions. */
  headline: string;
  /** The line under the card title, when the state needs its own. */
  detail?: string;
};

/**
 * D-122: the host's close step. In rounds mode it ends Round 1, and joining
 * with it; the queue has no rounds, so it closes joining.
 */
export function closeLabel(event: Pick<EventSummary, "mode">): string {
  return event.mode === "Queue" ? "Close joining" : "Close Round 1";
}

/** The close step inside a sentence: "until you close Round 1". */
export function closeVerb(event: Pick<EventSummary, "mode">): string {
  return event.mode === "Queue" ? "close joining" : "close Round 1";
}

/**
 * The join card state. Seed intake closes on the seed deadline, on the roster
 * lock, and when every expected seed is in. A closed card never sells a join.
 */
export function joinCard(event: EventSummary): JoinCardCopy {
  const card = (
    meta: string,
    note: string | null,
    seedStep: string | null,
    open = seedStep !== null,
  ): JoinCardCopy => ({
    open,
    meta,
    seedStep,
    note,
    headline: [meta, note ?? ""].filter(Boolean).join(" "),
  });
  if (event.phase === "setup" || (!event.seedRoundOpen && event.phase === "seed-round")) {
    // People can sign up before Round 1 opens (owner rule, D-117 follow-up).
    // They get no seed ask yet: the bot writes when the round opens. R3 #8:
    // the card says what a sign-up does now, not "while joining is open".
    return {
      ...card(
        "Joining is open",
        `${countOf(event.participants, "person", "people")} signed up so far.`,
        null,
        true,
      ),
      detail: `People can sign up now. The bot writes to them ${
        event.mode === "Queue" ? "when you open joining" : "when Round 1 opens"
      }.`,
    };
  }
  if (event.phase === "paused") {
    // D-055: a paused signup still takes seeds; only the clock waits.
    return event.seedRoundOpen
      ? card("Joining is paused", "Seeds still arrive. The deadline waits.", null, true)
      : card("Joining is closed", "The event is paused.", null);
  }
  if (event.phase !== "seed-round") {
    return card("Joining is closed", "Nobody can join now.", null);
  }
  if (event.seedDeadlineAt !== null && event.seedDeadlineAt <= nowSecs()) {
    // The chip reads the same state as the live close action, so it never
    // says "Joining is closed" beside "Close joining" (MSW-252).
    // The card names a late seed only when one waits (MSW-236). The engine
    // takes a join until the host closes joining, and a seed sent now waits
    // for the host, so the card stays open (new-host review R1 #1).
    const late =
      event.lateSeedCount > 0
        ? `${countOf(event.lateSeedCount, "late seed")} ${
            event.lateSeedCount === 1 ? "waits" : "wait"
          } for your decision.`
        : "A seed sent now waits for your decision.";
    return card(
      `${capital(deadlineNoun(event))} passed`,
      `${late} People can still join until you ${closeVerb(event)}.`,
      // A seed sent now is judged by the host, not by the passed deadline.
      "Send it now: the host decides whether to add it.",
    );
  }
  if (allSeedsIn(event)) {
    // Every seed is in, but joining stays open until the host closes it: a
    // seventh person can still join, so the card must not say otherwise
    // (cold-start review, cycle 5).
    return card(
      "Every seed is in",
      "Every expected seed is in. Joining stays open until you close it.",
      joinSeedLine(event.hasPack, event.mode),
    );
  }
  return card("Joining is open", null, joinSeedLine(event.hasPack, event.mode));
}

/**
 * The Draft line: a person can join before Round 1 opens and hears from the
 * bot when it opens. The count says how many signed up so far.
 */
export function earlySignupLine(event: EventSummary): string {
  const when = event.mode === "Queue" ? "when you open joining" : "when Round 1 opens";
  return `People who join now hear from the bot ${when}. ${countOf(
    event.participants,
    "person",
    "people",
  )} signed up so far.`;
}

/** The close action is live exactly while the join phase is open. */
export function canCloseJoin(event: EventSummary): boolean {
  return event.stage === "Join phase" && event.seedRoundOpen;
}

/**
 * D-126: the host can stop a queue that has started, running or paused.
 * A paused signup has no queue to stop: its offers never began.
 */
export function canStopQueue(
  event: EventSummary | null | undefined,
  overview?: QueueOverview | null,
): boolean {
  return (
    event?.mode === "Queue" &&
    (event.stage === "Active" || event.stage === "Paused") &&
    !event.seedRoundOpen &&
    overview != null &&
    overview.done !== true &&
    overview.stopped !== true
  );
}

/**
 * D-126: the title window answer. The server judges at the pause clock, so a
 * present answer is the truth. An older snapshot without the flag falls back
 * to the wall clock only while the event is not paused.
 */
export function queueTitlePassed(
  event: EventSummary | null | undefined,
  overview?: QueueOverview | null,
): boolean {
  if (!overview) {
    return false;
  }
  return (
    overview.titlesPassed ??
    (event?.stage !== "Paused" && overview.titlesDueAt != null && overview.titlesDueAt <= nowSecs())
  );
}

/** Every expected seed is in: the people without a track count is zero. */
export function allSeedsIn(event: EventSummary): boolean {
  const expectedSeeders = Math.max(0, event.participants - event.fillIns);
  return expectedSeeders > 0 && event.seeded >= expectedSeeders;
}

export function missionPhaseLine(
  event: EventSummary,
  timezone?: string,
  overview?: QueueOverview | null,
): string {
  const relative = (at: number) => formatRelative(at);
  if (event.mode === "Queue") {
    if (event.phase === "paused") {
      // D-126: the host can stop a paused queue, and the page says so. The
      // title window reads the server's pause-aware answer, as the Queue page
      // and the reveal preview do.
      if (overview?.stopped && overview.titlesDueAt) {
        return `Paused · the queue is stopped · ${
          queueTitlePassed(event, overview)
            ? `the title window ended at ${formatInstant(overview.titlesDueAt, timezone)}`
            : "the title window waits until you resume"
        }`;
      }
      return overview?.stopped ? "Paused · the queue is stopped" : "Paused · no deadline runs";
    }
    if (event.phase === "setup") {
      return "Setup · open joining";
    }
    if (event.phase === "seed-round" && event.seedDeadlineAt) {
      return event.seedDeadlineAt <= nowSecs()
        ? `Joining deadline passed ${relative(event.seedDeadlineAt)}${
            event.lateSeedCount > 0
              ? ` · ${countOf(event.lateSeedCount, "late seed")} ${
                  event.lateSeedCount === 1 ? "waits" : "wait"
                } for the host`
              : ""
          }`
        : `Joining is open · closes ${relative(event.seedDeadlineAt)}`;
    }
    // Before the queue starts there is no batch to send, whatever an older
    // overview snapshot says.
    if (event.stage !== "Active" && event.stage !== "Paused" && event.stage !== "Reveal") {
      return "Queue · not started";
    }
    if (overview) {
      // D-127: the reveal ends the queue. No host page advertises a batch
      // after the package is published.
      if (event.stage === "Reveal") {
        return "Queue done · the reveal is published";
      }
      // D-126: a stopped queue is not done while a turn is still open, and
      // the line keeps the title deadline on screen after the stop.
      // D-126: the server answers at the pause clock. An older snapshot
      // without the flag falls back to the wall clock only when not paused.
      const passed = queueTitlePassed(event, overview);
      const titles = overview.titlesDueAt
        ? passed
          ? `final editors had until ${formatInstant(overview.titlesDueAt, timezone)}`
          : event.stage === "Paused"
            ? "the title window waits until you resume"
            : `final editors have until ${formatInstant(overview.titlesDueAt, timezone)}`
        : null;
      if (overview.stopped) {
        if (overview.done) {
          if (titles && passed && (overview.openTurns ?? 0) === 0) {
            return `Queue stopped · the title window ended at ${formatInstant(
              overview.titlesDueAt!,
              timezone,
            )}. You can publish.`;
          }
          return titles ? `Queue stopped · ${titles}` : "Queue stopped · the reveal is ready";
        }
        const open = overview.openTurns
          ? `${countOf(overview.openTurns, "turn")} still ${overview.openTurns === 1 ? "finishes" : "finish"}`
          : null;
        return ["Queue stopped", titles, open].filter(Boolean).join(" · ");
      }
      // R3 #10: the next call states the release time; say it once. D-124:
      // after the last turn the queue is done, not "batch 4 is next".
      if (overview.done) {
        if (titles && passed && (overview.openTurns ?? 0) === 0) {
          return `Queue done · the title window ended at ${formatInstant(
            overview.titlesDueAt!,
            timezone,
          )}. You can publish.`;
        }
        return titles ? `Queue done · ${titles}` : "Queue done · the reveal is ready";
      }
      return `Queue · batch ${overview.nextWave} is next`;
    }
    return "Queue";
  }
  switch (event.phase) {
    case "setup":
      return "Setup · open Round 1";
    case "seed-round":
      if (!event.seedDeadlineAt) {
        return "Round 1 is open · joining";
      }
      return event.seedDeadlineAt <= nowSecs()
        ? `Round 1 deadline passed ${relative(event.seedDeadlineAt)} · ${
            event.lateSeedCount > 0
              ? `${countOf(event.lateSeedCount, "late seed")} ${
                  event.lateSeedCount === 1 ? "waits" : "wait"
                } for the host`
              : `${closeVerb(event)} when you are ready`
          }`
        : `Round 1 is open · joining · deadline ${relative(event.seedDeadlineAt)}`;
    case "seed-complete":
      return event.stage === "Schedule review"
        ? `${roundName(1)} complete · build the schedule`
        : `${roundName(1)} complete · ${roundName(2)} is ready`;
    case "exchange-round":
      if (!event.roundDeadlineAt) {
        return `${roundName(event.round)} is open`;
      }
      // The overdue decision sits in the next step. The line never names a
      // control that is not on the screen (MSW-236).
      return event.roundDeadlineAt <= nowSecs()
        ? `${roundName(event.round)} deadline passed ${relative(event.roundDeadlineAt)}`
        : `${roundName(event.round)} closes ${relative(event.roundDeadlineAt)}`;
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
export function timelineLine(event: EventSummary, timezone?: string): string | null {
  const instant = (at: number) => formatInstant(at, timezone);
  const parts: string[] = [];
  if (event.phase === "paused") {
    return "Paused · every time is on hold until you resume.";
  }
  // D-128: the reveal ends every round, so no deadline stays on the card.
  if (event.phase === "revealed") {
    return null;
  }
  if (event.mode === "Queue") {
    // Queue mode has one queue and one release time. A wave is not a round.
    // The joining deadline matters only while joining runs.
    if (event.phase === "seed-round" && event.seedDeadlineAt !== null) {
      parts.push(
        event.seedDeadlineAt <= nowSecs()
          ? `Joining deadline passed ${instant(event.seedDeadlineAt)}`
          : `Joining closes ${instant(event.seedDeadlineAt)}`,
      );
    } else if (event.seedRoundOpen) {
      parts.push("Joining is open");
    }
    if (event.revealEstimateAt !== null) {
      parts.push(`Reveal about ${instant(event.revealEstimateAt)}`);
    }
    return parts.length > 0 ? parts.join(" · ") : null;
  }
  if (event.seedDeadlineAt !== null) {
    parts.push(
      event.seedDeadlineAt <= nowSecs()
        ? `Round 1 deadline passed ${instant(event.seedDeadlineAt)}`
        : `Round 1 deadline ${instant(event.seedDeadlineAt)}`,
    );
  } else if (event.seedRoundOpen) {
    parts.push("Round 1 is open");
  }
  if (event.phase === "exchange-round" && event.roundDeadlineAt !== null) {
    // R3 #5: a round stays open after its deadline until every turn
    // resolves, so a passed deadline is never "closed".
    parts.push(
      `${roundName(event.round)} ${
        event.roundDeadlineAt <= nowSecs() ? "deadline passed" : "closes"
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
  overview?: QueueOverview | null,
): string {
  const instant = (at: number) => formatInstant(at, timezone);
  if (event.mode === "Queue") {
    if (event.phase === "paused") {
      return "Nothing needs you. The event is paused.";
    }
    if (event.phase === "setup") {
      return "Choose when joining closes, then open joining.";
    }
    if (seedDeadlinePassed(event)) {
      if (event.lateSeedCount === 0) {
        return deadlinePassedLine(event);
      }
      // A late seed is a decision: the quiet line must not say nothing needs
      // the host while the seed card holds one.
      return `The ${deadlineNoun(event)} passed. ${capital(
        countOf(event.lateSeedCount, "late seed"),
      )} ${event.lateSeedCount === 1 ? "waits" : "wait"} for you. ${closeLabel(event)} when you are ready.`;
    }
    if (event.phase === "seed-round" && event.seedDeadlineAt) {
      return `Nothing needs you. Joining closes ${instant(event.seedDeadlineAt)}.`;
    }
    if (overview?.stopped) {
      if (overview.openTurns) {
        return `Nothing needs you. The queue is stopped. ${capital(
          countOf(overview.openTurns, "turn"),
        )} still ${overview.openTurns === 1 ? "finishes" : "finish"}.`;
      }
      return "Nothing needs you. The queue is stopped. Reveal the event when you are ready.";
    }
    if (overview?.done) {
      return "Nothing needs you. The queue is done. Reveal the event when you are.";
    }
    return overview
      ? `Nothing needs you. Batch ${overview.nextWave} goes out by itself on ${instant(overview.nextReleaseAt)}.`
      : "Nothing needs you. The queue is open.";
  }
  switch (event.phase) {
    case "seed-round":
      return event.seedDeadlineAt
        ? event.seedDeadlineAt <= nowSecs()
          ? event.lateSeedCount > 0
            ? `The Round 1 deadline passed. ${capital(countOf(event.lateSeedCount, "late seed"))} ${
                event.lateSeedCount === 1 ? "waits" : "wait"
              } for you.`
            : deadlinePassedLine(event)
          : `Nothing needs you. The Round 1 deadline is ${instant(event.seedDeadlineAt)}.`
        : "Nothing needs you. Round 1 is open.";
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
      // Round 2 opens only after the schedule locks.
      return event.stage === "Schedule review"
        ? `${roundName(1)} is complete. Build and lock the schedule, then open ${roundName(2)}.`
        : `${roundName(1)} is complete. Open ${roundName(2)} when you are.`;
    case "setup":
      return "Choose the Round 1 deadline, then open Round 1.";
  }
}

const gapReasonLabels: Record<string, string> = {
  "not offered": "Not offered yet",
  expired: "Expired",
  "claim cap": "Claim cap reached",
  "skipped before claim": "Skipped before claim",
};

/**
 * R1 #7: one noun, three labelled counts that add up to the total. Taken,
 * offered, and not yet offered sum to the turns the claim caps allow.
 */
export function turnsLine(overview: QueueOverview): string {
  // D-126: a stopped queue sends no more offers, so it names open turns, not
  // claims "still to offer".
  if (overview.stopped) {
    return `${overview.exposedPairs} claimed · ${overview.openTurns ?? 0} open · ${overview.targetHandoffs} in all`;
  }
  // R3 #10: what each count means, in the host's words.
  return `${overview.exposedPairs} claimed · ${overview.offeredPairs} offered, not claimed yet · ${overview.waitingClaims} still to offer · ${overview.targetHandoffs} in all`;
}

/**
 * Why more pairs stay open than turns remain: each reason with its count, or
 * null when no pair is open. A pair is one person and one track they have not
 * edited.
 */
export function gapReasonsLine(overview: QueueOverview): string | null {
  if (overview.gapReasons.length === 0) {
    return null;
  }
  const label = (reason: string) => gapReasonLabels[reason] ?? reason;
  return overview.gapReasons.map((gap) => `${label(gap.reason)}: ${gap.count}`).join(" · ");
}
