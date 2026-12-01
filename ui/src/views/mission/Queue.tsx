// The host decision queue. Mission control shows the most urgent item as the
// "Next call" and the rest as compact numbered rows.

import type { Decision, LateSeed, MissionControl } from "../../types";
import type { BotState } from "../../botState";

export type QueueKind =
  | "Bot"
  | "Outage"
  | "Deadline"
  | "Expiry"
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
};

const priority: Record<QueueKind, number> = {
  Bot: 0,
  Outage: 0.5,
  Deadline: 1,
  Expiry: 2,
  Extension: 3,
  "Fill-in": 4,
  "Late seed": 5,
  Offer: 6,
  Delivery: 7,
  Seeds: 8,
  Schedule: 9,
};

function fromDecision(decision: Decision, mode: "Classic" | "Async"): QueueItem {
  const kind = (decision.kind in priority ? decision.kind : "Schedule") as QueueKind;
  let consequence = decision.detail;
  if (kind === "Deadline") {
    // One line: each button verb, then what it does.
    const name = decision.holderName ?? "the holder";
    consequence =
      mode === "Classic"
        ? `Extend: 6 more hours. Mark missed: the track moves on without ${name}. Close: the deadline stays where it is.`
        : `Extend: 6 more hours. Mark missed: the track goes back to the queue without ${name}. Close: the deadline stays where it is.`;
  } else if (kind === "Extension") {
    consequence = `${decision.detail} Approve moves the deadline${
      decision.newDeadline ? ` to ${decision.newDeadline}` : ""
    }. Refuse keeps it. The holder gets a message either way.`;
  }
  return {
    id: decision.id,
    kind,
    title: decision.title,
    summary: decision.title,
    consequence,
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

function lateSeedItem(seed: LateSeed): QueueItem {
  const { allowed, reason, claimCap, lateJoinerQuota, trackMinEditors } =
    seed.feasibility;
  const decline = `Decline sends ${seed.displayName} a short note.`;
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
    title: `${seed.displayName} sent a late seed`,
    summary: `Track ${seed.trackCode} waits for your review`,
    consequence: allowed
      ? `Accept adds track ${seed.trackCode} and ${seed.displayName} to the queue.${quotas} ${decline}`
      : `${reason ?? "This seed cannot join."} You cannot accept this seed. ${decline}`,
    at: seed.createdAt,
    trackCode: seed.trackCode,
    lateSeedId: seed.id,
    personName: seed.displayName,
    lateSeedAllowed: allowed,
  };
}

/** The outage window, when the bot never answered a join command. */
export function outageWindowLine(
  from: number,
  to: number,
  timezone?: string,
): string {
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
  const waits =
    sending && !/outbox/i.test(bot.detail)
      ? " Offers, reminders, and receipts wait in the outbox."
      : "";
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

/** Build the queue, most urgent first. */
export function buildQueue(mission: MissionControl, bot: BotState): QueueItem[] {
  const event = mission.event;
  if (!event) {
    return [];
  }
  const items: QueueItem[] = [];
  const botCard = botItem(bot);
  if (botCard) {
    items.push(botCard);
  }
  const decided = new Set<string>();
  for (const decision of mission.decisions) {
    const item = fromDecision(decision, event.mode);
    if (item.trackCode) {
      decided.add(`${item.trackCode}|${item.roundNo ?? 0}`);
    }
    items.push(item);
  }
  // A late seed waits for the host. Classic: before the seed round can
  // close. Async: once intake has closed (MSW-091); while it is open the
  // seed card lists them.
  for (const seed of mission.lateSeeds ?? []) {
    if (event.mode === "Async") {
      if (!event.seedRoundOpen) {
        items.push(lateSeedItem(seed));
      }
      continue;
    }
    const item = lateSeedItem(seed);
    items.push({
      ...item,
      consequence: `${item.consequence} You can close the seed round after you decide.`,
    });
  }
  const current = mission.rounds.find((row) => row.state === "current");
  // A closing round has no rescue left: the next step names the empty tracks
  // and offers the pass inline (MSW-253). While the round is open, a gap can
  // still get a fill-in, so a skipped track keeps its card.
  const closing =
    event.phase === "between-rounds" || event.phase === "rounds-complete";
  if (current && current.kind === "exchange" && !closing) {
    const passed = new Set(
      (mission.passedTurns ?? []).map(
        (turn) => `${turn.round}|${turn.trackCode}`,
      ),
    );
    // A gap is a cell with no file. Only a turn with no resolution yet can be
    // stranded; the unresolved list carries its pass-only flag.
    const unresolved = new Map(
      (mission.unresolved ?? []).map((turn) => [
        `${turn.roundNo}|${turn.trackCode}`,
        turn,
      ]),
    );
    current.cells.forEach((cell, index) => {
      const code = current.trackCodes[index];
      if (
        cell !== "gap" ||
        !code ||
        decided.has(`${code}|${current.round}`) ||
        passed.has(`${current.round}|${code}`)
      ) {
        return;
      }
      const turn = unresolved.get(`${current.round}|${code}`);
      items.push({
        id: `fill-in-${code}-${current.round}`,
        kind: "Fill-in",
        title: `Track ${code} needs someone`,
        summary: `No one is editing ${code} in Round ${current.round}`,
        consequence:
          "Ask someone to edit the track in this round. Without one, the track passes on unchanged when the round closes.",
        at: current.deadlineAt,
        trackCode: code,
        roundNo: current.round,
        // No person can take the track: the card names the pass inline and
        // never sends the host to a dialog that says there is nobody.
        passOnly: turn?.passOnly ?? false,
      });
    });
  }
  const seenTurns = new Set<string>();
  return items
    .filter((item) => {
      // One card per turn. Two cards for the same round and track make the
      // host wait on the wrong one (MSW-213).
      if (!item.trackCode || item.roundNo == null) {
        return true;
      }
      const key = `${item.roundNo}|${item.trackCode}`;
      if (seenTurns.has(key)) {
        return false;
      }
      seenTurns.add(key);
      return true;
    })
    .sort((left, right) => {
    const byKind = priority[left.kind] - priority[right.kind];
    if (byKind !== 0) {
      return byKind;
    }
    return (left.at ?? Number.MAX_SAFE_INTEGER) - (right.at ?? Number.MAX_SAFE_INTEGER);
  });
}

import { useState } from "react";
import type { ReactNode } from "react";
import { Button, Eyebrow } from "../../components";
import { Icon, type IconName } from "../../icons";
import { formatInstant, formatWaiting, nowSecs } from "../../format";

type ExpiryAction = "pause" | "cooldown" | "reoffer" | "ignore";

export type QueueHandlers = {
  onDecision: (
    item: QueueItem,
    action:
      | "extend"
      | "wait"
      | "approve"
      | "refuse"
      | "pause"
      | "cooldown"
      | "ignore"
      | "reoffer",
  ) => void;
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
};

const kindIcon: Record<string, IconName> = {
  Bot: "bot",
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

function when(item: QueueItem): string | null {
  return item.at ? formatWaiting(item.at) : null;
}

/** One close action per card. The consequence says what stays. */
function CloseChoice({
  onClose,
  consequence,
}: {
  onClose: () => void;
  consequence: string;
}) {
  return (
    <li>
      <Button variant="quiet" onClick={onClose}>
        Close
      </Button>
      <span className="field-help">{consequence}</span>
    </li>
  );
}

/** The inline actions for the expanded item. The safe choice comes first. */
function Actions({
  item,
  handlers,
  primary,
  timezone,
  onCancel,
}: {
  item: QueueItem;
  handlers: QueueHandlers;
  primary: boolean;
  timezone?: string;
  onCancel: () => void;
}) {
  const main = primary ? "primary" : "secondary";
  const [fileError, setFileError] = useState<string | null>(null);
  switch (item.kind) {
    case "Deadline": {
      const limit = (item.decision?.extensionsUsed ?? 0) >= 2;
      const name = item.decision?.holderName ?? "the holder";
      return (
        <ul className="queue__choices" role="list">
          <li>
            <Button
              variant={main}
              icon="clock"
              disabled={limit}
              onClick={() => handlers.onDecision(item, "extend")}
            >
              {limit ? "Extension limit reached" : "Extend 6 hours"}
            </Button>
            <span className="field-help">
              The deadline moves 6 hours. Nothing is marked missed.
            </span>
          </li>
          <li>
            <Button variant="danger" onClick={() => handlers.onMarkMissed(item)}>
              Mark missed
            </Button>
            <span className="field-help">
              {name} never gets this track again. It moves on without them.
            </span>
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
          <CloseChoice
            onClose={onCancel}
            consequence="Close this card. The deadline stays where it is."
          />
        </ul>
      );
    }
    case "Outage":
      return (
        <>
          <Button
            variant={main}
            icon="clock"
            onClick={() => handlers.onDecision(item, "extend")}
          >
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
              Send them the message
            </Button>
          ) : null}
        </>
      );
    case "Expiry": {
      // Four equal choices, each with what it does (owner decision: no
      // primary). The choices sit on the card: no extra dialog step.
      const name = item.decision?.holderName ?? "this person";
      const choices: Array<[ExpiryAction, string, string]> = [
        ["pause", `Pause ${name}`, "No offers until you resume them on Participants."],
        [
          "cooldown",
          `Pause ${name} 24 h`,
          `Offers to ${name} start again on ${formatInstant(nowSecs() + 24 * 3600, timezone)}.`,
        ],
        ...(item.decision?.canReoffer
          ? ([["reoffer", "Offer again", `${name} gets ${item.trackCode} again now.`]] as Array<
              [ExpiryAction, string, string]
            >)
          : []),
        ["ignore", "Close", "Close this alert. The track stays in the queue."],
      ];
      return (
        <ul className="queue__choices" role="list">
          {choices.map(([action, label, consequence]) => (
            <li key={action}>
              <Button variant="secondary" onClick={() => handlers.onDecision(item, action)}>
                {label}
              </Button>
              <span className="field-help">{consequence}</span>
            </li>
          ))}
        </ul>
      );
    }
    case "Extension":
      return (
        <ul className="queue__choices" role="list">
          <li>
            <Button
              variant={main}
              icon="check"
              onClick={() => handlers.onDecision(item, "approve")}
            >
              Approve {item.decision?.requestedHours ?? 6} hours
            </Button>
            <span className="field-help">
              The deadline moves
              {item.decision?.newDeadline ? ` to ${item.decision.newDeadline}` : ""}.
              The holder gets a message.
            </span>
          </li>
          <li>
            <Button
              variant="danger"
              onClick={() => handlers.onDecision(item, "refuse")}
            >
              Refuse
            </Button>
            <span className="field-help">
              The deadline stays. The holder gets a message.
            </span>
          </li>
          <CloseChoice
            onClose={onCancel}
            consequence="Close this card. The decision stays in the queue."
          />
        </ul>
      );
    case "Fill-in":
      // No candidate means no appointment: the engine already knows there is
      // nobody to offer, so the card names the only action that can succeed.
      if (item.passOnly || item.decision?.passOnly) {
        return (
          <ul className="queue__choices" role="list">
            <li>
              <Button
                variant="secondary"
                icon="check"
                onClick={() => handlers.onPassFillIn(item)}
              >
                Pass the track unchanged
              </Button>
              <span className="field-help">
                No person can take this track now. The track goes on unchanged
                when the next round opens. You cannot undo it.
              </span>
            </li>
            <CloseChoice
              onClose={onCancel}
              consequence="Close this card. The track waits for another call."
            />
          </ul>
        );
      }
      return (
        <ul className="queue__choices" role="list">
          <li>
            <Button
              variant={main}
              icon="shuffle"
              onClick={() => handlers.onAppointFillIn(item)}
            >
              Appoint a fill-in
            </Button>
            <span className="field-help">
              Choose a person for the track in this round. The track waits
              otherwise and goes on unchanged when the round closes.
            </span>
          </li>
          <CloseChoice
            onClose={onCancel}
            consequence="Close this card. The track waits for another call."
          />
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
            <Button
              variant="secondary"
              onClick={() => handlers.onLateSeed(item, false)}
            >
              Decline
            </Button>
            <span className="field-help">
              The seed is discarded. {item.personName ?? "The person"} gets a
              short note. The event does not change.
            </span>
          </li>
          <CloseChoice
            onClose={onCancel}
            consequence="Close this card. The seed waits for your decision."
          />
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
        <Button
          variant={main}
          icon="calendar"
          onClick={handlers.onOpenPlanner}
        >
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
        <Button
          variant={main}
          icon="mail"
          onClick={handlers.onReviewSeeds}
        >
          Review participants
        </Button>
      );
    default:
      return null;
  }
}

function Meta({ item }: { item: QueueItem }) {
  const time = when(item);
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
}: {
  item: QueueItem;
  unseen: boolean;
  onOpen: () => void;
}) {
  const time = when(item);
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
      {/* The summary opens the item; the badge says its state, so "Open"
          never reads like an open round. */}
      <button
        type="button"
        className="link-button queue-row__summary"
        onClick={onOpen}
      >
        {/* The name keeps the visible text (WCAG 2.5.3). */}
        <span className="visually-hidden">Open:</span> {item.summary}
      </button>
      <span className="queue-row__time">{time ?? ""}</span>
      {/* "Needs a call" means the host has not opened this item yet, so it
          keeps its meaning instead of repeating on every row (MSW-264). */}
      {unseen ? (
        <button
          type="button"
          className="status-chip status-chip--warn queue-row__open"
          aria-label={`Needs a call: ${item.summary}`}
          onClick={onOpen}
        >
          <Icon name="alert" size={14} />
          <span>Needs a call</span>
        </button>
      ) : (
        <span aria-hidden="true" />
      )}
    </li>
  );
}

