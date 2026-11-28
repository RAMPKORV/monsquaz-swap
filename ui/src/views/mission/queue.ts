// The host decision queue. Mission control shows the most urgent item as the
// "Next call" and the rest as compact numbered rows.

import type { Decision, MissionControl } from "../../types";

export type QueueKind =
  | "Bot"
  | "Deadline"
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
};

const priority: Record<QueueKind, number> = {
  Bot: 0,
  Deadline: 1,
  Extension: 2,
  "Fill-in": 3,
  "Late seed": 4,
  Offer: 5,
  Delivery: 6,
  Seeds: 7,
  Schedule: 8,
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
      decided.add(item.trackCode);
    }
    items.push(item);
  }
  const current = mission.rounds.find((row) => row.state === "current");
  if (current && current.kind === "exchange") {
    current.cells.forEach((cell, index) => {
      const code = current.trackCodes[index];
      if (cell !== "gap" || !code || decided.has(code)) {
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
  for (const seed of mission.lateSeeds) {
    items.push({
      id: `late-${seed.id}`,
      kind: "Late seed",
      title: `${seed.displayName} sent a late seed`,
      summary: `Track ${seed.trackCode} arrived after the seed deadline`,
      consequence:
        "Accept adds the seed and one round to the event. Decline keeps the roster as it is. The sender gets a message either way.",
      at: seed.createdAt,
      lateSeedId: seed.id,
      trackCode: seed.trackCode,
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
