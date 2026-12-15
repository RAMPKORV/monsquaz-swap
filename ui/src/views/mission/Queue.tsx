// The host decision queue. Mission control shows the most urgent item as the
// "Next call" and the rest as compact numbered rows.

import type { Decision, LateSeed, MissionControl, SeedReview } from "../../types";
import type { BotState } from "../../botState";
import { capital, maskNames, trackName, useTrackName, type TrackNames } from "../../trackNames";

export type QueueKind =
  | "Bot"
  | "Next step"
  | "Pack review"
  | "Outage"
  | "Deadline"
  | "Expiry"
  | "Restore"
  | "Extension"
  | "Fill-in"
  | "Late seed"
  | "Seeds"
  | "Schedule"
  | "Offer"
  | "Delivery";

export type QueueItem = {
  id: string;
  kind: QueueKind;
  title: string;
  /** One line for the compact row. */
  summary: string;
  /** What happens, and what each choice does. */
  consequence: string;
  /** The instant the item became due, when known. */
  at: number | null;
  decision?: Decision;
  trackCode?: string;
  roundNo?: number;
  lateSeedId?: string;
  /** No person can take the track, so the pass is the only resolution. */
  passOnly?: boolean;
  /** The person on the late seed, for the choice consequences. */
  personName?: string;
  /** False when the host review refuses the late seed. */
  lateSeedAllowed?: boolean;
  /** The outage window of a welcome-back card (D-054). */
  outageFrom?: number | null;
  outageTo?: number | null;
  /** The one button of a next step row, when the row is the next step. */
  actionLabel?: string;
  /** What stays empty when the host takes the next step. */
  note?: string | null;
  /** The stranded turns that get their pass beside the next step. */
  passTurns?: { trackCode: string; roundNo: number }[];
  /** The open marks of the one starter pack review card. */
  reviews?: SeedReview[];
  /** D-125: the engine's reason the ask for a new seed is disabled. */
  resendBlockedReason?: string | null;
  /** Where the track goes when the host marks the turn missed. */
  missedConsequence?: string;
  /** The next step happens by itself; its button is secondary. */
  optional?: boolean;
  /** The next step cannot run yet, with the help that says why. */
  disabled?: boolean;
  describedBy?: string;
};

/** The next step as the index lists it (MSW-162). */
export type NextStepItem = {
  title: string;
  detail: string | null;
  actionLabel: string;
  /** What stays empty when the step opens a round or reveals the event. */
  note?: string | null;
  /** The turns that no person can take, passed beside the step. */
  passTurns?: { trackCode: string; roundNo: number }[];
  /** The step happens by itself, so its button is secondary (R1 #8). */
  optional?: boolean;
  /** The step cannot run yet, with the help that says why. */
  disabled?: boolean;
  describedBy?: string;
};

/** What the index knows beyond the mission snapshot. */
export type IndexInput = {
  /** The phase's one next step. Absent while nothing needs the host. */
  nextStep?: NextStepItem | null;
  /** The open starter pack marks after the host's last decision. */
  seedReviews?: SeedReview[];
  /** The host's IANA timezone, for the instants that a card names. */
  timezone?: string;
  /** D-113: the seed owner names, so a card never shows a track code. */
  names?: TrackNames;
};

const noNames: TrackNames = { owners: {}, hidden: false };

const priority: Record<QueueKind, number> = {
  Bot: 0,
  Outage: 0.5,
  Deadline: 1,
  Expiry: 2,
  Extension: 3,
  Restore: 3.5,
  "Fill-in": 4,
  "Pack review": 4.5,
  "Late seed": 5,
  // The next step can wait for every decision above it.
  "Next step": 6,
  Offer: 7,
  Delivery: 8,
  Seeds: 9,
  Schedule: 10,
};

function fromDecision(
  decision: Decision,
  mode: "Classic" | "Queue",
  fillInFlow: "host_appoints" | "auto_chain" | "host_list",
  timezone?: string,
  paused = false,
  queueStopped = false,
): QueueItem {
  const kind = (decision.kind in priority ? decision.kind : "Schedule") as QueueKind;
  let consequence = decision.detail;
  if (kind === "Deadline") {
    // The facts behind the decision. Each button says its own consequence, so
    // this line does not repeat the buttons.
    const name = decision.holderName ?? "The person editing it";
    const used = decision.extensionsUsed ?? 0;
    // The instant reads as the page header reads it: one format for one time.
    const deadline =
      decision.dueAt != null ? formatInstant(decision.dueAt, timezone) : decision.deadline;
    consequence = [
      `${name} still has the track and can still send a file.`,
      // D-126: a paused event runs no deadline, so a raw due time is not
      // "was"; it waits for the resume.
      paused
        ? "The deadline waits until you resume the event."
        : deadline
          ? `The deadline was ${deadline}.`
          : "",
      used > 0 ? `You extended this turn ${countOf(used, "time")} of 2.` : "",
    ]
      .filter(Boolean)
      .join(" ");
  } else if (kind === "Extension") {
    // One format for one time: the new deadline reads as the header reads it.
    const next =
      decision.newDeadlineAt != null
        ? formatInstant(decision.newDeadlineAt, timezone)
        : decision.newDeadline;
    consequence = `${decision.detail} Approve moves the deadline${
      next ? ` to ${next}` : ""
    }. Refuse keeps it. The person editing gets a message either way.`;
  }
  const editor = decision.holderName ?? "The person editing it";
  return {
    id: decision.id,
    kind,
    title: decision.title,
    summary: decision.title,
    consequence,
    missedConsequence:
      mode === "Classic"
        ? fillInFlow === "auto_chain"
          ? `${editor} never gets this track again. It moves on to its next person.`
          : `${editor} never gets this track again. It becomes an empty spot until you choose a fill-in, or pass the track on unchanged.`
        : queueStopped
          ? `${editor} never gets this track again. The queue is stopped, so the track stays out.`
          : `${editor} never gets this track again. It goes back to the queue.`,
    at: decision.dueAt ?? null,
    decision,
    trackCode: decision.trackCode,
    roundNo: decision.roundNo,
    outageFrom: decision.outageFrom ?? null,
    outageTo: decision.outageTo ?? null,
  };
}

