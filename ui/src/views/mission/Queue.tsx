import { useState } from "react";
import type { ReactNode } from "react";
import { Button, Eyebrow } from "../../components";
import { Icon, type IconName } from "../../icons";
import { formatRelative } from "../../format";
import type { QueueItem } from "./queue";

export type QueueHandlers = {
  onDecision: (item: QueueItem, action: "extend" | "wait" | "approve" | "refuse") => void;
  onMarkMissed: (item: QueueItem) => void;
  onAppointFillIn: (item: QueueItem) => void;
  onLateSeed: (item: QueueItem, accept: boolean) => void;
  onOpenSettings: () => void;
  onOpenPlanner: () => void;
  onReviewSeeds: () => void;
};

const kindIcon: Record<string, IconName> = {
  Bot: "bot",
  Deadline: "clock",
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
}: {
  item: QueueItem;
  handlers: QueueHandlers;
  primary: boolean;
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
        </>
      );
    }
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
          <Button variant={main} onClick={() => handlers.onLateSeed(item, true)}>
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
  if (items.length === 0) {
    return <>{empty}</>;
  }
  const expanded = items.find((item) => item.id === openId) ?? items[0]!;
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
          <Actions item={expanded} handlers={handlers} primary={primary} />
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
