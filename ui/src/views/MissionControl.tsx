import { useEffect, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import type {
  Decision,
  EventSummary,
  FillInReview,
  HandoverSheet,
  HostProblem,
  MissionControl,
  PackInfo,
} from "../types";
import { describeHostError } from "../data/client";
import {
  Button,
  Dialog,
  Eyebrow,
  Field,
  ZonedDateTimeInput,
  PageHeader,
  Skeleton,
  StatusChip,
} from "../components";
import { FillInLauncher, type FillInTarget } from "../FillInLauncher";
import { HandoverSheetDialog } from "../HandoverSheet";
import { Icon } from "../icons";
import {
  formatInstant,
  formatStamp,
  formatWeekdayDay,
  nowSecs,
  formatZonedField,
  zonedEpoch,
} from "../format";
import { JoinInstructions } from "./JoinInstructions";
import type { BotState } from "../botState";
import { Queue, type QueueHandlers } from "./mission/Queue";
import { RoundRows } from "./mission/RoundRows";
import { buildQueue, type QueueItem } from "./mission/Queue";
import {
  allSeedsIn,
  emptyTracksLine,
  exchangeRangeLine,
  gapLine,
  joinCard,
  missionPhaseLine,
  packMake,
  packNoun,
  pairsLine,
  quietLine,
  roundName,
} from "./mission/phase";
import { lengthSummary } from "./mission/length";
import { messages } from "../i18n";
import { pickFile } from "../pick";

export function MissionControlView({
  data,
  timezone,
  bot,
  botConfigured,
  channelsReady,
  onAction,
  onDecision,
  onSendRejoinNote,
  onAddFile,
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
  carriedFillIn,
  onCarryTaken,
  onLoadHandover,
  onExportHandover,
}: {
  data: MissionControl;
  timezone?: string;
  /** The pill's one bot state: the card and the instructions read it too. */
  bot: BotState;
  botConfigured: boolean;
  channelsReady: boolean;
  onAction: (label: string) => void;
  onDecision: (decision: Decision, action: string) => void;
  onSendRejoinNote: (item: QueueItem) => void;
  /** MSW-201: add a file for the person on a missed card. */
  onAddFile?: (participantId: string, path: string) => Promise<void>;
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
  onStartFillInList?: (
    trackCode: string,
    roundNo: number,
    participantIds: string[],
  ) => Promise<void>;
  /** MSW-219: a target carried from the leave dialog. */
  carriedFillIn?: FillInTarget | null;
  /** Called once the carried target is in the dialog state. */
  onCarryTaken?: () => void;
  onLoadHandover: () => Promise<HandoverSheet>;
  onExportHandover: (format: "csv" | "html") => Promise<boolean>;
}) {
  const query = new URLSearchParams(window.location.search);
  const [handoverOpen, setHandoverOpen] = useState(
    () => query.get("dialog") === "handover",
  );
  const [closeRequest, setCloseRequest] = useState(0);
  const [uploadRequest, setUploadRequest] = useState(0);
  const [confirmReveal, setConfirmReveal] = useState(
    query.get("dialog") === "reveal",
  );
  const [confirmLock, setConfirmLock] = useState(query.get("dialog") === "lock");
  const [confirmMiss, setConfirmMiss] = useState<QueueItem | null>(null);
  const [moveDeadline, setMoveDeadline] = useState<string | null>(null);
  const [fillInTarget, setFillInTarget] = useState<FillInTarget | null>(() => {
    if (carriedFillIn) {
      return carriedFillIn;
    }
    if (query.get("dialog") !== "fillin") {
      return null;
    }
    const item = buildQueue(data, bot).find((entry) => entry.kind === "Fill-in");
    if (!item?.trackCode) {
      return null;
    }
    const event = data.event;
    return {
      trackCode: item.trackCode,
      roundNo: item.roundNo ?? 2,
      holderName: item.decision?.holderName ?? null,
      holderState: item.decision?.holderState ?? null,
      deadlineAt:
        event && event.round === item.roundNo
          ? (event.roundDeadlineAt ?? null)
          : null,
    };
  });

  // The carried target is one-shot: the dialog owns it from here.
  useEffect(() => {
    if (carriedFillIn) {
      onCarryTaken?.();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  if (data.firstRun || !data.event) {
    return (
      <FirstRun
        botConfigured={botConfigured}
        channelsReady={channelsReady}
        onAction={onAction}
      />
    );
  }

  const event = data.event;
  const queue = buildQueue(data, bot);
  const zone = timezone;
  // The closing round's tracks that will stay empty, and the stranded turns
  // that get their pass inline on the next-step card (MSW-253).
  const closingRound = data.rounds.find(
    (row) => row.state === "current" && row.kind === "exchange",
  );
  const emptyTracks = closingRound
    ? closingRound.cells.flatMap((cell, index) =>
        cell === "gap" ? [closingRound.trackCodes[index]] : [],
      )
    : [];
  const strandedTurns = (data.unresolved ?? []).filter((turn) => turn.passOnly);
  const moveDeadlineAt = moveDeadline
    ? zonedEpoch(moveDeadline, zone)
    : Number.NaN;
  const moveDeadlineValid =
    Number.isFinite(moveDeadlineAt) &&
    moveDeadlineAt > (event?.roundDeadlineAt ?? nowSecs()) + 60 &&
    moveDeadlineAt <= nowSecs() + 365 * 86_400;
  const join = joinCard(event);
  // The join phase owns one primary: close joining, after one confirmation.
  // "Copy join instructions" stays in the join card as a secondary action.
  const joinCopyHidden = !join.open;
  const canClose =
    event.seedRoundOpen && event.seeded >= 2 && data.lateSeeds.length === 0;
  const joinPrimary: QueueHandlers["joinPrimary"] =
    event.stage !== "Join phase" || !event.seedRoundOpen
      ? null
      : {
          label: "Close joining",
          icon: "lock",
          run: () => setCloseRequest((count) => count + 1),
          disabled: !canClose,
          describedBy: canClose
            ? undefined
            : data.lateSeeds.length > 0
              ? "late-seed-help"
              : "seed-minimum-help",
        };
  const queuePrimary = true;

  const handlers: QueueHandlers = {
    onDecision: (item, action) => {
      if (item.decision) {
        onDecision(item.decision, action);
      }
    },
    onMarkMissed: (item) => setConfirmMiss(item),
    onPassFillIn: (item) => {
      if (item.trackCode && item.roundNo != null) {
        void onPassFillIn(item.trackCode, item.roundNo);
      }
    },
    onAppointFillIn: (item) => {
      const roundNo = item.roundNo ?? 2;
      setFillInTarget({
        trackCode: item.trackCode ?? "",
        roundNo,
        holderName: item.decision?.holderName ?? null,
        holderState: item.decision?.holderState ?? null,
        deadlineAt:
          roundNo === event.round ? (event.roundDeadlineAt ?? null) : null,
      });
    },
    onLateSeed: (item, accept) => {
      if (item.lateSeedId) {
        void onDecideLateSeed(item.lateSeedId, accept);
      }
    },
    onSendRejoinNote,
    onAddFile: async (item) => {
      // The person is known; the host picks only the file.
      const participantId = item.decision?.holderId;
      if (!participantId) {
        throw new Error("This card has no person to add a file for.");
      }
      const path = await pickFile();
      if (!path) {
        return;
      }
      await onAddFile?.(participantId, path);
    },
    onOpenSettings: () => onNavigate("settings"),
    joinPrimary,
    onOpenPlanner: () => onAction("Open schedule planner"),
    onReviewSeeds: () => onAction("Review participants"),
  };

  return (
    <div className="view mission">
      <PageHeader
        title={event.name}
        description={missionPhaseLine(event, zone, data.asyncOverview)}
        actions={
          <div className="header-actions">
            <Button
              variant="secondary"
              icon="download"
              onClick={() => setHandoverOpen(true)}
            >
              Handover sheet
            </Button>
          </div>
        }
      />

      <p
        className={`privacy-line${
          event.openSchedule ? " privacy-line--warn" : ""
        }`}
      >
        <Icon name={event.openSchedule ? "eye-off" : "shield"} size={16} />
        {event.openSchedule
          ? `Open schedule is on. Everyone can see who edits which track in each ${event.mode === "Async" ? "wave" : "round"}. Seed owners, titles, and comments stay hidden until the reveal.`
          : messages.privacy}
      </p>

      {/* The Next call comes first on every phase. */}
      <Queue
        items={queue}
        timezone={zone}
        handlers={handlers}
        primary={queuePrimary}
        empty={
          <QuietState
            event={event}
            zone={zone}
            overview={data.asyncOverview}
            nextAction={data.nextAction}
            emptyTracks={emptyTracks}
            passTurns={strandedTurns}
            onPassFillIn={(trackCode, roundNo) => {
              void onPassFillIn(trackCode, roundNo);
            }}
            onAction={onAction}
            onConfirmReveal={() => setConfirmReveal(true)}
            // In the Join phase the seed card owns the close-and-lock dialog:
            // one dialog for one action, wherever the host starts it.
            onConfirmLock={() =>
              event.stage === "Join phase"
                ? setCloseRequest((count) => count + 1)
                : setConfirmLock(true)
            }
            onUpload={() => setUploadRequest((count) => count + 1)}
          />
        }
      />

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
          meta={join.meta}
          detail={join.open ? undefined : messages.join.closedDetail}
          seedStep={join.seedStep}
          note={join.note}
          botOnline={bot.kind === "online"}
          hideCopy={joinCopyHidden}
          printSteps={joinCopyHidden}
        />
      ) : null}

      {event.stage === "Setup" || event.stage === "Join phase" ? (
        <SeedRoundCard
          event={event}
          lateSeeds={data.lateSeeds}
          zone={zone}
          uploadRequest={uploadRequest}
          closeRequest={closeRequest}
          closeInNextStep={joinPrimary !== null}
          onUploadPack={onUploadPack}
          onOpenSeedRound={onOpenSeedRound}
          onCloseSeedRound={onCloseSeedRound}
          onExtendSeedDeadline={onExtendSeedDeadline}
        />
      ) : null}

      <div className="mission-grid">
        <div className="mission-main">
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
                {/* A missed-deadline next step owns Extend; the round-level
                    control waits until no deadline step is open. */}
                {event.phase === "exchange-round" &&
                !queue.some((item) => item.kind === "Deadline" || item.kind === "Outage") ? (
                  <div className="header-actions">
                    <Button
                      variant="quiet"
                      icon="clock"
                      onClick={() => {
                        setMoveDeadline(
                          formatZonedField(
                            (event.roundDeadlineAt ?? nowSecs() + 24 * 3600) +
                              3600,
                            zone,
                          ),
                        );

                      }}
                    >
                      Extend deadline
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
                // The seed round fact is stale once Round 1 closes.
                .filter(
                  (fact) =>
                    fact.label !== "Timezone" &&
                    (fact.label !== "Seed round" ||
                      event.phase === "setup" ||
                      event.phase === "seed-round"),
                )
                .map((fact) => (
                  <div className="facts__row" key={fact.label}>
                    <dt>{fact.label}</dt>
                    <dd>{fact.value}</dd>
                  </div>
                ))}
              {event.revealEstimateAt && event.mode !== "Async" ? (
                <div className="facts__row">
                  <dt>Reveal estimate</dt>
                  <dd>
                    About{" "}
                    {formatWeekdayDay(event.revealEstimateAt, zone).replace(
                      / /g,
                      "\u00a0",
                    )}
                  </dd>
                </div>
              ) : null}
            </dl>
            <p className="facts__zone">
              <Icon name="clock" size={14} />
              Event timezone: {zone ?? "UTC"}
            </p>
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
                Mark missed
              </Button>
            </>
          }
        >
          <p>
            Missed turn: {confirmMiss.decision?.holderName ?? "this person"}{" "}
            never gets this track again;{" "}
            {event.mode === "Async"
              ? "it goes back to the queue."
              : "it moves on unchanged or to someone who will take it."}{" "}
            This cannot be undone.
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
          title={`Extend the ${roundName(event.round)} deadline`}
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
                Extend deadline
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
            help="The bot sends the new time to every holder."
          >
            <ZonedDateTimeInput
              id="move-round-deadline"
              zone={zone}
              describedBy={
                moveDeadlineValid
                  ? "move-round-deadline-help"
                  : "move-round-deadline-help move-round-deadline-error"
              }
              invalid={!moveDeadlineValid}
              value={moveDeadline}
              onChange={setMoveDeadline}
            />
          </Field>
          {!moveDeadlineValid ? (
            <p
              className="field-help field-help--danger"
              id="move-round-deadline-error"
              role="alert"
            >
              Choose a deadline after the current one and within the next year.
            </p>
          ) : null}
        </Dialog>
      ) : null}
      <HandoverSheetDialog
        open={handoverOpen}
        onClose={() => setHandoverOpen(false)}
        onLoad={onLoadHandover}
        onExport={onExportHandover}
      />
    </div>
  );
}