function plural(count: number, noun: string): string {
  return `${count} ${noun}${count === 1 ? "" : "s"}`;
}

/** A distinct row label while names are hidden (R6). */
function ordinalPerson(index: number): string {
  return index === 0
    ? "the first person"
    : index === 1
      ? "the second person"
      : `person ${index + 1}`;
}

function lateSeedItem(
  seed: LateSeed,
  names: TrackNames,
  mode: "Classic" | "Queue",
  distinct = "",
): QueueItem {
  const track = trackName(names, seed.trackCode);
  const { allowed, reason, claimCap, lateJoinerQuota, trackMinEditors } = seed.feasibility;
  const decline = `Decline sends ${seed.displayName} a short note.`;
  const where = mode === "Queue" ? "the queue" : "the event";
  const quota =
    lateJoinerQuota === null
      ? ""
      : claimCap === null
        ? ` ${seed.displayName} gets ${plural(lateJoinerQuota, "claim")}.`
        : ` ${seed.displayName} gets ${plural(lateJoinerQuota, "claim")}: the claim cap of ${claimCap} plus one late-join allowance.`;
  const quotas =
    lateJoinerQuota !== null && trackMinEditors !== null
      ? `${quota} The track needs ${plural(trackMinEditors, "editor")} and is offered first until it has them.`
      : quota;
  return {
    id: `late-seed-${seed.id}`,
    kind: "Late seed",
    title: `${seed.displayName} sent a late seed${distinct}`,
    summary: `${capital(track)} waits for your review${distinct}`,
    consequence: allowed
      ? `Accept adds ${track} and ${seed.displayName} to ${where}.${quotas} ${decline}`
      : `${reason ?? "This seed cannot join."} You cannot accept this seed. ${decline}`,
    at: seed.createdAt,
    trackCode: seed.trackCode,
    lateSeedId: seed.id,
    personName: seed.displayName,
    lateSeedAllowed: allowed,
  };
}

/** The outage window, when the bot never answered a join command. */
export function outageWindowLine(from: number, to: number, timezone?: string): string {
  return `Outage window for /swap join: ${formatInstant(
    from,
    timezone,
  )} to ${formatInstant(to, timezone)}.`;
}

/** What the bot card calls each non-online state. */
const botTitles: Partial<Record<BotState["kind"], string>> = {
  // With no token nothing could run the bot: not news on mission control.
  "restored-no-token": "The bot is stopped",
  restored: "The bot is stopped",
  "locked-elsewhere": "Another computer runs the bot",
  "taken-over": "Another computer took over the bot",
  stopped: "The bot is not running",
  unknown: "The app could not check where the bot runs",
  connecting: "The bot is connecting",
  reconnecting: "The bot is reconnecting",
  "rejected-key": "Discord rejected the bot key",
  offline: "The bot is offline",
};

/**
 * The Bot card reads the same state as the top bar pill (MSW-236). The event
 * snapshot can lag the gateway, so the snapshot's bot status never decides it.
 */
function botItem(bot: BotState): QueueItem | null {
  const title = botTitles[bot.kind];
  if (!title) {
    return null;
  }
  const sending =
    bot.kind === "offline" ||
    bot.kind === "reconnecting" ||
    bot.kind === "connecting" ||
    bot.kind === "rejected-key" ||
    bot.kind === "stopped";
  const waits = sending ? " The bot cannot send now. Its messages stay queued." : "";
  const fix =
    bot.kind === "rejected-key"
      ? " Open connection settings to add a new bot key."
      : bot.kind === "reconnecting" || bot.kind === "connecting"
        ? ""
        : " Open connection settings.";
  return {
    id: "bot",
    kind: "Bot",
    title,
    summary: title,
    consequence: `${bot.detail}${waits}${
      sending ? " A file sent now may need a resend." : ""
    }${fix}`,
    at: null,
  };
}

/**
 * Build the "What needs you" index, most urgent first (MSW-162). One section
 * lists every open decision: the phase's next step, each decision, each late
 * seed, each pack mark, and each hole. A row only opens the card it belongs
 * to; the dialogs themselves stay where they are.
 */
