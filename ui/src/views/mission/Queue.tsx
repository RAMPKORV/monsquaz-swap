// The host decision queue. Mission control shows the most urgent item as the
// "Next call" and the rest as compact numbered rows.

import type { Decision, LateSeed, MissionControl } from "../../types";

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
  /** False when the host review refuses the late seed. */
  lateSeedAllowed?: boolean;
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
    consequence =
      mode === "Classic"
        ? "Extend gives the holder 6 more hours. Mark missed counts the pair as seen; the track passes on unchanged or goes to a fill-in. Keep waiting leaves this open."
        : "Extend gives the holder 6 more hours. Mark missed counts the pair as seen and the track goes back to the queue. Keep waiting leaves this open.";
  } else if (kind === "Extension") {
    consequence = `${decision.detail} Approve moves the deadline${
      decision.newDeadline ? ` to ${decision.newDeadline}` : ""
    }. Refuse keeps it. The holder gets a message either way.`;
  } else if (kind === "Expiry") {
    consequence = `${decision.detail} Pause the participant, set a 24-hour cooldown, ignore the expiry, or re-offer when the rule allows.`;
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
  };
}

function plural(count: number, noun: string): string {
  return `${count} ${noun}${count === 1 ? "" : "s"}`;
}

function lateSeedItem(seed: LateSeed): QueueItem {
  const { allowed, reason, lateJoinerQuota, trackMinEditors } = seed.feasibility;
  const decline = `Decline sends ${seed.displayName} a short note.`;
  const quotas =
    lateJoinerQuota !== null && trackMinEditors !== null
      ? ` ${seed.displayName} gets ${plural(lateJoinerQuota, "claim")}. The track needs ${plural(trackMinEditors, "editor")} and goes first until it has them.`
      : "";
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
    lateSeedAllowed: allowed,
  };
}

