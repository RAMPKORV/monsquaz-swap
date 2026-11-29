import { useEffect, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { pickFile } from "../pick";
import type {
  Decision,
  EventSummary,
  FillInReview,
  MissionControl,
  PackInfo,
} from "../types";
import {
  Button,
  Dialog,
  Eyebrow,
  Field,
  PageHeader,
  Skeleton,
  StatusChip,
} from "../components";
import { FillInLauncher, type FillInTarget } from "../FillInLauncher";
import { Icon } from "../icons";
import {
  formatInstant,
  formatWeekdayDay,
  nowSecs,
  parseZonedInput,
  toZonedInput,
} from "../format";
import { JoinInstructions } from "./JoinInstructions";
import { Queue, type QueueHandlers } from "./mission/Queue";
import { RoundRows } from "./mission/RoundRows";
import { buildQueue, type QueueItem } from "./mission/Queue";
import {
  missionPhaseLine,
  packMake,
  packNoun,
  quietLine,
  roundName,
} from "./mission/phase";
import { lengthSummary } from "./mission/length";

export function MissionControlView({
  data,
  timezone,
  botConfigured,
  onAction,
  onDecision,
  onNavigate,
  onUploadPack,
  onOpenSeedRound,
  onCloseSeedRound,
  onExtendSeedDeadline,
  onDecideLateSeed,
  onMoveRoundDeadline,
  onLoadFillInReview,
  onAssignFillIn,
  onPassFillIn,
  onStartFillInList,
  onAddFile,
}: {
  data: MissionControl;
  timezone?: string;
  botConfigured: boolean;
  onAction: (label: string) => void;
  onDecision: (decision: Decision, action: string) => void;
  onNavigate: (view: "audit" | "settings" | "setup") => void;
  onUploadPack: (path: string) => Promise<PackInfo>;
  onOpenSeedRound: (deadlineAt: number, channelId: string | null) => Promise<void>;
  onCloseSeedRound: () => Promise<void>;
  onExtendSeedDeadline: (deadlineAt: number) => Promise<void>;
  onDecideLateSeed: (id: string, accept: boolean) => Promise<void>;
  onMoveRoundDeadline: (
    roundNo: number,
    deadlineAt: number,
    reason: string,
  ) => Promise<void>;
  onLoadFillInReview: (
    trackCode: string,
    roundNo: number,
  ) => Promise<FillInReview>;
  onAssignFillIn: (
    trackCode: string,
    roundNo: number,
    participantId: string,
    dueAt?: number,
  ) => Promise<void>;
  onPassFillIn: (trackCode: string, roundNo: number) => Promise<void>;
  /** MSW-201: add a file for a participant who cannot send it. */
  onAddFile: (participantId: string, path: string) => Promise<void>;
  onStartFillInList?: (
    trackCode: string,
    roundNo: number,
    participantIds: string[],
  ) => Promise<void>;
}) {
  const query = new URLSearchParams(window.location.search);
  const [confirmReveal, setConfirmReveal] = useState(
    query.get("dialog") === "reveal",
  );
  const [confirmLock, setConfirmLock] = useState(query.get("dialog") === "lock");
  const [confirmMiss, setConfirmMiss] = useState<QueueItem | null>(null);
  const [moveDeadline, setMoveDeadline] = useState<string | null>(null);
  const [expiryDecision, setExpiryDecision] = useState<QueueItem | null>(() =>
    query.get("dialog") === "expiry"
      ? (buildQueue(data).find((entry) => entry.kind === "Expiry") ?? null)
      : null,
  );
  const [fillInTarget, setFillInTarget] = useState<FillInTarget | null>(() => {
    if (query.get("dialog") !== "fillin") {
      return null;
    }
    const item = buildQueue(data).find((entry) => entry.kind === "Fill-in");
    if (!item?.trackCode) {
      return null;
    }
    const event = data.event;
    return {
      trackCode: item.trackCode,
      roundNo: item.roundNo ?? 2,
      holderName: item.decision?.holderName ?? null,
      holderState: item.decision?.holderState ?? "Gap · no holder",
      deadlineAt:
        event && event.round === item.roundNo
          ? (event.roundDeadlineAt ?? null)
          : null,
    };
  });

  if (data.firstRun || !data.event) {
    return <FirstRun botConfigured={botConfigured} onAction={onAction} />;
  }

  const event = data.event;
  const queue = buildQueue(data);
  const zone = timezone;
  const moveDeadlineAt = moveDeadline
    ? parseZonedInput(moveDeadline, zone)
    : Number.NaN;
  const moveDeadlineValid =
    Number.isFinite(moveDeadlineAt) &&
    moveDeadlineAt > (event?.roundDeadlineAt ?? nowSecs()) + 60 &&
    moveDeadlineAt <= nowSecs() + 365 * 86_400;
  const joinCopyPrimary =
    event.phase === "seed-round" &&
    !(
      event.seedDeadlineAt !== null && event.seedDeadlineAt <= nowSecs()
    ) &&
    !allSeedsIn(event);
  const joinPage = event.stage === "Setup" || event.stage === "Join phase";
  const queuePrimary =
    !joinCopyPrimary && (!joinPage || data.lateSeeds.length > 0);

  const handlers: QueueHandlers = {
    onDecision: (item, action) => {
      if (item.decision) {
        onDecision(item.decision, action);
      }
    },
    onMarkMissed: (item) => setConfirmMiss(item),
    onReviewExpiry: (item) => setExpiryDecision(item),
    onAppointFillIn: (item) => {
      const roundNo = item.roundNo ?? 2;
      setFillInTarget({
        trackCode: item.trackCode ?? "",
        roundNo,
        holderName: item.decision?.holderName ?? null,
        holderState: item.decision?.holderState ?? "Gap · no holder",
        deadlineAt:
          roundNo === event.round ? (event.roundDeadlineAt ?? null) : null,
      });
    },
    onLateSeed: (item, accept) => {
      if (item.lateSeedId) {
        void onDecideLateSeed(item.lateSeedId, accept);
      }
    },
    onAddFile: async (item) => {
      // The person and the turn are known; the host picks only the file.
      const participantId = item.decision?.participantId;
      if (!participantId) {
        throw new Error("This card has no person to add a file for.");
      }
      const path = await pickFile();
      if (!path) {
        return;
      }
      await onAddFile(participantId, path);
    },
    onOpenSettings: () => onNavigate("settings"),
    onOpenPlanner: () => onAction("Open schedule planner"),
    onReviewSeeds: () => onAction("Review participants"),
  };

  return (
    <div className="view mission">
      <PageHeader
        title={event.name}
        description={missionPhaseLine(event, zone, data.asyncOverview)}
      />

      <p
        className={`privacy-line${
          event.openSchedule ? " privacy-line--warn" : ""
        }`}
      >
        <Icon name={event.openSchedule ? "eye-off" : "shield"} size={16} />
        {event.openSchedule
          ? "Open schedule is on. Everyone can see who edits which track in each round. Seed owners, titles, and comments stay hidden until the reveal."
          : "Participants are anonymous to each other until the reveal. You can see the mapping."}
      </p>

      {event.stage === "Join phase" ? (
        <JoinInstructions
          formats={data.join.formats}
          maxMib={data.join.maxFileMib}
          exampleTimezone={zone}
          openSchedule={event.openSchedule}
          showOpenBanner={false}
          exchangeRounds={event.exchangeRounds}
          handoffPolicy={event.handoffPolicy}
          mode={event.mode}
          primary={joinCopyPrimary}
        />
      ) : null}

      {event.stage === "Setup" || event.stage === "Join phase" ? (
        <SeedRoundCard
          event={event}
          lateSeeds={data.lateSeeds}
          zone={zone}
          joinCopyPrimary={joinCopyPrimary}
          onUploadPack={onUploadPack}
          onOpenSeedRound={onOpenSeedRound}
          onCloseSeedRound={onCloseSeedRound}
          onExtendSeedDeadline={onExtendSeedDeadline}
          onDecideLateSeed={onDecideLateSeed}
        />
      ) : null}

      <div className="mission-grid">
        <div className="mission-main">
          <Queue
            items={queue}
            handlers={handlers}
            primary={queuePrimary}
            empty={
              <QuietState
                event={event}
                zone={zone}
                overview={data.asyncOverview}
                nextAction={data.nextAction}
                onAction={onAction}
                onConfirmReveal={() => setConfirmReveal(true)}
                onConfirmLock={() => setConfirmLock(true)}
              />
            }
          />

          {data.asyncOverview ? (
            <AsyncCard
              data={data}
              zone={zone}
              onAction={onAction}
            />
          ) : null}

          {data.rounds.length > 0 ? (
            <section className="card rounds-card" aria-labelledby="rounds-title">
              <div className="card__header">
                <div>
                  <h2 id="rounds-title">Rounds</h2>
                  <p className="card__subtitle">
                    {roundName(1)} is the seed round. Each cell is one track.
                  </p>
                </div>
                {event.phase === "exchange-round" ? (
                  <div className="header-actions">
                    <Button
                      variant="quiet"
                      icon="clock"
                      onClick={() => {
                        setMoveDeadline(
                          toZonedInput(
                            (event.roundDeadlineAt ?? nowSecs() + 24 * 3600) +
                              3600,
                            zone,
                          ),
                        );

                      }}
                    >
                      Move deadline
                    </Button>
                  </div>
                ) : null}
              </div>
              <RoundRows
                rows={data.rounds}
                revealState={
                  event.phase === "revealed"
                    ? "done"
                    : event.phase === "rounds-complete"
                      ? "current"
                      : "planned"
                }
              />
            </section>
          ) : null}

          <ActivityCard data={data} onNavigate={onNavigate} />
        </div>

        <aside className="mission-aside" aria-label="Event facts">
          <section className="card facts-card" aria-labelledby="event-facts-title">
            <div className="card__header">
              <h2 id="event-facts-title">Event facts</h2>
            </div>
            <dl className="facts">
              {data.facts
                .filter((fact) => fact.label !== "Timezone")
                .map((fact) => (
                  <div className="facts__row" key={fact.label}>
                    <dt>{fact.label}</dt>
                    <dd>{fact.value}</dd>
                  </div>
                ))}
              {event.revealEstimateAt ? (
                <div className="facts__row">
                  <dt>Reveal estimate</dt>
                  <dd>
                    About {formatWeekdayDay(event.revealEstimateAt, zone)}
                  </dd>
                </div>
              ) : null}
            </dl>
            <p className="facts__zone">
              <Icon name="clock" size={14} />
              Times in {zone ?? "UTC"}
            </p>
            <Button
              variant="quiet"
              icon="settings"
              onClick={() => onNavigate("settings")}
            >
              App settings
            </Button>
          </section>
        </aside>
      </div>

      {confirmMiss ? (
        <Dialog
          title="Mark the turn missed?"
          initialFocusId="keep-waiting"
          onClose={() => setConfirmMiss(null)}
          footer={
            <>
              <Button
                id="keep-waiting"
                variant="quiet"
                onClick={() => setConfirmMiss(null)}
              >
                Keep waiting
              </Button>
              <Button
                variant="danger"
                onClick={() => {
                  if (confirmMiss.decision) {
                    onDecision(confirmMiss.decision, "missed");
                  }
                  setConfirmMiss(null);
                }}
              >
                Mark turn missed
              </Button>
            </>
          }
        >
          <p>
            The pair counts as seen. The track passes on unchanged or goes to a
            fill-in when the round closes. This cannot be undone.
          </p>
          <p className="dialog__meta">
            Keep waiting leaves the decision open and changes nothing.
          </p>
        </Dialog>
      ) : null}

      {confirmLock ? (
        <Dialog
          title="Lock the roster?"
          initialFocusId="lock-cancel"
          onClose={() => setConfirmLock(false)}
          footer={
            <>
              <Button
                id="lock-cancel"
                variant="secondary"
                onClick={() => setConfirmLock(false)}
              >
                Cancel
              </Button>
              <Button
                variant="primary"
                onClick={() => {
                  setConfirmLock(false);
                  onAction("Lock roster");
                }}
              >
                Lock roster
              </Button>
            </>
          }
        >
          <p>
            Seed intake closes. Anyone without a seed becomes a fill-in. The app
            keeps every submitted seed and builds the draft schedule next. This
            cannot be undone without a host decision.
          </p>
        </Dialog>
      ) : null}

      {confirmReveal ? (
        <Dialog
          title="Reveal the event?"
          initialFocusId="reveal-cancel"
          onClose={() => setConfirmReveal(false)}
          footer={
            <>
              <Button
                id="reveal-cancel"
                variant="secondary"
                onClick={() => setConfirmReveal(false)}
              >
                Cancel
              </Button>
              <Button
                variant="danger"
                onClick={() => {
                  setConfirmReveal(false);
                  onAction("Reveal event");
                }}
              >
                Reveal event
              </Button>
            </>
          }
        >
          <p>
            Credits, participant names, and the assignment history become
            public in the reveal channel. This ends anonymity and cannot be
            undone. If the bot is offline, the message waits in the queue. Make
            sure every track is final before you continue.
          </p>
        </Dialog>
      ) : null}

      {expiryDecision?.decision ? (
        <Dialog
          title="Expiry decision"
          initialFocusId="expiry-pause"
          onClose={() => setExpiryDecision(null)}
          footer={
            <>
              <Button variant="quiet" onClick={() => setExpiryDecision(null)}>
                Cancel
              </Button>
              <Button
                id="expiry-pause"
                variant="primary"
                icon="pause"
                onClick={() => {
                  onDecision(expiryDecision.decision!, "pause");
                  setExpiryDecision(null);
                }}
              >
                Pause participant
              </Button>
            </>
          }
        >
          <p>{expiryDecision.decision.detail}</p>
          <p className="dialog__meta">
            The pair is not seen. Pause the participant, set a 24-hour cooldown,
            ignore the expiry, or re-offer the same track when the rule allows.
          </p>
          <div className="header-actions">
            <Button
              variant="secondary"
              onClick={() => {
                onDecision(expiryDecision.decision!, "cooldown");
                setExpiryDecision(null);
              }}
            >
              24-hour cooldown
            </Button>
            {expiryDecision.decision.canReoffer ? (
              <Button
                variant="secondary"
                icon="shuffle"
                onClick={() => {
                  onDecision(expiryDecision.decision!, "reoffer");
                  setExpiryDecision(null);
                }}
              >
                Re-offer the track
              </Button>
            ) : null}
            <Button
              variant="quiet"
              onClick={() => {
                onDecision(expiryDecision.decision!, "ignore");
                setExpiryDecision(null);
              }}
            >
              Ignore the expiry
            </Button>
          </div>
        </Dialog>
      ) : null}

      {fillInTarget ? (
        <FillInLauncher
          key={`${fillInTarget.trackCode}-${fillInTarget.roundNo}`}
          target={fillInTarget}
          flow={event.fillInFlow}
          timezone={zone}
          editWindowHours={event.fillInWindowHours}
          claimWindowHours={event.fillInClaimWindowHours}
          onLoadReview={onLoadFillInReview}
          onOffer={async (participantId, dueAt) => {
            await onAssignFillIn(
              fillInTarget.trackCode,
              fillInTarget.roundNo,
              participantId,
              dueAt,
            );
          }}
          onStartList={async (participantIds) => {
            if (!onStartFillInList) {
              throw new Error("The ordered list is not available.");
            }
            await onStartFillInList(
              fillInTarget.trackCode,
              fillInTarget.roundNo,
              participantIds,
            );
          }}
          onClose={() => setFillInTarget(null)}
          onPassUnchanged={async () => {
            await onPassFillIn(
              fillInTarget.trackCode,
              fillInTarget.roundNo,
            );
          }}
        />
      ) : null}

      {moveDeadline ? (
        <Dialog
          title={`Move the ${roundName(event.round)} deadline`}
          onClose={() => setMoveDeadline(null)}
          footer={
            <>
              <Button variant="quiet" onClick={() => setMoveDeadline(null)}>
                Keep the deadline
              </Button>
              <Button
                variant="primary"
                disabled={!moveDeadlineValid}
                onClick={async () => {
                  if (!moveDeadlineValid) {
                    return;
                  }
                  await onMoveRoundDeadline(
                    event.round,
                    moveDeadlineAt,
                    "host moved the round deadline",
                  );
                  setMoveDeadline(null);
                }}
              >
                Move deadline
              </Button>
            </>
          }
        >
          <p>
            The new deadline applies to offered, claimed, and overdue work in{" "}
            {roundName(event.round)}. Overdue work returns to claimed. Later
            individual extensions are preserved. Submitted work stays final.
          </p>
          <Field
            label="New deadline"
            htmlFor="move-round-deadline"
            helpId="move-round-deadline-help"
            help="The time uses the event timezone. The bot sends the new time to every holder."
          >
            <input
              id="move-round-deadline"
              className="input"
              type="datetime-local"
              aria-describedby="move-round-deadline-help"
              aria-invalid={!moveDeadlineValid}
              min={toZonedInput((event.roundDeadlineAt ?? nowSecs()) + 60, zone)}
              max={toZonedInput(nowSecs() + 365 * 86_400, zone)}
              value={moveDeadline}
              onChange={(event) => setMoveDeadline(event.target.value)}
            />
          </Field>
          {!moveDeadlineValid ? (
            <p className="field-help field-help--danger" role="alert">
              Choose a deadline after the current one and within the next year.
            </p>
          ) : null}
        </Dialog>
      ) : null}
    </div>
  );
}

/** Every expected seed is in: the seeders without a track count is zero. */
function allSeedsIn(event: EventSummary): boolean {
  const expectedSeeders = Math.max(0, event.participants - event.fillIns);
  return expectedSeeders > 0 && event.seeded >= expectedSeeders;
}

function QuietState({
  event,
  zone,
  overview,
  nextAction,
  onAction,
  onConfirmReveal,
  onConfirmLock,
}: {
  event: EventSummary;
  zone?: string;
  overview?: MissionControl["asyncOverview"];
  nextAction: MissionControl["nextAction"];
  onAction: (label: string) => void;
  onConfirmReveal: () => void;
  onConfirmLock: () => void;
}) {
  const action = nextAction
    ? { label: nextAction.actionLabel, detail: nextAction.detail }
    : quietAction(event);
  function run(label: string) {
    if (label === "Upload the starter pack" || label === "Upload the reference track") {
      document.getElementById("upload-host-pack")?.focus();
      document.getElementById("upload-host-pack")?.click();
      return;
    }
    if (label === "Open Round 1") {
      document.getElementById("open-seed-round")?.focus();
      return;
    }
    if (label === "Reveal event") {
      onConfirmReveal();
      return;
    }
    if (label === "Lock roster") {
      onConfirmLock();
      return;
    }
    onAction(label);
  }
  return (
    <section className="queue queue--quiet" aria-labelledby="quiet-title">
      <div className="queue__empty-mark" aria-hidden="true">
        <Icon name="check" size={18} />
      </div>
      <div>
        <Eyebrow>Next call</Eyebrow>
        <h2 id="quiet-title">{quietLine(event, zone, overview)}</h2>
        {action?.detail ? <p className="queue__consequence">{action.detail}</p> : null}
        {action && event.phase !== "setup" ? (
          <div className="queue__actions">
            <Button
              variant="primary"
              icon="arrow-right"
              onClick={() => run(action.label)}
            >
              {action.label}
            </Button>
          </div>
        ) : null}
      </div>
    </section>
  );
}

function quietAction(
  event: EventSummary,
): { label: string; detail: string | null } | null {
  switch (event.phase) {
    case "setup":
      if (!event.packNeeded) {
        return {
          label: "Open Round 1",
          detail: "Choose the seed deadline, then open Round 1.",
        };
      }
      return event.packId
        ? {
            label: "Open Round 1",
            detail: `The ${packNoun(event.packType)} is ready. Choose the seed deadline, then open Round 1.`,
          }
        : {
            label: `Upload the ${packNoun(event.packType)}`,
            detail: `Choose the ${packNoun(event.packType)} before you open Round 1.`,
          };
    case "seed-complete":
    case "between-rounds":
      return {
        label: `Open Round ${event.nextRound ?? event.round + 1}`,
        detail: null,
      };
    case "rounds-complete":
      return { label: "Reveal event", detail: null };
    default:
      return null;
  }
}

function AsyncCard({
  data,
  zone,
  onAction,
}: {
  data: MissionControl;
  zone?: string;
  onAction: (label: string) => void;
}) {
  const overview = data.asyncOverview;
  const event = data.event;
  if (!overview || !event) {
    return null;
  }
  return (
    <section className="card" aria-labelledby="async-overview-title">
      <div className="card__header">
        <div>
          <h2 id="async-overview-title">Async queue</h2>
          <p className="card__subtitle">
            One global queue. People claim when they are ready. No rounds and no
            group labels.
          </p>
        </div>
        <StatusChip tone="info">Claim-first</StatusChip>
      </div>
      <dl className="review-grid review-grid--three">
        <div>
          <dt>Seed tracks</dt>
          <dd>
            {overview.tracks} of {overview.expectedSongs ?? overview.tracks}
          </dd>
        </div>
        <div>
          <dt>Claims</dt>
          <dd>
            {overview.claimedHandoffs} of {overview.targetHandoffs}
          </dd>
        </div>
        <div>
          <dt>Pairs</dt>
          <dd>
            {overview.exposedPairs} of {overview.possiblePairs} possible
          </dd>
        </div>
      </dl>
      <div className="seed-round-row">
        <p className="field-help">
          Next wave {overview.nextWave} · {formatInstant(overview.nextReleaseAt, zone)}
        </p>
        {event.stage === "Active" ? (
          <Button
            variant="secondary"
            icon="refresh"
            onClick={() => onAction("Dispatch async wave")}
          >
            Send offers now
          </Button>
        ) : null}
      </div>
      {overview.paused > 0 ? (
        <p className="field-help">
          {overview.paused} paused. They get no offers until they use /swap
          resume, or you resume them on Participants.
        </p>
      ) : null}
      <p className="field-help">
        {overview.gapCount} pairs are not exposed.{" "}
        {overview.gapReasons
          .map((gap) => `${gap.reason}: ${gap.count}`)
          .join(" · ")}
      </p>
    </section>
  );
}

function ActivityCard({
  data,
  onNavigate,
}: {
  data: MissionControl;
  onNavigate: (view: "audit" | "settings" | "setup") => void;
}) {
  return (
    <section className="card" aria-labelledby="activity-title">
      <div className="card__header">
        <div>
          <h2 id="activity-title">Recent activity</h2>
          <p className="card__subtitle">
            Host-only view. Participants never see these events.
          </p>
        </div>
        <Button variant="quiet" onClick={() => onNavigate("audit")}>
          Open audit log
        </Button>
      </div>
      <ul className="activity-list">
        {data.activity.slice(0, 6).map((entry) => (
          <li className="activity" key={entry.id}>
            <span className="activity__time">{entry.at}</span>
            <span className="activity__text">
              <strong>{entry.actor}</strong> {entry.action}{" "}
              <span className="activity__subject">{entry.subject}</span>
            </span>
          </li>
        ))}
      </ul>
    </section>
  );
}

function FirstRun({
  botConfigured,
  onAction,
}: {
  botConfigured: boolean;
  onAction: (label: string) => void;
}) {
  return (
    <div className="view">
      <PageHeader
        title="Set up Monsquaz Swap"
        description="Monsquaz Swap turns one seed per person into an anonymous album. Start with the bot, then open the event."
      />
      <div className="first-run">
        <ol className="setup-steps">
          <li>
            <span className="setup-steps__index">01</span>
            <div>
              <h2>{botConfigured ? "Bot connected" : "Connect the bot"}</h2>
              <p>
                {botConfigured
                  ? "The bot token is in secure system storage. Map the server and channels next."
                  : "Add your own Discord bot token. It stays in secure system storage and never appears in this window."}
              </p>
            </div>
          </li>
          <li>
            <span className="setup-steps__index">02</span>
            <div>
              <h2>Open the doors</h2>
              <p>
                Pick the server, the announcement channel, and the reveal
                channel. Invite the bot with the shown permissions.
              </p>
            </div>
          </li>
          <li>
            <span className="setup-steps__index">03</span>
            <div>
              <h2>Collect seeds</h2>
              <p>
                People join by sending one track. A signup without a seed
                becomes a fill-in when signups close.
              </p>
            </div>
          </li>
        </ol>
        <div className="first-run__action">
          <Button
            variant="primary"
            icon="arrow-right"
            onClick={() =>
              onAction(botConfigured ? "Start setup" : "Connect the bot")
            }
          >
            {botConfigured ? "Start setup" : "Connect the bot"}
          </Button>
          <p>
            {botConfigured
              ? "Choose the event shape next. Nothing is sent until you open a round."
              : "The bot is the only step that needs Discord. Event setup stays on this computer."}
          </p>
        </div>
      </div>
    </div>
  );
}

export function MissionControlSkeleton() {
  return (
    <div
      className="view"
      role="status"
      aria-busy="true"
      aria-label="Loading mission control"
    >
      <span className="visually-hidden">Loading mission control</span>
      <div className="page-header">
        <div className="page-header__copy">
          <Skeleton width="120px" height={12} />
          <Skeleton width="380px" height={44} className="skeleton--title" />
          <Skeleton width="260px" height={16} />
        </div>
      </div>
      <Skeleton width="100%" height={18} />
      <div className="mission-grid">
        <div className="mission-main">
          <section className="queue--quiet">
            <Skeleton width="32px" height={32} />
            <div className="skeleton-stack">
              <Skeleton width="90px" height={12} />
              <Skeleton width="320px" height={22} />
              <Skeleton width="150px" height={36} />
            </div>
          </section>
          <section className="card">
            <Skeleton width="140px" height={22} />
            <div className="skeleton-stack">
              {Array.from({ length: 5 }, (_, index) => (
                <Skeleton key={index} width="100%" height={26} />
              ))}
            </div>
          </section>
          <section className="card">
            <Skeleton width="180px" height={22} />
            <div className="skeleton-stack">
              <Skeleton width="100%" height={16} />
              <Skeleton width="88%" height={16} />
              <Skeleton width="72%" height={16} />
            </div>
          </section>
        </div>
        <aside className="mission-aside">
          <Skeleton width="100%" height={260} />
        </aside>
      </div>
    </div>
  );
}

function SeedRoundCard({
  event,
  lateSeeds,
  zone,
  joinCopyPrimary,
  onUploadPack,
  onOpenSeedRound,
  onCloseSeedRound,
  onExtendSeedDeadline,
  onDecideLateSeed,
}: {
  event: MissionControl["event"] & EventSummary;
  lateSeeds: MissionControl["lateSeeds"];
  zone?: string;
  joinCopyPrimary: boolean;
  onUploadPack: (path: string) => Promise<PackInfo>;
  onOpenSeedRound: (deadlineAt: number, channelId: string | null) => Promise<void>;
  onCloseSeedRound: () => Promise<void>;
  onExtendSeedDeadline: (deadlineAt: number) => Promise<void>;
  onDecideLateSeed: (id: string, accept: boolean) => Promise<void>;
}) {
  const [pack, setPack] = useState<PackInfo | null>(null);
  const [deadline, setDeadline] = useState(() =>
    toZonedInput(event.seedDeadlineAt ?? defaultSeedDeadline(), zone),
  );
  const [busy, setBusy] = useState(false);
  const [extending, setExtending] = useState(false);
  const [confirmClose, setConfirmClose] = useState(false);
  const [error, setError] = useState<string | null>(() =>
    new URLSearchParams(window.location.search).get("seedError") === "1"
      ? "The file is larger than 20 MiB."
      : null,
  );
  const [deadlineError, setDeadlineError] = useState<string | null>(null);
  const seedDeadlineAt = parseZonedInput(deadline, zone);
  const seedDeadlineValid =
    Number.isFinite(seedDeadlineAt) &&
    seedDeadlineAt > nowSecs() + 60 &&
    seedDeadlineAt <= nowSecs() + 365 * 86_400;

  useEffect(() => {
    if (extending) {
      document.getElementById("seed-deadline-move")?.focus();
    }
  }, [extending]);

  function focusTitle() {
    document.getElementById("seed-round-title")?.focus();
  }
  const isTauri = "__TAURI_INTERNALS__" in window;

  async function choosePack() {
    setError(null);
    try {
      let path = "demo-pack.zip";
      if (isTauri) {
        const picked = await openDialog({
          multiple: false,
          directory: false,
          filters: [
            {
              name: event.packType === "Reference track" ? "Reference track" : "Starter pack",
              extensions:
                event.packType === "Reference track"
                  ? ["it", "xm", "mod", "s3m", "mp3", "ogg", "flac", "wav"]
                  : ["zip", "7z", "rar", "it", "xm", "mod", "s3m"],
            },
          ],
        });
        if (!picked || Array.isArray(picked)) {
          return;
        }
        path = picked;
      }
      setBusy(true);
      setPack(await onUploadPack(path));
    } catch (uploadError) {
      setError(
        uploadError instanceof Error
          ? uploadError.message
          : `The ${packNoun(event.packType)} could not be uploaded.`,
      );
    } finally {
      setBusy(false);
    }
  }

  async function openRound() {
    const deadlineAt = parseZonedInput(deadline, zone);
    if (!seedDeadlineValid) {
      setDeadlineError(
        "Choose a future seed deadline within the next year.",
      );
      return;
    }
    setDeadlineError(null);
    setBusy(true);
    try {
      await onOpenSeedRound(deadlineAt, null);
      focusTitle();
    } finally {
      setBusy(false);
    }
  }

  async function closeRound() {
    setBusy(true);
    try {
      await onCloseSeedRound();
      setConfirmClose(false);
      focusTitle();
    } finally {
      setBusy(false);
    }
  }

  async function extend() {
    const deadlineAt = parseZonedInput(deadline, zone);
    if (!Number.isFinite(deadlineAt)) {
      setDeadlineError("Choose a date and a time for the seed deadline.");
      return;
    }
    setDeadlineError(null);
    setBusy(true);
    try {
      await onExtendSeedDeadline(deadlineAt);
      setExtending(false);
      document.getElementById("extend-seed-deadline")?.focus();
    } finally {
      setBusy(false);
    }
  }

  const ready = !event.packNeeded || pack !== null || event.packId !== null;
  const noun = packNoun(event.packType);
  const make = packMake(event.packType);
  const asyncMode = event.mode === "Async";
  const length = lengthSummary(event.seeded, event.exchangeCap, event.mode);

  return (
    <section className="card seed-round-card" aria-labelledby="seed-round-title">
      <div className="card__header">
        <div>
          <h2 id="seed-round-title" tabIndex={-1}>
            {asyncMode ? "Seed intake" : "Round 1 · Seed round"}
          </h2>
          <p className="card__subtitle">
            {asyncMode
              ? `Each participant makes one track${make}. When intake closes, the roster locks and the queue opens.`
              : `Each seeded participant makes one track${make}. Round 1 is the seed round and counts in the event length. Rounds 2 to ${
                  event.totalRounds || "N"
                } are exchanges. Unseeded signups become fill-ins.`}
          </p>
        </div>
        <StatusChip tone={event.seedRoundOpen ? "ok" : "info"}>
          {event.seedRoundOpen ? "Open" : "Not open"}
        </StatusChip>
      </div>

      {error ? (
        <div className="banner banner--danger" role="alert">
          <Icon name="alert" size={20} />
          <div>
            <strong>The {noun} could not be uploaded.</strong> {error} Try
            again, or choose a different file.
          </div>
        </div>
      ) : null}

      {!event.seedRoundOpen ? (
        <>
          {event.packType !== "None" ? (
            <div className="seed-round-row">
              <div>
                <strong>{event.packType === "Reference track" ? "Reference track" : "Starter pack"}</strong>
                <p className="field-help">
                  {event.packType === "Reference track"
                    ? "One track that sets the style. Participants must not use its audio."
                    : event.packType === "Samples only"
                      ? "Samples only. Participants use their own module."
                      : "Samples and an empty module."}{" "}
                  The pack type is set in setup.
                </p>
                <p className="card__meta">
                  {pack
                    ? `${pack.filename} · ${(pack.size / (1024 * 1024)).toFixed(1)} MiB`
                    : event.packId
                      ? `The ${noun} is uploaded`
                      : `No ${noun} uploaded yet`}
                </p>
              </div>
              <Button
                id="upload-host-pack"
                variant="secondary"
                icon="file"
                onClick={choosePack}
                disabled={busy}
              >
                {pack || event.packId ? `Replace the ${noun}…` : `Upload the ${noun}…`}
              </Button>
            </div>
          ) : null}

          <div className="seed-round-row seed-round-row--field">
            <Field
              label="Seed deadline"
              htmlFor="seed-deadline"
              helpId="seed-deadline-help"
              help={`The seed round closes at ${formatInstant(
                parseZonedInput(deadline, zone),
                zone,
              )}. The default is 7 days after you open Round 1. A late seed does not count until you accept it.`}
            >
              <input
                id="seed-deadline"
                className="input"
                type="datetime-local"
                aria-describedby="seed-deadline-help"
                aria-invalid={deadlineError ? true : undefined}
                min={toZonedInput(nowSecs() + 60, zone)}
                max={toZonedInput(nowSecs() + 365 * 86_400, zone)}
                value={deadline}
                onChange={(event) => setDeadline(event.target.value)}
              />
            </Field>
            <Button
              id="open-seed-round"
              variant="primary"
              icon="play"
              onClick={openRound}
              disabled={busy || !ready || !seedDeadlineValid}
              describedBy={!ready ? "seed-open-help" : undefined}
            >
              {asyncMode ? "Open seed intake" : "Open Round 1"}
            </Button>
          </div>
          {deadlineError ? (
            <p className="field-help field-help--danger" role="alert">
              {deadlineError}
            </p>
          ) : null}
          {!ready ? (
            <p className="field-help" id="seed-open-help">
              Upload the {noun} to open Round 1. The app keeps the file on
              this computer and sends it to each participant by direct message.
            </p>
          ) : null}
        </>
      ) : (
        <>
          {lateSeeds.length > 0 ? (
            <p className="field-help field-help--danger" id="late-seed-help">
              Accept or decline {lateSeeds.length} late{" "}
              {lateSeeds.length === 1 ? "seed" : "seeds"} before you close Round
              1.
            </p>
          ) : null}
          {extending ? (
            <div className="seed-round-row">
              <Field
                label="New seed deadline"
                htmlFor="seed-deadline-move"
                helpId="seed-deadline-move-help"
                help="The new deadline applies to late seeds and the roster close."
              >
                <input
                  id="seed-deadline-move"
                  className="input"
                  type="datetime-local"
                  aria-describedby="seed-deadline-move-help"
                  value={deadline}
                  onChange={(event) => setDeadline(event.target.value)}
                />
              </Field>
              <div className="header-actions">
                <Button variant="quiet" onClick={() => setExtending(false)}>
                  Keep the deadline
                </Button>
                <Button variant="primary" onClick={extend} disabled={busy}>
                  Save deadline
                </Button>
              </div>
            </div>
          ) : (
            <div className="header-actions seed-round-actions">
              <Button
                variant={
                  joinCopyPrimary || lateSeeds.length > 0 ? "secondary" : "primary"
                }
                icon="lock"
                onClick={() => setConfirmClose(true)}
                disabled={busy || event.seeded < 2 || lateSeeds.length > 0}
                describedBy={
                  lateSeeds.length > 0
                    ? "late-seed-help"
                    : event.seeded < 2
                      ? "seed-minimum-help"
                      : undefined
                }
              >
                {asyncMode
                  ? "Close seed intake and lock roster"
                  : "Close seed round and lock roster"}
              </Button>
              <Button
                id="extend-seed-deadline"
                variant="quiet"
                icon="clock"
                onClick={() => setExtending(true)}
                disabled={busy}
              >
                Extend deadline
              </Button>
            </div>
          )}
          <p className="field-help">
            Closing stops seed intake and locks the roster.{" "}
            {asyncMode
              ? "The queue can start after the roster is locked."
              : `New participants cannot join. Rounds 2 to ${event.totalRounds} start when you continue.`}
          </p>
          {event.seeded < 2 ? (
            <p className="field-help" id="seed-minimum-help">
              At least two seeds are needed before the roster can lock.
            </p>
          ) : null}
          {length ? (
            <p className="field-help" id="live-length">
              {length.headline}. {length.rounds}. {length.detail}
              {length.warning ? (
                <span className="field-help--danger"> {length.warning}</span>
              ) : null}
            </p>
          ) : null}
          <dl className="review-grid review-grid--three">
            <div>
              <dt>Seed deadline</dt>
              <dd>
                {event.seedDeadlineAt
                  ? formatInstant(event.seedDeadlineAt, zone)
                  : formatInstant(parseZonedInput(deadline, zone), zone)}
              </dd>
            </div>
            <div>
              <dt>Seeds in</dt>
              <dd aria-live="polite">
                {event.seeded} of {event.participants} participants. Minimum to
                lock the roster: 2.
              </dd>
            </div>
            <div>
              <dt>Pack</dt>
              <dd>
                {event.packType === "None"
                  ? "No starter pack"
                  : event.packId
                    ? `The ${noun} is uploaded`
                    : "Bring your own"}
              </dd>
            </div>
          </dl>

          {lateSeeds.length > 0 ? (
            <div className="warnings" role="status" aria-live="polite">
              {lateSeeds.map((seed) => (
                <div className="warning warning--warn" key={seed.id}>
                  <Icon name="clock" size={18} />
                  <div>
                    <strong>{seed.displayName} sent a late seed</strong>
                    <p>
                      Track {seed.trackCode}. Accept it before you close Round 1.
                    </p>
                    <div className="header-actions">
                      <Button
                        variant="secondary"
                        ariaLabel={`Accept ${seed.displayName}'s late seed`}
                        onClick={() => onDecideLateSeed(seed.id, true)}
                      >
                        Accept seed
                      </Button>
                      <Button
                        variant="quiet"
                        ariaLabel={`Decline ${seed.displayName}'s late seed`}
                        onClick={() => onDecideLateSeed(seed.id, false)}
                      >
                        Decline
                      </Button>
                    </div>
                  </div>
                </div>
              ))}
            </div>
          ) : null}
        </>
      )}

      {confirmClose ? (
        <Dialog
          title={asyncMode ? "Close seed intake?" : "Close the seed round?"}
          onClose={() => setConfirmClose(false)}
          footer={
            <>
              <Button variant="quiet" onClick={() => setConfirmClose(false)}>
                Keep it open
              </Button>
              <Button
                variant="primary"
                icon="lock"
                onClick={closeRound}
                disabled={busy}
              >
                Close and lock roster
              </Button>
            </>
          }
        >
          <p>
            Seed intake stops and the roster locks with {event.seeded} seeded
            participants. New participants cannot join after this. The host can
            reopen the seed round before the schedule starts.
          </p>
        </Dialog>
      ) : null}
    </section>
  );
}

function defaultSeedDeadline() {
  return Math.floor(nowSecs()) + 7 * 24 * 60 * 60;
}