export function buildQueue(
  mission: MissionControl,
  bot: BotState,
  input: IndexInput = {},
): QueueItem[] {
  const event = mission.event;
  if (!event) {
    return [];
  }
  const names = input.names ?? noNames;
  const name = (code: string) => trackName(names, code);
  // D-125: a pause freezes every offer, including a fill-in appointment.
  const paused = event.stage === "Paused";
  const items: QueueItem[] = [];
  const botCard = botItem(bot);
  if (botCard) {
    items.push(botCard);
  }
  const step = input.nextStep ?? null;
  if (step) {
    items.push({
      id: "next-step",
      kind: "Next step",
      title: step.title,
      summary: step.title,
      // The consequence names the button, so a row that only says "open" is
      // never the whole story.
      consequence: [step.detail, step.note].filter(Boolean).join(" "),
      at: null,
      actionLabel: step.actionLabel,
      note: step.note ?? null,
      passTurns: step.passTurns ?? [],
      optional: step.optional ?? false,
      disabled: step.disabled,
      describedBy: step.describedBy,
    });
  }
  const reviews = input.seedReviews ?? mission.seedReviews ?? [];
  if (reviews.length > 0) {
    const first = reviews[0]!;
    items.push({
      id: "pack-review",
      kind: "Pack review",
      title:
        reviews.length === 1
          ? `${first.displayName}'s seed differs from the starter pack`
          : `${reviews.length} seeds differ from the starter pack`,
      summary:
        reviews.length === 1
          ? first.reasons.join(" ")
          : names.hidden
            ? `${reviews.length} people`
            : reviews.map((review) => review.displayName).join(", "),
      consequence:
        "Keep: the seed stays as it is. Ask for a new file: the person gets a message and sends a new file. Only you see why.",
      at: first.flaggedAt,
      reviews,
      resendBlockedReason: first.resendBlockedReason ?? null,
    });
  }
  const decided = new Set<string>();
  const queueStopped = mission.queueOverview?.stopped === true;
  for (const decision of mission.decisions) {
    const item = fromDecision(
      decision,
      event.mode,
      event.fillInFlow,
      input.timezone,
      paused,
      queueStopped,
    );
    if (item.trackCode) {
      decided.add(`${item.trackCode}|${item.roundNo ?? 0}`);
    }
    items.push(item);
  }
  // A late seed waits for the host, in either mode (MSW-091).
  // Every late seed is a decision: the seed card warns but has no
  // Accept/Decline, and it keeps joining from closing while one waits.
  const lateSeeds = mission.lateSeeds ?? [];
  lateSeeds.forEach((seed, index) => {
    // Masked rows read the same: number them so each decision is distinct.
    const distinct =
      names.hidden && lateSeeds.length > 1 ? ` (${index + 1} of ${lateSeeds.length})` : "";
    const item = lateSeedItem(seed, names, event.mode, distinct);
    if (event.mode === "Queue") {
      items.push(item);
    } else {
      items.push({
        ...item,
        consequence: paused
          ? `${item.consequence} Resume the event, then close Round 1.`
          : `${item.consequence} You can close Round 1 after you decide.`,
      });
    }
  });
  const current = mission.rounds.find((row) => row.state === "current");
  // A closing round has no rescue left: the next step names the empty tracks
  // and offers the pass inline (MSW-253). While the round is open, a gap can
  // still get a fill-in, so a skipped track keeps its card.
  const closing = event.phase === "between-rounds" || event.phase === "rounds-complete";
  if (current && current.kind === "exchange" && !closing) {
    const passed = new Set(
      (mission.passedTurns ?? []).map((turn) => `${turn.round}|${turn.trackCode}`),
    );
    // A gap is a cell with no file. Only a turn with no resolution yet can be
    // stranded; the unresolved list carries its pass-only flag.
    const unresolved = new Map(
      (mission.unresolved ?? []).map((turn) => [`${turn.roundNo}|${turn.trackCode}`, turn]),
    );
    const gaps = current.cells.flatMap((cell, index) => {
      const code = current.trackCodes[index];
      if (
        cell !== "gap" ||
        !code ||
        decided.has(`${code}|${current.round}`) ||
        passed.has(`${current.round}|${code}`)
      ) {
        return [];
      }
      return [code];
    });
    gaps.forEach((code, gapIndex) => {
      // Two masked tracks read the same: number them so each card is distinct.
      const distinct =
        names.hidden && gaps.length > 1 ? ` (${gapIndex + 1} of ${gaps.length})` : "";
      const turn = unresolved.get(`${current.round}|${code}`);
      items.push({
        id: `fill-in-${code}-${current.round}`,
        kind: "Fill-in",
        title: `${capital(name(code))} needs someone${distinct}`,
        summary: `No one is editing ${name(code)} in Round ${current.round}${distinct}`,
        consequence: paused
          ? "A pause stops every offer. Resume the event from the banner above to choose someone for this track."
          : "Ask someone to edit the track in this round. Without one, the track passes on unchanged when the round closes.",
        at: current.deadlineAt,
        trackCode: code,
        roundNo: current.round,
        // No person can take the track: the card names the pass inline and
        // never sends the host to a dialog that says there is nobody.
        passOnly: turn?.passOnly ?? false,
      });
    });
  }
  // A person who left leaves a hole with no assignment row (D-051), so no gap
  // cell names it (MSW-259). The card carries the round and the person, and
  // the fill-in flow never writes a seen row for the person who left.
  const holes = (mission.holes ?? []).filter((hole) => hole.roundNo === current?.round);
  holes.forEach((hole, index) => {
    // Masked rows read the same: number them so each decision is distinct.
    const distinct = names.hidden && holes.length > 1 ? ` (${index + 1} of ${holes.length})` : "";
    items.push({
      id: `hole-${hole.roundNo}-${hole.trackCode}`,
      kind: "Fill-in",
      title: `${capital(name(hole.trackCode))} needs someone${distinct}`,
      summary: `${hole.displayName} left, so no one is editing ${name(hole.trackCode)} in Round ${hole.roundNo}${distinct}`,
      consequence: paused
        ? "A pause stops every offer. Resume the event from the banner above to choose someone for this track."
        : `${hole.displayName} left. Round ${hole.roundNo} has no one for ${name(hole.trackCode)}. Choose another person, or the track goes on unchanged.`,
      at: current?.deadlineAt ?? null,
      trackCode: hole.trackCode,
      roundNo: hole.roundNo,
      personName: hole.displayName,
    });
  });
  // One card per turn. Keep the most urgent card, not the first one: an
  // extension request requested after the deadline must not disappear
  // behind the overdue card (MSW-213).
  const byTurn = new Map<string, QueueItem>();
  const withoutTurn: QueueItem[] = [];
  for (const item of items) {
    if (!item.trackCode || item.roundNo == null) {
      withoutTurn.push(item);
      continue;
    }
    const key = `${item.roundNo}|${item.trackCode}`;
    const current = byTurn.get(key);
    // A pending extension request is the host's decision for this turn;
    // show it instead of the overdue card that would hide it.
    const prefer =
      !current ||
      (current.kind === "Deadline" && item.kind === "Extension") ||
      (current.kind !== "Extension" &&
        item.kind !== "Deadline" &&
        priority[item.kind] < priority[current.kind]);
    if (prefer) {
      byTurn.set(key, item);
    }
  }
  // Screen sharing masks every seed owner, the server copy too (D-113).
  const mask = (text: string) => maskNames(names, text);
  return [...withoutTurn, ...byTurn.values()]
    .sort((left, right) => {
      const byKind = priority[left.kind] - priority[right.kind];
      if (byKind !== 0) {
        return byKind;
      }
      return (left.at ?? Number.MAX_SAFE_INTEGER) - (right.at ?? Number.MAX_SAFE_INTEGER);
    })
    .map((item) =>
      names.hidden
        ? {
            ...item,
            title: mask(item.title),
            summary: mask(item.summary),
            consequence: mask(item.consequence),
            missedConsequence: item.missedConsequence
              ? mask(item.missedConsequence)
              : item.missedConsequence,
          }
        : item,
    );
}