/**
 * The expiries that Dismiss all can close: a person with two or more strikes,
 * or with more than one expiry in the batch, stays a single row for the host
 * to decide.
 */
export function batchDismissable(items: QueueItem[]): QueueItem[] {
  const expiries = items.filter((item) => item.kind === "Expiry");
  const count = new Map<string, number>();
  for (const item of expiries) {
    const holder = item.decision?.holderId ?? item.id;
    count.set(holder, (count.get(holder) ?? 0) + 1);
  }
  return expiries.filter(
    (item) =>
      (item.decision?.holderStrikes ?? 0) < 2 &&
      count.get(item.decision?.holderId ?? item.id) === 1,
  );
}

export function Queue({
  items,
  handlers,
  empty,
  primary = true,
  timezone,
}: {
  items: QueueItem[];
  handlers: QueueHandlers;
  empty: ReactNode;
  timezone?: string;
  /** False while another card owns the page's single primary action. */
  primary?: boolean;
}) {
  const [openId, setOpenId] = useState<string | null>(null);
  // Cancel closes the card without a decision; the item stays in the list.
  const [closedId, setClosedId] = useState<string | null>(null);
  // A row is unseen until the host opens it once. The badge then goes away,
  // because its job (say "look at this") is done.
  const [seen, setSeen] = useState<ReadonlySet<string>>(() => new Set());
  const open = (id: string) => {
    setSeen((previous) =>
      previous.has(id) ? previous : new Set(previous).add(id),
    );
    setOpenId(id);
  };
  if (items.length === 0) {
    return <>{empty}</>;
  }
  const first = items[0]!;
  const expanded =
    openId !== null
      ? items.find((item) => item.id === openId) ?? null
      : closedId === first.id
        ? null
        : first;
  const expiries = batchDismissable(items).filter(
    // The next-step card has its own Dismiss. The batch closes the rows that
    // the list shows, so its count always matches those rows.
    (item) => item !== expanded,
  );
  const rest = items.filter((item) => item !== expanded);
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
    />
  ));

  return (
    <div className="queue">
      {expanded ? (
        <section
          className="card next-call"
          aria-labelledby="next-call-title"
          {...turn(expanded)}
        >
          <div className="next-call__copy">
            <div className="next-call__head">
              <Eyebrow as="span">Next step</Eyebrow>
              <Meta item={expanded} />
            </div>
            <h2 className="queue__title" id="next-call-title" tabIndex={-1}>
              {expanded.title}
            </h2>
            <p className="queue__consequence">
              {expanded.consequence}
              {expanded.kind === "Outage" &&
              expanded.outageFrom != null &&
              expanded.outageTo != null ? (
                <>
                  {" "}
                  {outageWindowLine(
                    expanded.outageFrom,
                    expanded.outageTo,
                    timezone,
                  )}
                </>
              ) : null}
            </p>
          </div>
          <div className="queue__actions">
            <Actions
              item={expanded}
              handlers={handlers}
              primary={primary}
              timezone={timezone}
              onCancel={() => {
                setOpenId(null);
                setClosedId(expanded.id);
              }}
            />
          </div>
        </section>
      ) : null}
      {rows.length > 0 ? (
        <section className="card queue__more" aria-labelledby="queue-more-title">
          <div className="queue__more-head">
            <h3 id="queue-more-title">
              {expanded ? "Also waiting" : "Waiting for a call"}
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
                      handlers.onDecision(expiry, "ignore");
                    }
                  }}
                >
                  Dismiss all {expiries.length} expired offers
                </button>
                <span className="field-help" id="dismiss-all-help">
                  Close these alerts. The tracks stay in the queue. Each
                  expired offer still counts for that person.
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