function QuietState({
  event,
  zone,
  overview,
  nextAction,
  emptyTracks,
  passTurns,
  onPassFillIn,
  onAction,
  onConfirmReveal,
  onConfirmLock,
  onUpload,
}: {
  event: EventSummary;
  zone?: string;
  overview?: MissionControl["asyncOverview"];
  nextAction: MissionControl["nextAction"];
  /** The tracks in the closing round that have no file. */
  emptyTracks: string[];
  /** The unresolved turns of the closing round that no person can take. */
  passTurns: NonNullable<MissionControl["unresolved"]>;
  onPassFillIn: (trackCode: string, roundNo: number) => void;
  onAction: (label: string) => void;
  onConfirmReveal: () => void;
  onConfirmLock: () => void;
  onUpload: () => void;
}) {
  // Setup: the next step uploads the pack; once a pack exists, the seed card
  // owns Open Round 1 (it needs the deadline field).
  const setup = event.phase === "setup";
  // No pack needed, or one uploaded: the seed card owns Open Round 1.
  const action = setup
    ? event.packId || !event.packNeeded
      ? null
      : { label: `Upload the ${packNoun(event.packType)}…`, detail: null }
    : nextAction
      ? { label: nextAction.actionLabel, detail: nextAction.detail, title: nextAction.title }
      : quietAction(event);
  function run(label: string) {
    // The next step uploads the pack in the seed card's flow, whatever the
    // pack type is called.
    if (label.startsWith("Upload the ")) {
      onUpload();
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
  // A headline never says "Nothing needs you" next to a primary action.
  const quiet = quietLine(event, zone, overview);
  // The phase line heads the card unless it says nothing needs the host
  // while a button waits; then the action names the step.
  const headline =
    action && !setup && quiet.startsWith("Nothing needs you")
      ? ("title" in action && action.title) || action.label
      : quiet;
  // A step with work uses the same Next step card as the queue in every
  // phase; only a truly quiet page uses the calm check line.
  if (action) {
    // Opening the next round or the reveal leaves the empty tracks empty. The
    // card states them, and a stranded turn gets its pass inline (MSW-253):
    // the irreversible pass is never the only way forward.
    const opening =
      action.label.startsWith("Open Round ") ||
      action.label.startsWith("Reveal");
    const stranded = opening ? passTurns : [];
    const empty = opening ? emptyTracksLine(emptyTracks) : null;
    return (
      <div className="queue">
        <section className="card next-call" aria-labelledby="quiet-title">
          <div className="next-call__copy">
            <div className="next-call__head">
              <Eyebrow as="span">Next step</Eyebrow>
            </div>
            <h2 className="queue__title" id="quiet-title" tabIndex={-1}>
              {headline}
            </h2>
            {action.detail ? (
              <p className="queue__consequence">{action.detail}</p>
            ) : null}
            {empty ? <p className="queue__consequence">{empty}</p> : null}
          </div>
          <div className="queue__actions">
            <Button
              variant="primary"
              icon={action.label.startsWith("Upload") ? "file" : "arrow-right"}
              onClick={() => run(action.label)}
            >
              {action.label}
            </Button>
            {stranded.map((turn) => (
              <div key={turn.trackCode}>
                <Button
                  variant="secondary"
                  onClick={() => onPassFillIn(turn.trackCode, turn.roundNo)}
                >
                  Pass track {turn.trackCode} unchanged
                </Button>
                <span className="field-help">
                  It goes on unchanged. You cannot undo it.
                </span>
              </div>
            ))}
          </div>
        </section>
      </div>
    );
  }
  return (
    <section className="queue queue--quiet" aria-labelledby="quiet-title">
      <div className="queue__empty-mark" aria-hidden="true">
        <Icon name="check" size={18} />
      </div>
      <div>
        <Eyebrow>Next step</Eyebrow>
        <h2 id="quiet-title">{headline}</h2>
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
          <h2 id="async-overview-title">Queue</h2>
          <p className="card__subtitle">
            One global queue. Claiming is on demand. No fixed groups.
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
          <dd>{pairsLine(overview)}</dd>
        </div>
      </dl>
        <div className="seed-round-row">
          <p className="field-help">
            Next wave {overview.nextWave} · {formatInstant(overview.nextReleaseAt, zone)}
          </p>
          {event.stage === "Active" &&
          data.nextAction?.actionLabel !== "Send offers now" ? (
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
      <p className="field-help">{gapLine(overview)}</p>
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
  channelsReady,
  onAction,
}: {
  botConfigured: boolean;
  channelsReady: boolean;
  onAction: (label: string) => void;
}) {
  // One live step at a time. The primary action, the note under it, and the
  // step's own control always name the same next move.
  const current = !botConfigured ? 0 : !channelsReady ? 1 : 2;
  const nextAction =
    current === 0
      ? "Connect the bot"
      : current === 1
        ? "Choose the server and channels"
        : "Start setup";
  const note =
    current === 0
      ? "Then choose the server and channels."
      : current === 1
        ? "Then choose the event shape."
        : "Choose the event name and shape next. Nothing is sent until you start the event.";
  const items = [
    {
      title: botConfigured ? "Bot connected" : "Connect the bot",
      copy: botConfigured
        ? "The bot key is in secure system storage."
        : "Add your own Discord bot key. It stays in secure system storage.",
    },
    {
      title: "Choose the server and channels",
      copy: "Pick the server, the announcement channel, and the reveal channel. Invite the bot with the shown permissions.",
    },
    {
      title: "Set up the event",
      copy: "Choose the name, the event shape, and the pack. Then people join by sending one track.",
    },
  ];
  return (
    <div className="view">
      <PageHeader
        title="Set up Monsquaz Swap"
        description="Monsquaz Swap turns one seed per person into an anonymous album. Start with the bot, then open the event."
      />
      <div className="first-run">
        <ol className="setup-steps">
          {items.map((item, index) => {
            const state =
              index === current
                ? "current"
                : index < current
                  ? "done"
                  : "next";
            return (
              <li key={item.title} data-state={state}>
                <span className="setup-steps__index">
                  {state === "done" ? <Icon name="check" size={14} /> : index + 1}
                </span>
                <div>
                  <h2>{item.title}</h2>
                  <p>{item.copy}</p>
                  <span className="visually-hidden">
                    {state === "done"
                      ? "Done. "
                      : state === "current"
                        ? "This step is next. "
                        : "Not yet. "}
                  </span>
                </div>
              </li>
            );
          })}
        </ol>
        <div className="first-run__action">
          <Button
            variant="primary"
            icon="arrow-right"
            onClick={() => onAction(nextAction)}
          >
            {nextAction}
          </Button>
          <p>{note}</p>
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

/** The file kinds that each pack type accepts (D-087). The picker offers no other. */
function packFileExtensions(packType: EventSummary["packType"]): string[] {
  switch (packType) {
    case "Reference track":
      return [
        "it", "mptm", "xm", "mod", "s3m", "mtm", "669", "far",
        "mp3", "ogg", "flac", "wav",
      ];
    case "Samples only":
      return ["zip"];
    case "None":
      return [];
    default:
      return ["zip", "it", "mptm", "xm", "mod", "s3m", "mtm", "669", "far"];
  }
}

function SeedRoundCard({
  event,
  lateSeeds,
  zone,
  uploadRequest,
  closeRequest,
  closeInNextStep,
  onUploadPack,
  onOpenSeedRound,
  onCloseSeedRound,
  onExtendSeedDeadline,
}: {
  event: MissionControl["event"] & EventSummary;
  lateSeeds: MissionControl["lateSeeds"];
  zone?: string;
  /** The next step asks the card to upload or to confirm the close. */
  uploadRequest: number;
  closeRequest: number;
  closeInNextStep: boolean;
  onUploadPack: (path: string) => Promise<PackInfo>;
  onOpenSeedRound: (deadlineAt: number, channelId: string | null) => Promise<void>;
  onCloseSeedRound: () => Promise<void>;
  onExtendSeedDeadline: (deadlineAt: number) => Promise<void>;
}) {
  const [pack, setPack] = useState<PackInfo | null>(null);
  // `null` means the field shows the default, which is computed at render and
  // can never be in the past.
  const [deadline, setDeadline] = useState<string | null>(() =>
    event.seedDeadlineAt !== null
      ? formatZonedField(event.seedDeadlineAt, zone)
      : null,
  );
  const [replacingDeadline, setReplacingDeadline] = useState(false);
  const [busy, setBusy] = useState(false);
  const [extending, setExtending] = useState(false);
  const [confirmClose, setConfirmClose] = useState(false);
  const [problem, setProblem] = useState<HostProblem | null>(() =>
    new URLSearchParams(window.location.search).get("seedError") === "1"
      ? {
          code: "MSW-PACK-001",
          message:
            "The file is 24.0 MB and the limit is 20.0 MB, so choose a smaller one.",
          detail: null,
        }
      : null,
  );
  const [deadlineError, setDeadlineError] = useState<string | null>(null);
  // The field says it is invalid only after the host changes it.
  const [deadlineTouched, setDeadlineTouched] = useState(false);
  const effectiveDeadline =
    deadline ?? formatZonedField(nextSeedDeadline(), zone);
  const seedDeadlineAt = zonedEpoch(effectiveDeadline, zone);
  const seedDeadlineValid =
    Number.isFinite(seedDeadlineAt) &&
    seedDeadlineAt > nowSecs() + 60 &&
    seedDeadlineAt <= nowSecs() + 365 * 86_400;
  const shownDeadlineError =
    deadlineError ??
    (deadlineTouched && !seedDeadlineValid
      ? "Choose a seed deadline from now up to one year ahead."
      : null);
  // A stored deadline that already passed is not a live choice: it is history.
  // One action replaces it with a future default.
  const storedDeadlinePassed =
    event.seedDeadlineAt !== null && event.seedDeadlineAt <= nowSecs();
  const showDeadlineField =
    event.seedRoundOpen || !storedDeadlinePassed || replacingDeadline;

  useEffect(() => {
    if (extending) {
      document.getElementById("seed-deadline-move")?.focus();
    }
  }, [extending]);

  useEffect(() => {
    if (replacingDeadline) {
      document.getElementById("seed-deadline")?.focus();
    }
  }, [replacingDeadline]);

  // The next step asks; the card owns the file picker and the close dialog.
  useEffect(() => {
    if (uploadRequest > 0) {
      void choosePack();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [uploadRequest]);
  useEffect(() => {
    if (closeRequest > 0) {
      setConfirmClose(true);
    }
  }, [closeRequest]);

  function focusTitle() {
    document.getElementById("seed-round-title")?.focus();
  }
  const isTauri = "__TAURI_INTERNALS__" in window;

  async function choosePack() {
    setProblem(null);
    try {
      let path = "demo-pack.zip";
      if (isTauri) {
        const picked = await openDialog({
          multiple: false,
          directory: false,
          filters: [
            {
              name: event.packType === "Reference track" ? "Reference track" : "Starter pack",
              extensions: packFileExtensions(event.packType),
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
      setProblem(describeHostError(uploadError));
    } finally {
      setBusy(false);
    }
  }

  async function openRound() {
    const deadlineAt = zonedEpoch(effectiveDeadline, zone);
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
    const deadlineAt = zonedEpoch(effectiveDeadline, zone);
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
  const packExtensions = packFileExtensions(event.packType);
  const make = packMake(event.packType);
  const asyncMode = event.mode === "Async";
  // The card reads its own phase: intake can close before the host does.
  const seedClosed =
    event.seedDeadlineAt !== null && event.seedDeadlineAt <= nowSecs();
  // The chip reads the same state as the join card and the next step.
  const seedState = !event.seedRoundOpen
    ? "Not open"
    : seedClosed
      ? "Deadline passed"
      : allSeedsIn(event)
        ? "Every seed is in"
        : "Open";
  const seedTone = !event.seedRoundOpen ? "info" : seedClosed ? "warn" : "ok";
  const lateSeedNames = lateSeeds
    .map((seed) => `${seed.displayName} (${seed.trackCode})`)
    .join(", ");
  const openLabel = asyncMode ? "open seed intake" : "open Round 1";
  // A disabled Open says why, next to the button.
  const openBlocker = !ready
    ? `Upload the ${noun} to ${openLabel}. The app keeps the file on this computer and sends it to each participant by direct message.`
    : null;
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
              : `Each seeded participant makes one track${make}. Round 1 is the seed round and counts in the event length. ${exchangeRangeLine(
                  event.totalRounds,
                )} A person without a seed becomes a fill-in when the roster locks.`}
          </p>
        </div>
        <StatusChip tone={seedTone}>
          {seedState}
        </StatusChip>
      </div>

      {problem ? (
        <div className="banner banner--danger" role="alert">
          <Icon name="alert" size={20} />
          <div>
            <p>{problem.message}</p>
            <p className="banner__meta">
              Error code <code>{problem.code}</code>
            </p>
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
                {/* The same chip list as the join card's formats. */}
                <div className="join-formats">
                  <span>Allowed files:</span>
                  <ul role="list">
                    {packExtensions.map((item) => (
                      <li key={item}>
                        <code>.{item}</code>
                      </li>
                    ))}
                  </ul>
                </div>
                <p className="card__meta">
                  {pack
                    ? `${pack.filename} · ${(pack.size / (1024 * 1024)).toFixed(1)} MB`
                    : event.packId
                      ? `The ${noun} is uploaded`
                      : `No ${noun} uploaded yet`}
                </p>
              </div>
              {/* Until a file exists, the next step carries the upload. */}
              {ready ? (
                <Button
                  id="upload-host-pack"
                  variant="secondary"
                  icon="file"
                  onClick={choosePack}
                  disabled={busy}
                >
                  {`Replace the ${noun}…`}
                </Button>
              ) : null}
            </div>
          ) : null}

          {showDeadlineField ? (
            <>
              <div className="seed-round-row seed-round-row--field">
                <Field
                  label="Seed deadline"
                  htmlFor="seed-deadline"
                  helpId="seed-deadline-help"
                  help="The default is one week ahead. A late seed does not count until you accept it."
                >
                  <ZonedDateTimeInput
                    id="seed-deadline"
                    zone={zone}
                    describedBy={
                      shownDeadlineError
                        ? "seed-deadline-help seed-deadline-error"
                        : "seed-deadline-help"
                    }
                    invalid={Boolean(shownDeadlineError)}
                    value={effectiveDeadline}
                    onChange={(value) => {
                      setDeadlineTouched(true);
                      setDeadline(value);
                    }}
                  />
                </Field>
                <Button
                  id="open-seed-round"
                  variant={ready ? "primary" : "secondary"}
                  icon="play"
                  onClick={openRound}
                  disabled={busy || !ready || !seedDeadlineValid}
                  describedBy={openBlocker ? "open-seed-blocker" : undefined}
                >
                  {asyncMode ? "Open seed intake" : "Open Round 1"}
                </Button>
              </div>
              {openBlocker ? (
                <p className="field-help" id="open-seed-blocker">
                  {openBlocker}
                </p>
              ) : null}
              {shownDeadlineError ? (
                <p
                  className="field-help field-help--danger"
                  id="seed-deadline-error"
                  role="alert"
                >
                  {shownDeadlineError}
                </p>
              ) : null}
            </>
          ) : (
            <div className="seed-round-row seed-round-row--field">
              <div>
                <strong>Seed deadline passed</strong>
                <p className="field-help">
                  {formatStamp(event.seedDeadlineAt!, zone)}. Late seeds wait
                  for your review.
                </p>
              </div>
              <Button
                variant={ready ? "primary" : "secondary"}
                icon="calendar"
                onClick={() => {
                  setDeadline(null);
                  setDeadlineTouched(false);
                  setDeadlineError(null);
                  setReplacingDeadline(true);
                }}
              >
                Choose a new deadline
              </Button>
            </div>
          )}
        </>
      ) : (
        <>
          {lateSeeds.length > 0 ? (
            <p className="field-help field-help--danger" id="late-seed-help">
              Accept or decline the late {lateSeeds.length === 1 ? "seed" : "seeds"}{" "}
              from {lateSeedNames} before you close{" "}
              {asyncMode ? "seed intake" : "Round 1"}.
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
                <ZonedDateTimeInput
                  id="seed-deadline-move"
                  zone={zone}
                  describedBy="seed-deadline-move-help"
                  value={effectiveDeadline}
                  onChange={setDeadline}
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
              {closeInNextStep ? null : (
              <Button
                variant="secondary"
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
              )}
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
            {seedClosed
              ? "Closing locks the roster. "
              : "Closing stops seed intake and locks the roster. "}
            {asyncMode
              ? "The queue can start after the roster is locked."
              : "New people cannot join after this."}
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
          {/* The page header states the seed deadline once. */}
          <dl className="review-grid">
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

        </>
      )}

      {confirmClose ? (
        <Dialog
          title={asyncMode ? "Close seed intake?" : "Close joining?"}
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

/** The default deadline: one week ahead, so it is never in the past. */
function nextSeedDeadline() {
  return Math.floor(nowSecs()) + 7 * 24 * 60 * 60;
}