import { useEffect, useMemo, useRef, useState } from "react";
import type { ReactNode } from "react";
import { Button, Eyebrow } from "../../components";
import { SplitButton } from "../../components/SplitButton";
import { countOf } from "../../i18n";
import { Icon, type IconName } from "../../icons";
import { formatInstant, formatWaiting } from "../../format";

export type QueueHandlers = {
  onDecision: (
    item: QueueItem,
    action: "extend" | "wait" | "approve" | "refuse" | "ignore" | "restore" | "decline",
    /** The deadline length in hours, when the action takes one (D-098). */
    hours?: number,
  ) => void | Promise<unknown>;
  onMarkMissed: (item: QueueItem) => void;
  onAppointFillIn: (item: QueueItem) => void;
  /** Pass the track unchanged, which resolves the turn. */
  onPassFillIn: (item: QueueItem) => void;
  onLateSeed: (item: QueueItem, accept: boolean) => void;
  /** The bot posts the re-join note in the announcement channel. */
  onSendRejoinNote?: (item: QueueItem) => void;
  /** MSW-201: pick a file and add it for the person on this card. */
  onAddFile?: (item: QueueItem) => Promise<void>;
  onOpenSettings: () => void;
  /** On the join page the next step owns the phase's one primary action. */
  joinPrimary?: {
    label: string;
    icon: IconName;
    run: () => void;
    disabled?: boolean;
    describedBy?: string;
  } | null;
  onOpenPlanner: () => void;
  onReviewSeeds: () => void;
  /** Run the phase's one next step, wherever the host starts it. */
  onNextStep?: (item: QueueItem) => void;
  /** Keep one pack mark, or ask that person for a new seed (MSW-124). */
  onSeedReview?: (trackCode: string, keep: boolean) => void;
};

const kindIcon: Record<string, IconName> = {
  Bot: "bot",
  "Next step": "arrow-right",
  "Pack review": "disc",
  Outage: "clock",
  Deadline: "clock",
  Expiry: "alert",
  Extension: "clock",
  "Fill-in": "shuffle",
  "Late seed": "disc",
  Seeds: "disc",
  Schedule: "calendar",
  Offer: "mail",
  Delivery: "mail",
};