/** Build the queue, most urgent first. */
export function buildQueue(mission: MissionControl): QueueItem[] {
  const event = mission.event;
  if (!event) {
    return [];
  }
  const items: QueueItem[] = [];
  if (mission.bot.status === "Offline" || mission.bot.status === "Reconnecting") {
    items.push({
      id: "bot",
      kind: "Bot",
      title:
        mission.bot.status === "Offline" ? "The bot is offline" : "The bot is reconnecting",
      summary: mission.bot.detail,
      consequence: `${mission.bot.detail} Offers, reminders, and receipts wait in the outbox. A file sent now may need a resend.`,
      at: null,
    });
  }
  const decided = new Set<string>();
  for (const decision of mission.decisions) {
    const item = fromDecision(decision, event.mode);
    if (item.trackCode) {
      decided.add(`${item.trackCode}|${item.roundNo ?? 0}`);
    }
    items.push(item);
  }
  // The seed round card lists late seeds while Round 1 is open. An active
  // async event reviews them here (MSW-091).
  if (event.mode === "Async" && !event.seedRoundOpen) {
    for (const seed of mission.lateSeeds) {
      items.push(lateSeedItem(seed));
    }
  }
  const current = mission.rounds.find((row) => row.state === "current");
  if (current && current.kind === "exchange") {
    current.cells.forEach((cell, index) => {
      const code = current.trackCodes[index];
      if (
        cell !== "gap" ||
        !code ||
        decided.has(`${code}|${current.round}`)
      ) {
        return;
      }
      items.push({
        id: `fill-in-${code}-${current.round}`,
        kind: "Fill-in",
        title: `Track ${code} needs a fill-in`,
        summary: `Track ${code} has no holder in R${String(current.round).padStart(2, "0")}`,
        consequence:
          "Appoint a fill-in to edit the track in this round. Without one, the track passes on unchanged when the round closes.",
        at: current.deadlineAt,
        trackCode: code,
        roundNo: current.round,
      });
    });
  }
  return items.sort((left, right) => {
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
import { formatRelative } from "../../format";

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
  onReviewExpiry: (item: QueueItem) => void;
  onLateSeed: (item: QueueItem, accept: boolean) => void;
  /** MSW-201: pick a file and add it for the person on this card. */
  onAddFile: (item: QueueItem) => Promise<void>;
  onOpenSettings: () => void;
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
  return item.at ? formatRelative(item.at) : null;
}

function index(position: number): string {
  return String(position + 1).padStart(2, "0");
}

/** The inline actions for the expanded item. The first one is the primary. */
function Actions({
  item,
  handlers,
  primary,
  onAddFile,
}: {
  item: QueueItem;
  handlers: QueueHandlers;
  primary: boolean;
  onAddFile: () => void;
}) {
  const main = primary ? "primary" : "secondary";
  switch (item.kind) {
    case "Deadline": {
      const limit = (item.decision?.extensionsUsed ?? 0) >= 2;
      return (
        <>
          <Button
            variant={main}
            icon="clock"
            disabled={limit}
            onClick={() => handlers.onDecision(item, "extend")}
          >
            {limit ? "Extension limit reached" : "Extend 6 hours"}
          </Button>
          <Button variant="danger" onClick={() => handlers.onMarkMissed(item)}>
            Mark turn missed
          </Button>
          <Button variant="quiet" onClick={() => handlers.onDecision(item, "wait")}>
            Keep waiting
          </Button>
          <Button
            variant="secondary"
            icon="file"
            disabled={!item.decision?.participantId}
            onClick={onAddFile}
          >
            Add their file…
          </Button>
          {!item.decision?.participantId ? (
            <small className="queue__hint">
              This card has no person to add a file for.
            </small>
          ) : null}
        </>
      );
    }
    case "Outage":
      return (
        <Button
          variant={main}
          icon="clock"
          onClick={() => handlers.onDecision(item, "extend")}
        >
          Extend by the outage length
        </Button>
      );
    case "Expiry":
      return (
        <Button
          variant={main}
          icon="alert"
          onClick={() => handlers.onReviewExpiry(item)}
        >
          Review expiry
        </Button>
      );
    case "Extension":
      return (
        <>
          <Button
            variant={main}
            icon="check"
            onClick={() => handlers.onDecision(item, "approve")}
          >
            Approve {item.decision?.requestedHours ?? 6} hours
          </Button>
          <Button variant="danger" onClick={() => handlers.onDecision(item, "refuse")}>
            Refuse
          </Button>
        </>
      );
    case "Fill-in":
      return (
        <Button
          variant={main}
          icon="shuffle"
          onClick={() => handlers.onAppointFillIn(item)}
        >
          Appoint a fill-in
        </Button>
      );
    case "Late seed":
      return (
        <>
          <Button
            variant={main}
            disabled={item.lateSeedAllowed === false}
            onClick={() => handlers.onLateSeed(item, true)}
          >
            Accept seed
          </Button>
          <Button variant="secondary" onClick={() => handlers.onLateSeed(item, false)}>
            Decline
          </Button>
        </>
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
        <Button
          variant={main}
          icon="users"
          onClick={handlers.onReviewSeeds}
        >
          Review participants
        </Button>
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
  position,
  onOpen,
}: {
  item: QueueItem;
  position: number;
  onOpen: () => void;
}) {
  const time = when(item);
  return (
    <li className="queue-row">
      <span className="queue-row__index code">{index(position)}</span>
      <span className="queue-row__kind">
        <Icon name={kindIcon[item.kind] ?? "alert"} size={14} />
        {item.kind}
      </span>
      <span className="queue-row__summary">{item.summary}</span>
      <span className="queue-row__time">{time ?? ""}</span>
      <Button
        variant="quiet"
        ariaLabel={`Open: ${item.title}`}
        onClick={onOpen}
      >
        Open
      </Button>
    </li>
  );
}

export function Queue({
  items,
  handlers,
  empty,
  primary = true,
}: {
  items: QueueItem[];
  handlers: QueueHandlers;
  empty: ReactNode;
  /** False while another card owns the page's single primary action. */
  primary?: boolean;
}) {
  const [openId, setOpenId] = useState<string | null>(null);
  const [fileError, setFileError] = useState<string | null>(null);
  if (items.length === 0) {
    return <>{empty}</>;
  }
  const expanded = items.find((item) => item.id === openId) ?? items[0]!;
  async function addFile() {
    setFileError(null);
    try {
      await handlers.onAddFile(expanded);
    } catch (error) {
      setFileError(
        typeof error === "string"
          ? error
          : error instanceof Error
            ? error.message
            : "The file was not added. Choose it again.",
      );
    }
  }
  const rest = items.filter((item) => item !== expanded);
  const rows = rest.map((item) => (
    <Row
      key={item.id}
      item={item}
      position={items.indexOf(item)}
      onOpen={() => setOpenId(item.id)}
    />
  ));

  return (
    <div className="queue">
      <section className="card next-call" aria-labelledby="next-call-title">
        <div className="next-call__head">
          <Eyebrow as="span">Next call</Eyebrow>
          <Meta item={expanded} />
        </div>
        <h2 className="queue__title" id="next-call-title" tabIndex={-1}>
          {expanded.title}
        </h2>
        <p className="queue__consequence">{expanded.consequence}</p>
        <div className="queue__actions">
          <Actions
            item={expanded}
            handlers={handlers}
            primary={primary}
            onAddFile={() => void addFile()}
          />
          {fileError ? (
            <small className="queue__hint row-error" role="alert">
              {fileError}
            </small>
          ) : null}
        </div>
      </section>
      {rows.length > 0 ? (
        <section className="card queue__more" aria-label="Also waiting">
          <ol className="queue__rows">{rows}</ol>
        </section>
      ) : null}
    </div>
  );
}