function when(item: QueueItem, paused: boolean): string | null {
  // A paused event runs no deadline: every due time moves by the pause when
  // it resumes, so a relative time would be a lie (cold-start review,
  // cycle 5).
  if (paused) {
    return "Paused";
  }
  return item.at ? formatWaiting(item.at) : null;
}

/** The inline actions for the expanded item. The safe choice comes first. */
function Actions({
  item,
  handlers,
  primary,
  timezone,
  paused = false,
}: {
  item: QueueItem;
  handlers: QueueHandlers;
  primary: boolean;
  timezone?: string;
  /** D-125: a pause freezes every offer, including a fill-in appointment. */
  paused?: boolean;
}) {
  const main = primary ? "primary" : "secondary";
  const track = useTrackName();
  const [fileError, setFileError] = useState<string | null>(null);
  // The design matrix opens the deadline menu for its capture (MSW-289).
  const [splitOpen] = useState(
    () => new URLSearchParams(window.location.search).get("split") === "1",
  );
  switch (item.kind) {
    case "Deadline": {
      const limit = (item.decision?.extensionsUsed ?? 0) >= 2;
      return (
        <ul className="queue__choices" role="list">
          <li>
            <SplitButton
              actionId="extend-turn-deadline"
              label={(hours) => `Extend ${countOf(hours, "hour")}`}
              consequence={(hours) =>
                `The deadline moves ${countOf(hours, "hour")}. Nothing is marked missed.`
              }
              menuConsequence="The deadline moves by the length you choose. Nothing is marked missed."
              onChoose={(hours) => handlers.onDecision(item, "extend", hours)}
              variant={main}
              icon="clock"
              disabled={limit}
              help={limit ? "A turn can be extended 2 times only." : undefined}
              defaultOpen={splitOpen}
            />
          </li>
          <li>
            <Button variant="danger" onClick={() => handlers.onMarkMissed(item)}>
              Mark missed
            </Button>
            <span className="field-help">{item.missedConsequence}</span>
          </li>
          <li>
            <Button
              variant="secondary"
              icon="file"
              disabled={!item.decision?.holderId}
              onClick={() => {
                setFileError(null);
                void handlers
                  .onAddFile?.(item)
                  .catch((error: unknown) =>
                    setFileError(
                      typeof error === "string"
                        ? error
                        : error instanceof Error
                          ? error.message
                          : "The file was not added. Choose it again.",
                    ),
                  );
              }}
            >
              Add their file…
            </Button>
            <span className="field-help">
              {item.decision?.holderId
                ? "Add the file they sent you. It counts as their turn."
                : "This card has no person to add a file for."}
            </span>
            {fileError ? (
              <small className="row-error" role="alert">
                {fileError}
              </small>
            ) : null}
          </li>
        </ul>
      );
    }
    case "Restore": {
      const name = track.mask(item.decision?.holderName ?? "this person");
      return (
        <ul className="queue__choices" role="list">
          <li>
            <Button
              actionId="restore-participant"
              variant={main}
              icon="users"
              onClick={() => handlers.onDecision(item, "restore")}
            >
              Restore {name}
            </Button>
            <span className="field-help">Puts {name} back in the event. Their history stays.</span>
          </li>
          <li>
            <Button variant="quiet" onClick={() => handlers.onDecision(item, "decline")}>
              Decline
            </Button>
            <span className="field-help">Closes the ask. {name} reads one message.</span>
          </li>
        </ul>
      );
    }
    case "Outage":
      return (
        <>
          <Button variant={main} icon="clock" onClick={() => handlers.onDecision(item, "extend")}>
            {item.decision?.actionLabel.startsWith("Extend ")
              ? item.decision.actionLabel
              : "Extend by the outage length"}
          </Button>
          {item.outageFrom != null && item.outageTo != null ? (
            <Button
              variant="secondary"
              icon="mail"
              onClick={() => handlers.onSendRejoinNote?.(item)}
            >
              Post in the announcement channel
            </Button>
          ) : null}
        </>
      );
    case "Expiry":
      // D-117: an expiry opens no new card; an old open card only closes.
      return (
        <ul className="queue__choices" role="list">
          <li>
            <Button variant={main} onClick={() => handlers.onDecision(item, "ignore")}>
              Dismiss
            </Button>
            <span className="field-help">
              Closes this old alert. An expired offer only lowers the person&apos;s fill-in
              priority.
            </span>
          </li>
        </ul>
      );
    case "Extension":
      return (
        <ul className="queue__choices" role="list">
          <li>
            <Button
              variant={main}
              icon="check"
              onClick={() => handlers.onDecision(item, "approve")}
            >
              Approve {countOf(item.decision?.requestedHours ?? 6, "hour")}
            </Button>
            <span className="field-help">
              The deadline moves
              {item.decision?.newDeadlineAt != null
                ? ` to ${formatInstant(item.decision.newDeadlineAt, timezone)}`
                : item.decision?.newDeadline
                  ? ` to ${item.decision.newDeadline}`
                  : ""}
              . The person editing gets a message.
            </span>
          </li>
          <li>
            <Button variant="secondary" onClick={() => handlers.onDecision(item, "refuse")}>
              Refuse
            </Button>
            <span className="field-help">
              The deadline stays. The person editing gets a message.
            </span>
          </li>
        </ul>
      );
    case "Fill-in":
      // D-125: a pause freezes offers, releases, reminders, and manual fill-in
      // appointment. The card consequence names the way back, so no control
      // appears that the engine refuses.
      if (paused) {
        return null;
      }
      // No candidate means no appointment: the engine already knows there is
      // nobody to offer, so the card names the only action that can succeed.
      if (item.passOnly || item.decision?.passOnly) {
        return (
          <ul className="queue__choices" role="list">
            <li>
              <Button variant="secondary" icon="check" onClick={() => handlers.onPassFillIn(item)}>
                Pass the track unchanged
              </Button>
              <span className="field-help">
                No person can take this track now. The track goes on unchanged when the next round
                opens. You cannot undo it.
              </span>
            </li>
          </ul>
        );
      }
      return (
        <ul className="queue__choices" role="list">
          <li>
            <Button variant={main} icon="shuffle" onClick={() => handlers.onAppointFillIn(item)}>
              Appoint a fill-in
            </Button>
            <span className="field-help">
              Choose a person for the track in this round. The track waits otherwise and goes on
              unchanged when the round closes.
            </span>
          </li>
        </ul>
      );
    case "Late seed":
      // The irreversible choice must never read as the default (MSW-236):
      // Accept leads as the primary, and Decline is a plain secondary.
      return (
        <ul className="queue__choices" role="list">
          <li>
            <Button
              variant={main}
              disabled={item.lateSeedAllowed === false}
              onClick={() => handlers.onLateSeed(item, true)}
            >
              Accept seed
            </Button>
            <span className="field-help">
              Adds the track and the person to the event. This cannot be undone.
            </span>
          </li>
          <li>
            <Button variant="secondary" onClick={() => handlers.onLateSeed(item, false)}>
              Decline
            </Button>
            <span className="field-help">
              The seed is discarded. {track.mask(item.personName ?? "The person")} gets a short
              note. The event does not change.
            </span>
          </li>
        </ul>
      );
    case "Next step":
      // One decision, one button: the label is the step and the blurb is its
      // consequence. A stranded turn keeps its pass beside it (MSW-253).
      return (
        <ul className="queue__choices" role="list">
          <li>
            <Button
              variant={item.optional ? "secondary" : main}
              icon={item.actionLabel?.startsWith("Upload") ? "file" : "arrow-right"}
              disabled={item.disabled}
              describedBy={item.describedBy}
              onClick={() => handlers.onNextStep?.(item)}
            >
              {item.actionLabel ?? item.title}
            </Button>
          </li>
          {(item.passTurns ?? []).map((turn) => (
            <li key={`${turn.roundNo}-${turn.trackCode}`}>
              <Button
                variant="secondary"
                onClick={() =>
                  handlers.onPassFillIn({
                    ...item,
                    trackCode: turn.trackCode,
                    roundNo: turn.roundNo,
                  })
                }
              >
                Pass {track.name(turn.trackCode)} unchanged
              </Button>
              <span className="field-help">It goes on unchanged. You cannot undo it.</span>
            </li>
          ))}
        </ul>
      );
    case "Pack review":
      // One row per person: the differences once, then the two choices. The
      // card intro states each consequence once (R1 #15). Hide names keeps
      // each row distinct: "the first person", "the second person" (R6).
      return (
        <ul className="queue__choices" role="list">
          {(item.reviews ?? []).map((review, index) => {
            const blocked = review.resendBlockedReason ?? item.resendBlockedReason ?? null;
            return (
              <li key={review.trackCode}>
                <span className="queue__pair">
                  <Button
                    variant="secondary"
                    icon="check"
                    describedBy={`review-${review.trackCode}-help`}
                    onClick={() => handlers.onSeedReview?.(review.trackCode, true)}
                  >
                    Keep
                  </Button>
                  <Button
                    variant="secondary"
                    icon="mail"
                    describedBy={`review-${review.trackCode}-help`}
                    disabled={Boolean(blocked)}
                    onClick={() => handlers.onSeedReview?.(review.trackCode, false)}
                  >
                    Ask for a new file
                  </Button>
                </span>
                <span className="field-help" id={`review-${review.trackCode}-help`}>
                  {track.names.hidden ? (
                    <strong>{ordinalPerson(index)}</strong>
                  ) : (
                    <strong>{track.mask(review.displayName)}</strong>
                  )}{" "}
                  · {review.reasons.join(" ")} {review.fix}
                </span>
                {blocked ? <span className="field-help">{blocked}</span> : null}
              </li>
            );
          })}
        </ul>
      );
    case "Bot":
      return (
        <Button variant={main} icon="settings" onClick={handlers.onOpenSettings}>
          Open connection settings
        </Button>
      );
    case "Schedule":
      return (
        <Button variant={main} icon="calendar" onClick={handlers.onOpenPlanner}>
          Open schedule planner
        </Button>
      );
    case "Seeds":
      return (
        <>
          {handlers.joinPrimary ? (
            <Button
              variant="primary"
              icon={handlers.joinPrimary.icon}
              onClick={handlers.joinPrimary.run}
              disabled={handlers.joinPrimary.disabled}
              describedBy={handlers.joinPrimary.describedBy}
            >
              {handlers.joinPrimary.label}
            </Button>
          ) : null}
          <Button
            variant={handlers.joinPrimary ? "secondary" : main}
            icon="users"
            onClick={handlers.onReviewSeeds}
          >
            Review participants
          </Button>
        </>
      );
    case "Offer":
    case "Delivery":
      return (
        <Button variant={main} icon="mail" onClick={handlers.onReviewSeeds}>
          Review participants
        </Button>
      );
    default:
      return null;
  }
}

/**
 * The kind and the waiting time of one item. The expanded card names its kind
 * in the eyebrow, so `timeOnly` leaves the kind out there.
 */
function Meta({
  item,
  timeOnly = false,
  paused = false,
}: {
  item: QueueItem;
  timeOnly?: boolean;
  paused?: boolean;
}) {
  const time = when(item, paused);
  if (timeOnly) {
    return time ? (
      <span className="queue__meta">
        <Icon name="clock" size={14} />
        <span>{time}</span>
      </span>
    ) : null;
  }
  return (
    <span className="queue__meta">
      <Icon name={kindIcon[item.kind] ?? "alert"} size={14} />
      <span>{item.kind}</span>
      {time ? (
        <>
          <span aria-hidden="true">·</span>
          <span>{time}</span>
        </>
      ) : null}
    </span>
  );
}

function Row({
  item,
  unseen,
  onOpen,
  paused = false,
}: {
  item: QueueItem;
  unseen: boolean;
  onOpen: () => void;
  paused?: boolean;
}) {
  const time = when(item, paused);
  return (
    <li
      className="queue-row"
      {...(item.trackCode && item.roundNo != null
        ? { "data-turn": `${item.roundNo}:${item.trackCode}` }
        : {})}
    >
      <span className="queue-row__kind">
        <Icon name={kindIcon[item.kind] ?? "alert"} size={14} />
        {item.kind}
      </span>
      {/* The summary opens the item and carries its state in the name, so
          "Open" never reads like an open round and one decision has one
          control. */}
      <button type="button" className="link-button queue-row__summary" onClick={onOpen}>
        {/* The name keeps the visible text (WCAG 2.5.3). */}
        <span className="visually-hidden">{unseen ? "Needs your decision:" : "Open:"}</span>{" "}
        {item.summary}
      </button>
      <span className="queue-row__time">{time ?? ""}</span>
      {/* A row the host has not opened yet says so with one small mark. The
          section heading carries the count, so five rows do not print five
          identical pills (visual review, cycle 5). The mark is not a second
          control: the summary already opens the row. */}
      {unseen ? (
        <span className="queue-row__open" aria-hidden="true">
          <span className="queue-row__unseen" />
        </span>
      ) : (
        <span aria-hidden="true" />
      )}
    </li>
  );
}

/**
 * The expiries that Dismiss all can close. D-117: an expiry only lowers fill-in
 * priority, so no person is held back as a repeat offender; every old expiry
 * card can close.
 */
export function batchDismissable(items: QueueItem[]): QueueItem[] {
  return items.filter((item) => item.kind === "Expiry");
}

export function Queue({
  items,
  handlers: rawHandlers,
  empty,
  primary = true,
  timezone,
  paused = false,
}: {
  items: QueueItem[];
  handlers: QueueHandlers;
  empty: ReactNode;
  timezone?: string;
  /** False while another card owns the page's single primary action. */
  primary?: boolean;
  /** True while the event is paused: due times move on resume. */
  paused?: boolean;
}) {
  // One decision at a time: while a call runs, no second press can apply
  // the next card that would otherwise open under the pointer.
  const busyRef = useRef(false);
  const [busy, setBusy] = useState(false);
  // The card that the running call answers. It stays on screen even when a
  // poll removes the decision before the command returns.
  const [busyItem, setBusyItem] = useState<QueueItem | null>(null);
  const [autoOpen, setAutoOpen] = useState(true);
  const pendingFocus = useRef(false);
  const handlers = useMemo<QueueHandlers>(() => {
    // Every terminal card action takes the same guard: one call at a time,
    // the answered card stays until the call settles, then it closes and the
    // next one never opens under the pointer.
    const guarded = (item: QueueItem, call: () => void | Promise<unknown>) => {
      if (busyRef.current) {
        return;
      }
      busyRef.current = true;
      setBusy(true);
      setBusyItem(item);
      const result = call();
      const settle = () => {
        busyRef.current = false;
        setBusy(false);
        setBusyItem(null);
        setOpenId(null);
        setAutoOpen(false);
        pendingFocus.current = true;
      };
      if (result && typeof (result as Promise<unknown>).finally === "function") {
        void (result as Promise<unknown>).finally(settle);
      } else {
        settle();
      }
    };
    return {
      ...rawHandlers,
      onDecision: (item, action, hours) =>
        guarded(item, () =>
          hours === undefined
            ? rawHandlers.onDecision(item, action)
            : rawHandlers.onDecision(item, action, hours),
        ),
      onPassFillIn: (item) => guarded(item, () => rawHandlers.onPassFillIn(item)),
      onLateSeed: (item, accept) => guarded(item, () => rawHandlers.onLateSeed(item, accept)),
      onNextStep: rawHandlers.onNextStep
        ? (item) => guarded(item, () => rawHandlers.onNextStep?.(item))
        : undefined,
      onSeedReview: rawHandlers.onSeedReview
        ? (trackCode, keep) => {
            const item = items.find(
              (candidate) =>
                candidate.kind === "Pack review" &&
                (candidate.reviews ?? []).some((review) => review.trackCode === trackCode),
            );
            if (item) {
              guarded(item, () => rawHandlers.onSeedReview?.(trackCode, keep));
            } else {
              rawHandlers.onSeedReview?.(trackCode, keep);
            }
          }
        : undefined,
    };
  }, [rawHandlers, items]);
  const [openId, setOpenId] = useState<string | null>(null);
  // A row is unseen until the host opens it once. The badge then goes away,
  // because its job (say "look at this") is done.
  const [seen, setSeen] = useState<ReadonlySet<string>>(() => new Set());
  const cardHeading = useRef<HTMLHeadingElement | null>(null);
  const openedByHost = useRef(false);
  const open = (id: string) => {
    setSeen((previous) => (previous.has(id) ? previous : new Set(previous).add(id)));
    openedByHost.current = true;
    setAutoOpen(true);
    setOpenId(id);
  };
  useEffect(() => {
    if (openedByHost.current) {
      openedByHost.current = false;
      cardHeading.current?.focus();
    }
  }, [openId]);
  const focusList = () => {
    const target =
      document.getElementById("queue-more-title") ??
      document.getElementById("next-call-title") ??
      document.querySelector<HTMLElement>("main h1");
    target?.focus();
  };
  useEffect(() => {
    if (!busy && pendingFocus.current) {
      pendingFocus.current = false;
      focusList();
    }
    // The refreshed list can land a frame after the call settles.
  }, [busy, items]);

  if (items.length === 0) {
    return <>{empty}</>;
  }
  const first = items[0]!;
  const expanded =
    busyItem ??
    (openId !== null
      ? (items.find((item) => item.id === openId) ?? null)
      : !autoOpen
        ? null
        : first);
  const expiries = batchDismissable(items).filter(
    // The next-step card has its own Dismiss. The batch closes the rows that
    // the list shows, so its count always matches those rows.
    (item) => item !== expanded,
  );
  const rest = items.filter((item) => item !== expanded);
  const unseen_rows = rest.filter((item) => !seen.has(item.id)).length;
  const turn = (item: QueueItem) =>
    item.trackCode && item.roundNo != null
      ? { "data-turn": `${item.roundNo}:${item.trackCode}` }
      : {};
  const rows = rest.map((item) => (
    <Row
      key={item.id}
      item={item}
      unseen={!seen.has(item.id)}
      onOpen={() => open(item.id)}
      paused={paused}
    />
  ));

  return (
    <div className="queue" aria-busy={busy || undefined}>
      {expanded ? (
        <section className="card next-call" aria-labelledby="next-call-title" {...turn(expanded)}>
          <div className="next-call__copy">
            <div className="next-call__head">
              {/* The eyebrow names the card's kind, so an expiry never reads
                  as the phase's next step. */}
              <Eyebrow as="span">{expanded.kind}</Eyebrow>
              <Meta item={expanded} timeOnly paused={paused} />
            </div>
            <h2 className="queue__title" id="next-call-title" tabIndex={-1} ref={cardHeading}>
              {expanded.title}
            </h2>
            <p className="queue__consequence">
              {expanded.consequence}
              {expanded.kind === "Outage" &&
              expanded.outageFrom != null &&
              expanded.outageTo != null ? (
                <> {outageWindowLine(expanded.outageFrom, expanded.outageTo, timezone)}</>
              ) : null}
            </p>
          </div>
          <div className="queue__actions">
            <Actions
              item={expanded}
              handlers={handlers}
              primary={primary}
              timezone={timezone}
              paused={paused}
            />
          </div>
        </section>
      ) : null}
      {rows.length > 0 ? (
        <section className="card queue__more" aria-labelledby="queue-more-title">
          <div className="queue__more-head">
            <h3 id="queue-more-title" tabIndex={-1}>
              {expanded ? "Also waiting" : "Other decisions waiting for you"}
              {unseen_rows > 0 ? (
                <span className="queue__more-count"> · {unseen_rows} new</span>
              ) : null}
            </h3>
            {/* The batch action belongs to the list, not to the four
                decision choices on the Next step card. */}
            {expanded?.kind === "Expiry" && expiries.length > 1 ? (
              <span className="queue__batch">
                <button
                  type="button"
                  className="link-button"
                  aria-describedby="dismiss-all-help"
                  onClick={() => {
                    // One Dismiss per expired offer, so the audit has each one.
                    for (const expiry of expiries) {
                      // A batch is deliberate; the double-click guard is for
                      // one card's action, not for this list.
                      void rawHandlers.onDecision(expiry, "ignore");
                    }
                  }}
                >
                  Dismiss all {expiries.length} expired offers
                </button>
                <span className="field-help" id="dismiss-all-help">
                  Dismiss these old alerts. The tracks stay in the queue.
                </span>
              </span>
            ) : null}
          </div>
          <ol className="queue__rows">{rows}</ol>
        </section>
      ) : null}
    </div>
  );
}
