import { useEffect, useState } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import type {
  AlbumArtInfo,
  Decision,
  EventSummary,
  FillInReview,
  HandoverSheet,
  HostProblem,
  MissionControl,
  PackInfo,
  PublishBlocker,
  RevealAlbumTrack,
} from "../types";
import type { PublishResult } from "../PublishDialog";
import { PublishDialog } from "../PublishDialog";
import { StopQueueDialog } from "../StopQueueDialog";
import { describeHostError, loadAlbumArt, removeAlbumArt, uploadAlbumArt } from "../data/client";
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
import { HostFilesCard } from "./mission/HostFiles";
import { AlbumCompareDialog } from "../components/CompareDialog";
import { Icon } from "../icons";
import {
  formatDuration,
  formatStamp,
  formatWeekdayDay,
  nowSecs,
  formatZonedField,
  zonedEpoch,
} from "../format";
import { JoinInstructions, joinMessageText } from "./JoinInstructions";
import type { BotState } from "../botState";
import { Queue, type QueueHandlers } from "./mission/Queue";
import { RoundRows } from "./mission/RoundRows";
import { buildQueue, type NextStepItem, type QueueItem } from "./mission/Queue";
import {
  allSeedsIn,
  canCloseJoin,
  emptyTracksLine,
  nextSeedDeadline,
  passOnLine,
  gapReasonsLine,
  joinCard,
  missionPhaseLine,
  packMake,
  packNoun,
  turnsLine,
  quietLine,
  roundName,
  timelineLine,
  canStopQueue as queueCanStop,
  deadlineNoun,
  closeLabel,
  closeVerb,
} from "./mission/phase";
import { lengthSummary } from "./mission/length";
import { capital, maskPeople, useTrackName, useTrackNames } from "../trackNames";
import { countOf, messages } from "../i18n";
import { Term } from "../components/help/Term";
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
  onReopenSeedRound,
  onExtendSeedDeadline,
  onDecideLateSeed,
  onMoveRoundDeadline,
  onLoadFillInReview,
  onAssignFillIn,
  onPassFillIn,
  onStartFillInList,
  carriedFillIn,
  onCarryTaken,
  carriedUpload = false,
  onUploadTaken,
  onLoadHandover,
  onExportHandover,
  onPauseEvent,
  onResumeEvent,
  onStopQueue,
  onDecideSeedReview,
  onPostJoinMessage,
  publish,
  channelWarning,
  channelMissing = false,
}: {
  data: MissionControl;
  timezone?: string;
  /** The pill's one bot state: the card and the instructions read it too. */
  bot: BotState;
  botConfigured: boolean;
  channelsReady: boolean;
  onAction: (label: string) => void;
  /** `hours` is the length that the deadline card's split button chose (D-098). */
  onDecision: (decision: Decision, action: string, hours?: number) => void | Promise<unknown>;
  onSendRejoinNote: (item: QueueItem) => void;
  /** MSW-201: add a file for the person on a missed card. */
  onAddFile?: (participantId: string, path: string) => Promise<void>;
  onNavigate: (view: "audit" | "settings" | "setup") => void;
  onUploadPack: (path: string) => Promise<PackInfo>;
  onOpenSeedRound: (deadlineAt: number, channelId: string | null) => Promise<void>;
  onCloseSeedRound: () => Promise<void>;
  onReopenSeedRound: (deadlineAt: number) => Promise<void>;
  onExtendSeedDeadline: (deadlineAt: number) => Promise<void>;
  onDecideLateSeed: (id: string, accept: boolean) => Promise<void>;
  onMoveRoundDeadline: (roundNo: number, deadlineAt: number, reason: string) => Promise<void>;
  onLoadFillInReview: (trackCode: string, roundNo: number) => Promise<FillInReview>;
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
  /** Setup asked for the pack upload: open the picker once on arrival. */
  carriedUpload?: boolean;
  onUploadTaken?: () => void;
  /** Called once the carried target is in the dialog state. */
  onCarryTaken?: () => void;
  onLoadHandover: () => Promise<HandoverSheet>;
  onExportHandover: (format: "csv" | "html") => Promise<boolean>;
  /** MSW-113: pause or resume the whole event. */
  onPauseEvent: () => Promise<void>;
  onResumeEvent: () => Promise<void>;
  /** D-125: stop the queue. Open offers and claimed turns finish. */
  onStopQueue?: () => Promise<void>;
  /** MSW-124: keep one pack mark, or ask that person for a new seed. */
  onDecideSeedReview: (trackCode: string, keep: boolean) => Promise<void>;
  /** MSW-240: post the join message through the outbox. */
  onPostJoinMessage: (content: string) => Promise<boolean>;
  /** MSW-254: the same dialog and checks as the Reveal tab. */
  publish: {
    album: RevealAlbumTrack[];
    blockers: PublishBlocker[];
    albumBytes?: number | null;
    uploadLimit?: number | null;
    /** The channel posts, so the host reads them before publishing. */
    posts?: string[];
    onSetTitle: (trackCode: string, title: string) => Promise<void>;
    onPublish: () => Promise<PublishResult>;
    onReviewTurns: () => void;
  };
  /** D-134: the reveal channel overlaps the announcement or host channel. */
  channelWarning?: string | null;
  /** True when the app knows that no reveal channel is mapped. */
  channelMissing?: boolean;
}) {
  const query = new URLSearchParams(window.location.search);
  // D-113: every card names the seed owner, never the track code.
  const track = useTrackName();
  const names = track.names;
  // D-126: the host can stop a running or a paused queue; a paused signup has
  // no queue. R12: a link request is honored only when the queue can stop now,
  // so a later start cannot open the destructive dialog without a click.
  const canStopQueue = onStopQueue !== undefined && queueCanStop(data.event, data.queueOverview);
  const [handoverOpen, setHandoverOpen] = useState(() => query.get("dialog") === "handover");
  const [compareOpen, setCompareOpen] = useState(() => query.get("dialog") === "compare");
  const [closeRequest, setCloseRequest] = useState(0);
  // The top join action posts through the outbox and reports once.
  const [joinPost, setJoinPost] = useState<"idle" | "posting" | "posted" | "already" | "failed">(
    "idle",
  );
  const [uploadRequest, setUploadRequest] = useState(() => (carriedUpload ? 1 : 0));
  const [confirmReveal, setConfirmReveal] = useState(
    () =>
      query.get("dialog") === "reveal" &&
      (data.event?.stage === "Active" || data.event?.stage === "Paused"),
  );
  const [confirmPass, setConfirmPass] = useState<QueueItem | null>(null);
  const [confirmMiss, setConfirmMiss] = useState<QueueItem | null>(() =>
    // The design matrix opens the confirmation at 1280 with one query.
    query.get("dialog") === "missed"
      ? (buildQueue(data, bot, { names }).find((item) => item.kind === "Deadline") ?? null)
      : null,
  );
  const [moveDeadline, setMoveDeadline] = useState<string | null>(null);
  const [pauseBusy, setPauseBusy] = useState(false);
  const [confirmStopQueue, setConfirmStopQueue] = useState(
    () => query.get("dialog") === "stop-queue" && canStopQueue,
  );
  const [stopBusy, setStopBusy] = useState(false);
  const [fillInTarget, setFillInTarget] = useState<FillInTarget | null>(() => {
    if (carriedFillIn) {
      return carriedFillIn;
    }
    if (query.get("dialog") !== "fillin") {
      return null;
    }
    const item = buildQueue(data, bot, { names }).find((entry) => entry.kind === "Fill-in");
    if (!item?.trackCode) {
      return null;
    }
    const event = data.event;
    const roundNo = item.roundNo ?? 2;
    return {
      trackCode: item.trackCode,
      roundNo,
      holderName: item.decision?.holderName ?? null,
      holderState: item.decision?.holderState ?? null,
      deadlineAt: event && event.round === roundNo ? (event.roundDeadlineAt ?? null) : null,
    };
  });

  // The carried target is one-shot: the dialog owns it from here.
  useEffect(() => {
    if (carriedFillIn) {
      onCarryTaken?.();
    }
    if (carriedUpload) {
      onUploadTaken?.();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // R13: a refused stop link must not survive a remount or reload. Drop the
  // query parameter, so a later start cannot reopen the destructive dialog.
  useEffect(() => {
    if (canStopQueue) {
      return;
    }
    const url = new URL(window.location.href);
    if (url.searchParams.get("dialog") === "stop-queue") {
      url.searchParams.delete("dialog");
      window.history.replaceState({}, "", `${url.pathname}${url.search}${url.hash}`);
    }
  }, [canStopQueue]);

  if (data.firstRun || !data.event) {
    return (
      <FirstRun
        botConfigured={botConfigured}
        botOnline={bot.kind === "online"}
        channelsReady={channelsReady}
        onAction={onAction}
      />
    );
  }

  const event = data.event;
  // Read the event's stored zone, not the host's current OS zone. A host who
  // travels must still see the deadline the engine stored.
  const zone = event?.hostTimezone ?? timezone;
  // The closing round's tracks that will stay empty, and the stranded turns
  // that get their pass inline on the next-step card (MSW-253).
  const closingRound = data.rounds.find(
    (row) => row.state === "current" && row.kind === "exchange",
  );
  // A hole has no assignment row, so its cell reads planned, not gap.
  const emptyTracks = closingRound
    ? [
        ...new Set([
          ...closingRound.cells.flatMap((cell, index) =>
            cell === "gap" ? [closingRound.trackCodes[index]] : [],
          ),
          ...(data.holes ?? [])
            .filter((hole) => hole.roundNo === closingRound.round)
            .map((hole) => hole.trackCode),
        ]),
      ]
    : [];
  const strandedTurns = (data.unresolved ?? []).filter((turn) => turn.passOnly);
  const moveDeadlineAt = moveDeadline ? zonedEpoch(moveDeadline, zone) : Number.NaN;
  const moveDeadlineValid =
    Number.isFinite(moveDeadlineAt) &&
    moveDeadlineAt > Math.max(nowSecs(), event?.roundDeadlineAt ?? 0) + 60 &&
    moveDeadlineAt <= nowSecs() + 365 * 86_400;
  const join = joinCard(event);
  // The join phase owns one primary: close joining, after one confirmation.
  // "Copy join instructions" stays in the join card as a secondary action.
  // The chip and this button read the same state (MSW-252).
  // Inviting comes first. Closing joining is the primary only when every
  // expected seed is in; before that the join card's "Post the join message"
  // is the action a host needs. Closing early stays possible, and the confirm
  // names what the missing seeds become (cold-start review, cycle 5).
  const everySeedIn = allSeedsIn(event);
  // The engine closes a roster with two or more seeds. Missing seeds become
  // fill-ins, and the confirm dialog says so. A missing seed must not block
  // the core next step after the seed deadline.
  const canClose = event.seedRoundOpen && event.seeded >= 2 && data.lateSeeds.length === 0;
  const seedClosed = event.seedDeadlineAt !== null && event.seedDeadlineAt <= nowSecs();
  // The top card carries the phase's real action. While intake is open and
  // the deadline is ahead, that action is the join message; after the
  // deadline it is the close. Both stay on the first screen (host setup
  // review, cycle 5).
  const joinPrimary: QueueHandlers["joinPrimary"] = !canCloseJoin(event)
    ? null
    : seedClosed || everySeedIn
      ? {
          label: closeLabel(event),
          icon: "lock",
          run: () => setCloseRequest((count) => count + 1),
          disabled: !canClose,
          describedBy: canClose
            ? undefined
            : data.lateSeeds.length > 0
              ? "late-seed-help"
              : "seed-minimum-help",
        }
      : bot.kind === "online"
        ? {
            label:
              joinPost === "posted" || joinPost === "already"
                ? "Join message posted"
                : "Post the join message",
            icon: "mail",
            disabled: joinPost === "posting" || joinPost === "posted" || joinPost === "already",
            describedBy: "join-post-help",
            run: () => {
              setJoinPost("posting");
              void onPostJoinMessage(
                joinMessageText({
                  formats: data.join.formats,
                  maxMib: data.join.maxFileMib,
                  openSchedule: event.openSchedule,
                  exchangeRounds: event.exchangeRounds,
                  handoffPolicy: event.handoffPolicy,
                  mode: event.mode,
                  botOnline: true,
                  hasPack: event.hasPack,
                  seedStep: join.seedStep,
                }),
              )
                .then((sent) => setJoinPost(sent ? "posted" : "already"))
                .catch(() => setJoinPost("failed"));
            },
          }
        : null;
  // The join card owns the page's one primary while people can still join;
  // the queue's phase step stays secondary (cold-start review, cycle 5).
  // Resume owns the primary while paused; the join card owns it while people
  // can still join; otherwise the queue's next step does.
  const queuePrimary = !(
    (event.stage === "Join phase" && join.open && !everySeedIn) ||
    event.stage === "Paused"
  );
  // MSW-162: one index of every open decision. The phase's next step joins it
  // as a row, unless a join card already owns the same control.
  const quiet = quietLine(event, zone, data.queueOverview);
  // MSW-240: the phases with the real times they turn, from the same event
  // snapshot that the header and the chips read.
  const timeline = timelineLine(event, zone);
  // D-124 (S5): Draft names the first host action on the card, not only in a
  // line. The engine's Draft next action sets up the deadline on this page.
  const stepAction = data.nextAction
    ? {
        label: data.nextAction.actionLabel,
        detail: data.nextAction.detail,
        title: data.nextAction.title,
      }
    : quietAction(event);
  // A join card and this next step would offer the same Close control.
  const joinCardOwnsClose =
    stepAction?.label === closeLabel(event) &&
    (data.decisions.some((decision) => decision.kind === "Seeds") || data.lateSeeds.length > 0);
  // R1 #8: the queue sends each batch by itself. "Send now" is optional, so
  // the card reads as the quiet line with a secondary button. D-124: in Draft
  // the seed card's Open Round 1 stays the page's one primary, so the card's
  // shortcut is secondary.
  const optionalStep =
    (event.mode === "Queue" && stepAction?.label === "Send now") || event.phase === "setup";
  const stepHeadline = optionalStep
    ? quiet
    : stepAction && quiet.startsWith("Nothing needs you")
      ? "title" in stepAction && stepAction.title
        ? stepAction.title
        : stepAction.label
      : quiet;
  const openingStep = stepAction
    ? stepAction.label.startsWith("Open Round ") || stepAction.label.startsWith("Reveal")
    : false;
  const nextStep: NextStepItem | null =
    stepAction && !joinCardOwnsClose
      ? {
          title: stepHeadline,
          detail: stepAction.detail,
          actionLabel: stepAction.label,
          // The join card is not here to carry the close state, so the row does.
          disabled: stepAction.label === closeLabel(event) ? !canClose : undefined,
          describedBy:
            stepAction.label === closeLabel(event) && !canClose
              ? data.lateSeeds.length > 0
                ? "late-seed-help"
                : "seed-minimum-help"
              : undefined,
          note: openingStep
            ? emptyTracks.length === 0
              ? null
              : track.names.hidden
                ? `${countOf(emptyTracks.length, "track")} will stay empty.`
                : emptyTracksLine(emptyTracks.map((code) => track.name(code)))
            : null,
          optional: optionalStep,
          passTurns: openingStep
            ? strandedTurns.map((turn) => ({
                trackCode: turn.trackCode,
                roundNo: turn.roundNo,
              }))
            : [],
        }
      : null;
  // The pack marks come from the snapshot, so the card shrinks when the host's
  // decision lands. One source, no local copy to fall out of date.
  const queue = buildQueue(data, bot, { nextStep, timezone, names });
  const paused = event.stage === "Paused";
  // D-123: an exchange round with one submitted cell has a turn to compare.
  const canCompare = data.rounds.some(
    (row) => row.kind === "exchange" && row.cells.includes("submitted"),
  );
  const canPause = event.stage === "Active" || event.stage === "Join phase";

  const handlers: QueueHandlers = {
    onNextStep: (item) => {
      const label = item.actionLabel ?? "";
      // The next step runs its own control: the file picker, the round's field,
      // or the confirm dialog. No flow asks for a value the app knows.
      if (label.startsWith("Upload the ")) {
        setUploadRequest((count) => count + 1);
        return;
      }
      if (label === "Open Round 1" || label === "Open joining") {
        document.getElementById("open-seed-round")?.focus();
        return;
      }
      if (label === "Reveal event") {
        setConfirmReveal(true);
        return;
      }
      if (label === closeLabel(event)) {
        setCloseRequest((count) => count + 1);
        return;
      }
      onAction(label);
    },
    onSeedReview: (trackCode, keep) => {
      void onDecideSeedReview(trackCode, keep);
    },
    onDecision: (item, action, hours) =>
      item.decision ? onDecision(item.decision, action, hours) : undefined,
    onMarkMissed: (item) => setConfirmMiss(item),
    onPassFillIn: (item) => {
      if (item.trackCode && item.roundNo != null) {
        setConfirmPass(item);
      }
    },
    onAppointFillIn: (item) => {
      const roundNo = item.roundNo ?? 2;
      setFillInTarget({
        trackCode: item.trackCode ?? "",
        roundNo,
        holderName: item.decision?.holderName ?? null,
        holderState: item.decision?.holderState ?? null,
        deadlineAt: roundNo === event.round ? (event.roundDeadlineAt ?? null) : null,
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
        description={missionPhaseLine(event, zone, data.queueOverview)}
        actions={
          canPause ? (
            <div className="header-actions header-actions--stacked">
              <div className="header-actions__row">
                {canStopQueue ? (
                  <Button
                    variant="secondary"
                    icon="stop"
                    disabled={stopBusy}
                    onClick={() => setConfirmStopQueue(true)}
                  >
                    Stop the queue
                  </Button>
                ) : null}
                <Button
                  id="pause-event"
                  variant="secondary"
                  icon="pause"
                  disabled={pauseBusy}
                  describedBy="pause-event-help"
                  onClick={async () => {
                    setPauseBusy(true);
                    try {
                      await onPauseEvent();
                    } finally {
                      setPauseBusy(false);
                    }
                  }}
                >
                  Pause the event
                </Button>
              </div>
              {/* A permanent three-line note under the button pushed the next
                  call down the page (visual review, cycle 5). The explanation
                  waits behind one quiet line. */}
              <details className="page-help-disclosure">
                <summary>What a pause does</summary>
                <span className="field-help" id="pause-event-help">
                  No offers, reminders, expiries, or fill-in appointments run. Each deadline moves
                  later by the length of the pause.
                </span>
              </details>
            </div>
          ) : undefined
        }
      />

      {paused ? (
        <section
          className="banner banner--warn pause-banner"
          role="status"
          aria-labelledby="pause-title"
        >
          <Icon name="pause" size={20} />
          <div>
            <h2 id="pause-title">
              Paused
              {event.pausedSecs != null ? ` ${formatDuration(event.pausedSecs)}` : ""}
            </h2>
            <p>
              No offers, reminders, expiries, or fill-in appointments run. Each open deadline moves
              later by the length of the pause.
            </p>
            <div className="banner__actions">
              <Button
                id="resume-event"
                actionId="resume-event"
                // While paused, resuming is the action the page asks for: the
                // one primary (approved in cycle 5).
                variant="primary"
                icon="play"
                disabled={pauseBusy}
                describedBy="pause-resume-help"
                onClick={async () => {
                  setPauseBusy(true);
                  try {
                    await onResumeEvent();
                  } finally {
                    setPauseBusy(false);
                  }
                }}
              >
                Resume
              </Button>
              {/* D-126/D-127: a paused queue can still be stopped, and this
                  page is where the host sees the frozen reveal gate. */}
              {canStopQueue ? (
                <Button
                  variant="secondary"
                  icon="stop"
                  disabled={stopBusy}
                  onClick={() => setConfirmStopQueue(true)}
                >
                  Stop the queue
                </Button>
              ) : null}
              <span className="field-help" id="pause-resume-help">
                {event.pausedSecs != null
                  ? `Resume moves each open deadline later by ${
                      event.pausedSecs < 60
                        ? "less than a minute"
                        : formatDuration(event.pausedSecs)
                    }.`
                  : "Resume moves each open deadline later by the length of the pause."}
              </span>
            </div>
          </div>
        </section>
      ) : null}

      {timeline ? (
        <p className="timeline-line">
          <Icon name="clock" size={16} />
          {timeline}
        </p>
      ) : null}

      <p className={`privacy-line${event.openSchedule ? " privacy-line--warn" : ""}`}>
        <Icon name={event.openSchedule || names.hidden ? "eye-off" : "shield"} size={16} />
        {names.hidden
          ? "Names are hidden for screen sharing. The app says “a track”."
          : event.openSchedule
            ? `Open schedule is on. The event is not anonymous between participants: everyone can see who edits which track${event.mode === "Queue" ? "" : " in each round"}.`
            : messages.privacy}
      </p>

      {/* The Next call comes first on every phase. */}
      <Queue
        items={queue}
        timezone={zone}
        handlers={handlers}
        primary={queuePrimary}
        paused={paused}
        empty={
          <QuietState
            event={event}
            zone={zone}
            overview={data.queueOverview}
            onReveal={() => setConfirmReveal(true)}
          />
        }
      />
      {joinPrimary?.label === "Post the join message" ||
      joinPrimary?.label === "Join message posted" ? (
        <span className="visually-hidden" id="join-post-help">
          Sends this text to the announcement channel for you.
        </span>
      ) : null}
      {joinPost === "posted" || joinPost === "already" || joinPost === "failed" ? (
        <p className="field-help" role="status">
          {joinPost === "posted"
            ? "The message is in the announcement channel."
            : joinPost === "already"
              ? "The message was already in the announcement channel."
              : "The message was not posted. Try again."}
        </p>
      ) : null}

      {/* People can join in Draft too, before Round 1 opens: the card shows
          the command and the post action, and says when the bot writes. */}
      {event.stage === "Join phase" || event.stage === "Setup" ? (
        <JoinInstructions
          formats={data.join.formats}
          maxMib={data.join.maxFileMib}
          openSchedule={event.openSchedule}
          showOpenBanner={false}
          exchangeRounds={event.exchangeRounds}
          handoffPolicy={event.handoffPolicy}
          mode={event.mode}
          hasPack={event.hasPack}
          // The seed round card beside it carries the state as a chip: one
          // status, one place, one drawing (visual review, cycle 5).
          meta=""
          detail={join.open ? join.detail : messages.join.closedDetail}
          seedStep={join.seedStep}
          note={join.note}
          open={join.open}
          botOnline={bot.kind === "online"}
          // When every seed is in, the card keeps the command and the post
          // action but drops the seed steps: that ask is done.
          printSteps={join.open && !everySeedIn}
          onPost={
            (event.stage === "Join phase" || event.stage === "Setup") &&
            bot.kind === "online" &&
            // A Seeds card already owns the post. With no seeds decision,
            // the join card keeps it even when it is the next step.
            (joinPrimary?.label !== "Post the join message" ||
              !data.decisions.some((decision) => decision.kind === "Seeds")) &&
            joinPrimary?.label !== "Join message posted"
              ? onPostJoinMessage
              : undefined
          }
        />
      ) : null}

      {/* R3 #1: the card stays in Schedule review, where the host can reopen
          Round 1 (or joining) before the schedule starts. */}
      {event.stage === "Setup" ||
      event.stage === "Join phase" ||
      event.stage === "Schedule review" ? (
        <>
          {event.hasPack || !event.seedRoundOpen ? (
            <StarterPackCard
              event={event}
              uploadRequest={uploadRequest}
              onUploadPack={onUploadPack}
            />
          ) : null}
          <SeedRoundCard
            event={event}
            lateSeeds={data.lateSeeds}
            zone={zone}
            closeRequest={closeRequest}
            closeInNextStep={joinPrimary?.label === closeLabel(event)}
            onOpenSeedRound={onOpenSeedRound}
            onCloseSeedRound={onCloseSeedRound}
            onReopenSeedRound={onReopenSeedRound}
            onExtendSeedDeadline={onExtendSeedDeadline}
            onOpenSettings={() => onNavigate("settings")}
          />
        </>
      ) : null}

      {event.stage !== "Reveal" ? <AlbumArtCard /> : null}

      <div className="mission-grid">
        <div className="mission-main">
          {data.queueOverview ? <QueueCard data={data} /> : null}

          {data.rounds.length > 0 ? (
            <section className="card rounds-card" aria-labelledby="rounds-title">
              <div className="card__header">
                <div>
                  <h2 id="rounds-title">Rounds</h2>
                  <p className="card__subtitle">
                    {event.round <= 1 ? `In ${roundName(1)}, each person makes a seed. ` : ""}
                    Each cell is one track.
                  </p>
                </div>
                {/* The round control stays available while a turn card is
                    open: the host may need to move the whole round. */}
                {event.phase === "exchange-round" || canCompare ? (
                  <div className="header-actions">
                    {/* D-123: the A/B player for every submitted turn. */}
                    {canCompare ? (
                      <Button
                        variant="quiet"
                        icon="play"
                        readOnlyAllowed
                        onClick={() => setCompareOpen(true)}
                      >
                        Compare before/after
                      </Button>
                    ) : null}
                    {event.phase === "exchange-round" ? (
                      <Button
                        variant="quiet"
                        icon="clock"
                        onClick={() => {
                          const base = Math.max(
                            event.roundDeadlineAt ?? nowSecs() + 24 * 3600,
                            nowSecs(),
                          );
                          setMoveDeadline(formatZonedField(base + 3600, zone));
                        }}
                      >
                        Extend deadline
                      </Button>
                    ) : null}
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
          <HostFilesCard onOpenHandover={() => setHandoverOpen(true)} />
        </div>

        <aside className="mission-aside" aria-label="Event facts">
          <section className="card facts-card" aria-labelledby="event-facts-title">
            <div className="card__header">
              <h2 id="event-facts-title">Event facts</h2>
            </div>
            <dl className="facts">
              {data.facts
                // The Round 1 fact is stale once Round 1 closes.
                .filter(
                  (fact) =>
                    fact.label !== "Timezone" &&
                    (fact.label !== "Round 1" ||
                      event.phase === "setup" ||
                      event.phase === "seed-round"),
                )
                .map((fact) => (
                  <div className="facts__row" key={fact.label}>
                    <dt>{fact.label}</dt>
                    <dd>{track.mask(fact.value)}</dd>
                  </div>
                ))}
              {event.revealEstimateAt && event.mode !== "Queue" ? (
                <div className="facts__row">
                  <dt>Reveal estimate</dt>
                  <dd>
                    About {formatWeekdayDay(event.revealEstimateAt, zone).replace(/ /g, "\u00a0")}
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
              <Button id="keep-waiting" variant="quiet" onClick={() => setConfirmMiss(null)}>
                Keep waiting
              </Button>
              <Button
                variant="danger"
                actionId="mark-turn-missed"
                onClick={() => {
                  if (confirmMiss.decision) {
                    void onDecision(confirmMiss.decision, "missed");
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
            Missed turn{confirmMiss.trackCode ? ` on ${track.name(confirmMiss.trackCode)}` : ""}:{" "}
            {track.mask(confirmMiss.decision?.holderName ?? "this person")} never gets this track
            again;{" "}
            {event.mode === "Queue"
              ? data.queueOverview?.stopped
                ? "the queue is stopped, so the track stays out."
                : "it goes back to the queue."
              : event.fillInFlow === "host_appoints"
                ? "it becomes an empty spot until you choose a fill-in, or pass the track on unchanged."
                : "it moves on unchanged or to someone who will take it."}{" "}
            This cannot be undone.
          </p>
        </Dialog>
      ) : null}

      {confirmPass ? (
        <Dialog
          title={`Pass ${confirmPass.trackCode ? track.name(confirmPass.trackCode) : "the track"} unchanged?`}
          onClose={() => setConfirmPass(null)}
          footer={
            <>
              <Button variant="secondary" onClick={() => setConfirmPass(null)}>
                Keep it
              </Button>
              <Button
                variant="danger"
                actionId="pass-track"
                onClick={() => {
                  const item = confirmPass;
                  setConfirmPass(null);
                  if (item.trackCode && item.roundNo != null) {
                    void onPassFillIn(item.trackCode, item.roundNo);
                  }
                }}
              >
                Pass the track unchanged
              </Button>
            </>
          }
        >
          <p>The track goes on unchanged with no new edit. This cannot be undone.</p>
        </Dialog>
      ) : null}

      {confirmReveal ? (
        <PublishDialog
          album={publish.album}
          blockers={publish.blockers}
          albumBytes={publish.albumBytes ?? null}
          uploadLimit={publish.uploadLimit ?? null}
          posts={publish.posts}
          pendingLateSeeds={data.lateSeeds.length}
          mode={event.mode}
          channelMissing={channelMissing}
          channelWarning={channelWarning}
          maskPosts={names.hidden}
          names={names}
          onSetTitle={publish.onSetTitle}
          onPublish={publish.onPublish}
          onClose={() => setConfirmReveal(false)}
          onReviewTurns={() => {
            setConfirmReveal(false);
            publish.onReviewTurns();
          }}
        />
      ) : null}

      {confirmStopQueue && canStopQueue && onStopQueue ? (
        <StopQueueDialog
          tracksOut={data.queueOverview?.tracksOut ?? 0}
          paused={event.stage === "Paused"}
          busy={stopBusy}
          onClose={() => setConfirmStopQueue(false)}
          onStop={async () => {
            setStopBusy(true);
            try {
              await onStopQueue();
              setConfirmStopQueue(false);
            } finally {
              setStopBusy(false);
            }
          }}
        />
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
            await onStartFillInList(fillInTarget.trackCode, fillInTarget.roundNo, participantIds);
          }}
          onClose={() => setFillInTarget(null)}
          onPassUnchanged={async () => {
            await onPassFillIn(fillInTarget.trackCode, fillInTarget.roundNo);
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
                actionId="move-round-deadline"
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
            {roundName(event.round)}, except fill-ins: a fill-in keeps the claim and edit window you
            set. Overdue work returns to claimed. Later individual extensions are preserved.
            Submitted work stays final.
          </p>
          <Field
            label="New deadline"
            htmlFor="move-round-deadline"
            helpId="move-round-deadline-help"
            help="The bot sends the new time to everyone whose deadline moved."
          >
            <ZonedDateTimeInput
              id="move-round-deadline"
              fieldId="move-round-deadline"
              zone={zone}
              describedBy={
                moveDeadlineValid
                  ? "move-round-deadline-help"
                  : "move-round-deadline-help move-round-deadline-error"
              }
              invalid={!moveDeadlineValid}
              value={moveDeadline}
              onChange={setMoveDeadline}
              adjustHours={[1, 6, 12]}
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
      {compareOpen ? (
        <AlbumCompareDialog mode={event.mode} onClose={() => setCompareOpen(false)} />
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
  onReveal,
}: {
  event: EventSummary;
  zone?: string;
  overview?: MissionControl["queueOverview"];
  onReveal?: () => void;
}) {
  // Nothing is open: one line says so. Every open decision is a row in the
  // index above, so a calm page never repeats the list (MSW-162).
  const line = quietLine(event, zone, overview);
  // A line that names a host task does not wear the "all clear" check.
  const clear = line.startsWith("Nothing needs you");
  return (
    <section className="queue queue--quiet" aria-labelledby="quiet-title">
      <div className="queue__empty-mark" aria-hidden="true">
        <Icon name={clear ? "check" : "clock"} size={18} />
      </div>
      <div>
        <Eyebrow>What needs you</Eyebrow>
        <h2 id="quiet-title">{line}</h2>
        {onReveal &&
        event.mode === "Queue" &&
        event.stage !== "Reveal" &&
        (overview?.stopped || overview?.done) ? (
          <Button variant="secondary" icon="play" onClick={onReveal}>
            Open reveal preview
          </Button>
        ) : null}
      </div>
    </section>
  );
}

function quietAction(event: EventSummary): { label: string; detail: string | null } | null {
  switch (event.phase) {
    case "setup":
      return {
        label: "Open Round 1",
        detail: "Choose the Round 1 deadline, then open Round 1.",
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

function QueueCard({ data }: { data: MissionControl }) {
  const overview = data.queueOverview;
  const event = data.event;
  if (!overview || !event) {
    return null;
  }
  return (
    <section className="card" aria-labelledby="queue-overview-title">
      <div className="card__header">
        <div>
          <h2 id="queue-overview-title">Queue</h2>
          {/* R3 #10: plain words. The next call states the next batch time. */}
          <p className="card__subtitle">
            Everyone shares one queue. The bot offers a track to a person, and they claim it when
            they are ready. A <Term term="batch">batch</Term> is one group of offers the bot sends.
          </p>
        </div>
      </div>
      <dl className="review-grid">
        <div>
          <dt>Tracks</dt>
          <dd>{overview.tracks}</dd>
        </div>
        <div>
          <dt>Turns</dt>
          <dd>{turnsLine(overview)}</dd>
        </div>
      </dl>
      {overview.paused > 0 ? (
        <p className="field-help">
          {overview.paused} paused. They get no offers until they use /swap resume, or you resume
          them on Participants.
        </p>
      ) : null}
      {gapReasonsLine(overview) ? (
        <details className="page-help-disclosure">
          <summary>Why some people do not get a track</summary>
          <p className="field-help">
            Each person edits only some of the tracks, so many person-and-track matches never
            happen. {gapReasonsLine(overview)}
          </p>
        </details>
      ) : null}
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
  // D-113: Hide names masks each seed owner and person, as in the audit log.
  const names = useTrackNames();
  return (
    <section className="card" aria-labelledby="activity-title">
      <div className="card__header">
        <div>
          <h2 id="activity-title">Recent activity</h2>
          <p className="card__subtitle">Host-only view. Participants never see these events.</p>
        </div>
        <Button variant="quiet" onClick={() => onNavigate("audit")}>
          Open audit log
        </Button>
      </div>
      <ul className="activity-list">
        {data.activity.slice(0, 6).map((entry) => {
          const actor = maskPeople(names, entry.people, entry.actor);
          // The engine's ready row reads "Participant ready": the actor is
          // already in the action. Printing both read "Participant Participant
          // ready Zeynep" (R6).
          const actionNamesActor =
            actor.length > 0 && entry.action.toLowerCase().startsWith(actor.toLowerCase());
          return (
            <li className="activity" key={entry.id}>
              <span className="activity__time">{entry.at}</span>
              <span className="activity__text">
                <strong>{actionNamesActor ? entry.action : actor}</strong>
                {actionNamesActor ? null : ` ${entry.action}`}{" "}
                <span className="activity__subject">
                  {maskPeople(names, entry.people, entry.subject)}
                </span>
              </span>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

function FirstRun({
  botConfigured,
  botOnline,
  channelsReady,
  onAction,
}: {
  botConfigured: boolean;
  botOnline: boolean;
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
      title: botConfigured ? (botOnline ? "Bot connected" : "Bot key saved") : "Connect the bot",
      copy: botConfigured
        ? botOnline
          ? "The bot key is in secure system storage."
          : "The bot key is saved. The bot starts when Discord answers."
        : "Add your own Discord bot key. It stays in secure system storage.",
    },
    {
      title: "Choose the server and channels",
      copy: "Pick the server, the announcement channel, and the reveal channel. Invite the bot with the shown permissions.",
    },
    {
      title: "Set up the event",
      copy: "Choose the name and the event shape. Add a starter pack later if you want one. Then people join by sending one track.",
    },
  ];
  return (
    <div className="view">
      <PageHeader
        title="Set up Monsquaz Swap"
        description="Monsquaz Swap turns one first track (seed) per person into an anonymous album. Start with the bot, then open the event."
      />
      <div className="first-run">
        <ol className="setup-steps">
          {items.map((item, index) => {
            const state = index === current ? "current" : index < current ? "done" : "next";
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
            actionId="first-run-next"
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
    <div className="view" role="status" aria-busy="true" aria-label="Loading mission control">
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

/** D-117: a starter pack is a module, a zip, or one audio file. */
const PACK_EXTENSIONS = [
  "zip",
  "it",
  "mptm",
  "xm",
  "mod",
  "s3m",
  "mtm",
  "669",
  "far",
  "wav",
  "flac",
  "mp3",
  "ogg",
];

function AlbumArtCard() {
  const [art, setArt] = useState<AlbumArtInfo | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<HostProblem | null>(null);
  const isTauri = "__TAURI_INTERNALS__" in window;

  useEffect(() => {
    loadAlbumArt()
      .then(setArt)
      .catch((error) => setProblem(describeHostError(error)));
  }, []);

  async function chooseArt() {
    setProblem(null);
    try {
      if (!isTauri) {
        setArt(await uploadAlbumArt("demo.png"));
        return;
      }
      const picked = await openDialog({
        multiple: false,
        directory: false,
        filters: [{ name: "Album art", extensions: ["png", "jpg", "jpeg"] }],
      });
      if (!picked || Array.isArray(picked)) {
        return;
      }
      setBusy(true);
      setArt(await uploadAlbumArt(picked));
    } catch (error) {
      setProblem(describeHostError(error));
    } finally {
      setBusy(false);
    }
  }

  async function clearArt() {
    setBusy(true);
    setProblem(null);
    try {
      await removeAlbumArt();
      setArt(null);
    } catch (error) {
      setProblem(describeHostError(error));
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="card" aria-labelledby="album-art-title">
      <div className="card__header">
        <div>
          <h2 id="album-art-title">Album art (optional)</h2>
          <p className="card__subtitle">
            A PNG or JPEG, up to 8 MB. The reveal posts it before the album and the ZIP keeps it
            beside the generated cover.
          </p>
        </div>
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
      <div className="seed-round-row">
        <p className="card__meta">
          {art
            ? `${art.filename} · ${
                art.size < 1024 * 1024
                  ? `${Math.max(1, Math.round(art.size / 1024))} KB`
                  : `${(art.size / (1024 * 1024)).toFixed(1)} MB`
              }`
            : "No album art"}
        </p>
        <div className="header-actions">
          <Button variant="secondary" icon="file" onClick={chooseArt} disabled={busy}>
            {art ? "Replace the art…" : "Upload art…"}
          </Button>
          {art ? (
            <Button variant="quiet" onClick={clearArt} disabled={busy}>
              Remove
            </Button>
          ) : null}
        </div>
      </div>
    </section>
  );
}

function StarterPackCard({
  event,
  uploadRequest,
  onUploadPack,
}: {
  event: MissionControl["event"] & EventSummary;
  uploadRequest: number;
  onUploadPack: (path: string) => Promise<PackInfo>;
}) {
  const locked = event.seedRoundOpen || event.stage === "Schedule review";
  // The reason the host sees must match where the host is: an open step, or
  // the schedule review where the card below reopens it.
  const step = event.mode === "Queue" ? "joining" : "Round 1";
  const lockedNote = event.seedRoundOpen
    ? `The starter pack cannot change after ${step} opens. Use a new event to change it.`
    : event.stage === "Schedule review"
      ? `The starter pack cannot change after ${step} opens. Use a new event to change it.`
      : null;
  const [pack, setPack] = useState<PackInfo | null>(null);
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<HostProblem | null>(null);
  const isTauri = "__TAURI_INTERNALS__" in window;
  const noun = packNoun();

  useEffect(() => {
    if (!locked && uploadRequest > 0) {
      void choosePack();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [locked, uploadRequest]);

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
              name: "Starter pack",
              extensions: PACK_EXTENSIONS,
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

  return (
    <section className="card" aria-labelledby="starter-pack-title">
      <div className="card__header">
        <div>
          <h2 id="starter-pack-title">Starter pack (optional)</h2>
          <p className="card__subtitle">
            {lockedNote ??
              `Upload it before ${step} opens. People start from it; without one they start from nothing. The bot posts it in the announcement channel.`}
          </p>
        </div>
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
      <div className="seed-round-row">
        <div>
          <div className="join-formats">
            <span>Allowed files:</span>
            <ul role="list">
              {PACK_EXTENSIONS.map((item) => (
                <li key={item}>
                  <code>.{item}</code>
                </li>
              ))}
            </ul>
          </div>
          <p className="card__meta">
            {pack
              ? `${pack.filename} · ${
                  pack.size < 1024 * 1024
                    ? `${Math.max(1, Math.round(pack.size / 1024))} KB`
                    : `${(pack.size / (1024 * 1024)).toFixed(1).replace(/\.0$/, "")} MB`
                }`
              : event.packId
                ? `The ${noun} is uploaded`
                : `No ${noun} uploaded`}
          </p>
        </div>
        {locked ? (
          <p className="field-help">{`Locked after ${step} opens.`}</p>
        ) : (
          <Button
            id="upload-host-pack"
            variant="secondary"
            icon="file"
            onClick={choosePack}
            disabled={busy}
          >
            {pack !== null || event.packId !== null ? `Replace the ${noun}…` : `Upload a ${noun}…`}
          </Button>
        )}
      </div>
    </section>
  );
}

function SeedRoundCard({
  event,
  lateSeeds,
  zone,
  closeRequest,
  closeInNextStep,
  onOpenSeedRound,
  onCloseSeedRound,
  onReopenSeedRound,
  onExtendSeedDeadline,
  onOpenSettings,
}: {
  event: MissionControl["event"] & EventSummary;
  lateSeeds: MissionControl["lateSeeds"];
  zone?: string;
  /** The next step asks the card to confirm the close. */
  closeRequest: number;
  closeInNextStep: boolean;
  onOpenSeedRound: (deadlineAt: number, channelId: string | null) => Promise<void>;
  onCloseSeedRound: () => Promise<void>;
  onReopenSeedRound: (deadlineAt: number) => Promise<void>;
  onExtendSeedDeadline: (deadlineAt: number) => Promise<void>;
  /** R4 M2: with too few seeds, the way out is to delete the event. */
  onOpenSettings: () => void;
}) {
  const track = useTrackName();
  // `null` means the field shows the default, which is computed at render and
  // can never be in the past. A stored deadline that passed starts the
  // field at the default too (R3 #1: reopen needs a future time).
  const [deadline, setDeadline] = useState<string | null>(() =>
    event.seedDeadlineAt !== null && event.seedDeadlineAt > nowSecs()
      ? formatZonedField(event.seedDeadlineAt, zone)
      : null,
  );
  const [replacingDeadline, setReplacingDeadline] = useState(false);
  const [busy, setBusy] = useState(false);
  const [extending, setExtending] = useState(false);
  const [confirmClose, setConfirmClose] = useState(false);
  // The design matrix opens the reopen confirmation with one query (D-124).
  const [confirmReopen, setConfirmReopen] = useState(
    () =>
      new URLSearchParams(window.location.search).get("dialog") === "reopen" &&
      event.stage === "Schedule review" &&
      event.mode !== "Queue",
  );
  const [problem] = useState<HostProblem | null>(() =>
    new URLSearchParams(window.location.search).get("seedError") === "1"
      ? {
          code: "MSW-PACK-001",
          message: "The file is 24 MB and the limit is 20 MB, so choose a smaller one.",
          detail: null,
        }
      : null,
  );
  const [deadlineError, setDeadlineError] = useState<string | null>(null);
  // D-115: a queue event names the joining deadline, not a seed deadline.
  const deadlineName = deadlineNoun(event);
  // The field says it is invalid only after the host changes it.
  const [deadlineTouched, setDeadlineTouched] = useState(false);
  const effectiveDeadline =
    deadline ?? formatZonedField(nextSeedDeadline(event.roundWindowHours), zone);
  const seedDeadlineAt = zonedEpoch(effectiveDeadline, zone);
  const seedDeadlineValid =
    Number.isFinite(seedDeadlineAt) &&
    seedDeadlineAt > nowSecs() + 60 &&
    seedDeadlineAt <= nowSecs() + 365 * 86_400;
  // Extending never shortens the deadline, and a DMs-everyone notice for an
  // unchanged time is noise.
  const extendMovesDeadline =
    seedDeadlineValid && (event.seedDeadlineAt === null || seedDeadlineAt > event.seedDeadlineAt);
  const shownDeadlineError =
    deadlineError ??
    (deadlineTouched && !seedDeadlineValid
      ? `Choose a ${deadlineName} from now up to 1 year ahead.`
      : null);
  // A stored deadline that already passed is not a live choice: it is history.
  // One action replaces it with a future default. D-126: a paused deadline
  // has not passed; the clock waits.
  const pausedAtRender = event.stage === "Paused";
  const storedDeadlinePassed =
    !pausedAtRender && event.seedDeadlineAt !== null && event.seedDeadlineAt <= nowSecs();
  // R3 #1: in Schedule review the card exists to reopen, so the field shows.
  const reviewing = event.stage === "Schedule review";
  const showDeadlineField =
    event.seedRoundOpen || !storedDeadlinePassed || replacingDeadline || reviewing;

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

  // The next step asks; the card owns the close dialog.
  useEffect(() => {
    if (closeRequest > 0) {
      // Opening a dialog from a prop is an effect, not a render decision.
      window.requestAnimationFrame(() => setConfirmClose(true));
    }
  }, [closeRequest]);

  function focusTitle() {
    document.getElementById("seed-round-title")?.focus();
  }
  async function openRound() {
    const deadlineAt = zonedEpoch(effectiveDeadline, zone);
    if (!seedDeadlineValid) {
      setDeadlineError(`Choose a future ${deadlineName} within the next year.`);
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
      setDeadlineError(`Choose a date and a time for the ${deadlineName}.`);
      return;
    }
    if (!seedDeadlineValid) {
      setDeadlineError(`Choose a ${deadlineName} from now up to 1 year ahead.`);
      return;
    }
    if (!extendMovesDeadline) {
      setDeadlineError(`Choose a ${deadlineName} later than the current one.`);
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

  const make = packMake(event.hasPack);
  const noun = packNoun();
  const queueMode = event.mode === "Queue";
  // D-126: while paused the clock waits, so a deadline that the raw clock has
  // passed is not shown as expired.
  const paused = event.stage === "Paused";
  // The card reads its own phase: intake can close before the host does.
  const seedClosed = !paused && event.seedDeadlineAt !== null && event.seedDeadlineAt <= nowSecs();
  // People who joined but did not send a seed. They leave (D-117) when the
  // host closes Round 1 (or joining), so the close dialog names them.
  const missingSeeds = Math.max(0, event.participants - event.fillIns - event.seeded);
  // The chip reads the same state as the join card and the next step.
  const seedState = !event.seedRoundOpen
    ? "Not open"
    : paused
      ? "On hold"
      : seedClosed
        ? "Deadline passed"
        : allSeedsIn(event)
          ? "Every seed is in"
          : "Open";
  // Open and every-seed-in are resting states: neutral. Only a late seed
  // that waits for the host is worth a warning tone.
  const seedTone = !event.seedRoundOpen
    ? "muted"
    : seedClosed || lateSeeds.length > 0
      ? "warn"
      : "muted";
  const lateSeedNames = track.mask(
    lateSeeds
      .slice(0, 3)
      .map((seed) => seed.displayName)
      .join(", ") + (lateSeeds.length > 3 ? ` and ${lateSeeds.length - 3} more` : ""),
  );
  const reopen = async () => {
    setBusy(true);
    try {
      await onReopenSeedRound(seedDeadlineAt);
      setConfirmReopen(false);
      focusTitle();
    } finally {
      setBusy(false);
    }
  };
  const length = lengthSummary(
    event.seeded,
    event.exchangeCap,
    event.mode,
    {
      exchangeRounds: event.exchangeRounds,
      totalRounds: event.totalRounds,
    },
    event.handoffPolicy === "Flexible",
  );

  return (
    <section className="card seed-round-card" aria-labelledby="seed-round-title">
      <div className="card__header">
        <div>
          <h2 id="seed-round-title" tabIndex={-1}>
            {reviewing
              ? queueMode
                ? "Joining is closed"
                : "Round 1 is closed"
              : queueMode
                ? "Joining"
                : "Round 1 · joining"}
          </h2>
          {reviewing ? (
            <p className="card__subtitle">
              {queueMode
                ? "Reopen joining to take more first tracks before the queue starts."
                : "Reopen Round 1 to take more first tracks before the schedule starts. Reopening sets the draft schedule aside."}{" "}
              People who left need you to restore them.
            </p>
          ) : (
            <p className="card__subtitle">
              {/* R1 #5: the first use of a term links its definition. */}
              {queueMode
                ? "Each person sends one first track"
                : "Each person makes one track as their"}{" "}
              <Term term="seed">seed</Term>
              {make}.{" "}
              {queueMode
                ? "After you close joining, you start the queue."
                : `${passOnLine(event.totalRounds)} A person without a first track leaves the event when you close Round 1 and gets one message.`}
            </p>
          )}
        </div>
        {reviewing ? null : <StatusChip tone={seedTone}>{seedState}</StatusChip>}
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
          {showDeadlineField ? (
            <>
              <div className="seed-round-row seed-round-row--field">
                <Field
                  label={reviewing ? `New ${deadlineName}` : capital(deadlineName)}
                  htmlFor="seed-deadline"
                  helpId="seed-deadline-help"
                  help={
                    reviewing
                      ? `Used only if you reopen ${queueMode ? "joining" : "Round 1"}. ${
                          queueMode ? "Joining" : "Round 1"
                        } takes first tracks again until this time. A late seed waits for you to accept it.`
                      : `${queueMode ? "Joining" : "Round 1"} uses your ${queueMode ? "edit window" : "round window"} of ${countOf(event.roundWindowHours, "hour")}. You can move it. A late seed waits for you to accept it.`
                  }
                >
                  <ZonedDateTimeInput
                    id="seed-deadline"
                    fieldId="seed-deadline"
                    zone={zone}
                    describedBy={
                      shownDeadlineError
                        ? "seed-deadline-help seed-deadline-error"
                        : "seed-deadline-help"
                    }
                    invalid={Boolean(shownDeadlineError)}
                    value={effectiveDeadline}
                    adjustHours={[1, 6, 12]}
                    onChange={(value) => {
                      setDeadlineTouched(true);
                      setDeadline(value);
                    }}
                  />
                </Field>
                {event.stage === "Schedule review" ? (
                  <Button
                    variant="secondary"
                    icon="play"
                    onClick={() => {
                      if (queueMode) {
                        void reopen();
                      } else {
                        setConfirmReopen(true);
                      }
                    }}
                    disabled={busy || !seedDeadlineValid}
                  >
                    {queueMode ? "Reopen joining" : "Reopen Round 1"}
                  </Button>
                ) : (
                  <Button
                    id="open-seed-round"
                    actionId="open-seed-round"
                    variant="primary"
                    icon="play"
                    onClick={openRound}
                    disabled={busy || !seedDeadlineValid}
                  >
                    {queueMode ? "Open joining" : "Open Round 1"}
                  </Button>
                )}
              </div>
              {shownDeadlineError ? (
                <p className="field-help field-help--danger" id="seed-deadline-error" role="alert">
                  {shownDeadlineError}
                </p>
              ) : null}
            </>
          ) : (
            <div className="seed-round-row seed-round-row--field">
              <div>
                <strong>{capital(deadlineName)} passed</strong>
                <p className="field-help">
                  {formatStamp(event.seedDeadlineAt!, zone)}. Late seeds wait for your review.
                </p>
              </div>
              <Button
                variant="primary"
                actionId="choose-new-deadline"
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
              The late {lateSeeds.length === 1 ? "seed" : "seeds"} from {lateSeedNames}{" "}
              {lateSeeds.length === 1 ? "is" : "are"} waiting below. Decide{" "}
              {lateSeeds.length === 1 ? "it" : "them"} before you {closeVerb(event)}.
            </p>
          ) : null}
          {extending ? (
            <div className="seed-round-row">
              <Field
                label={`New ${deadlineName}`}
                htmlFor="seed-deadline-move"
                helpId="seed-deadline-move-help"
                help="The new deadline applies to late seeds and the end of joining."
              >
                <ZonedDateTimeInput
                  id="seed-deadline-move"
                  fieldId="seed-deadline-move"
                  zone={zone}
                  invalid={!seedDeadlineValid}
                  describedBy={
                    seedDeadlineValid
                      ? "seed-deadline-move-help"
                      : "seed-deadline-move-help seed-deadline-move-error"
                  }
                  value={effectiveDeadline}
                  onChange={setDeadline}
                  adjustHours={[1, 6, 12]}
                />
                {!seedDeadlineValid ? (
                  <p
                    className="field-help field-help--danger"
                    id="seed-deadline-move-error"
                    role="alert"
                  >
                    Choose a {deadlineName} from now up to 1 year ahead.
                  </p>
                ) : null}
              </Field>
              <div className="header-actions">
                <Button variant="quiet" onClick={() => setExtending(false)}>
                  Keep the deadline
                </Button>
                <Button
                  variant="primary"
                  actionId="extend-seed-deadline"
                  onClick={extend}
                  disabled={busy || !extendMovesDeadline}
                >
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
                  // Only a reason that is on the page: the old ids lived in
                  // Setup, so the button was disabled with no explanation
                  // (cold-start review, cycle 5). R3 #15: the two-seed
                  // minimum is a reason too.
                  describedBy={
                    [
                      lateSeeds.length > 0 ? "late-seed-help" : null,
                      event.seeded < 2 ? "seed-minimum-help" : null,
                    ]
                      .filter(Boolean)
                      .join(" ") || undefined
                  }
                >
                  {closeLabel(event)}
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
          {/* D-122: one verb for the roster, "close". */}
          <p className="field-help">
            {queueMode
              ? `Close joining stops new ${seedClosed ? "" : "seeds and new "}people. Then start the queue.`
              : `Close Round 1 ${seedClosed ? "" : "stops new seeds and "}also closes joining: new people cannot join after this. Then build the schedule.`}
          </p>
          {event.seeded < 2 ? (
            <p className="field-help" id="seed-minimum-help">
              You need at least two seeds before you can {closeVerb(event)}. To start over, delete
              the event.{" "}
              <Button variant="quiet" onClick={onOpenSettings}>
                Delete the event in Settings
              </Button>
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
          {/* The page header states the deadline once. */}
          <dl className="review-grid">
            <div>
              <dt>Seeds in</dt>
              <dd aria-live="polite">
                {event.seeded} of {Math.max(0, event.participants - event.fillIns)} participants.
                You need at least 2.
              </dd>
            </div>
            <div>
              <dt>Starter pack</dt>
              <dd>{event.packId ? `The ${noun} is uploaded` : "No starter pack"}</dd>
            </div>
          </dl>
        </>
      )}

      {confirmReopen ? (
        <Dialog
          title="Reopen Round 1?"
          onClose={() => setConfirmReopen(false)}
          footer={
            <>
              <Button variant="quiet" onClick={() => setConfirmReopen(false)}>
                Keep the schedule
              </Button>
              <Button
                variant="primary"
                actionId="reopen-seed-round"
                icon="play"
                onClick={() => void reopen()}
                disabled={busy}
              >
                Reopen Round 1
              </Button>
            </>
          }
        >
          <p>
            The draft schedule is set aside, and your manual changes go with it. Round 1 takes first
            tracks again until {formatStamp(seedDeadlineAt, zone)}. People who left need you to
            restore them.
          </p>
        </Dialog>
      ) : null}

      {confirmClose ? (
        <Dialog
          title={`${closeLabel(event)}?`}
          onClose={() => setConfirmClose(false)}
          footer={
            <>
              <Button variant="quiet" onClick={() => setConfirmClose(false)}>
                Keep it open
              </Button>
              <Button
                variant="primary"
                actionId="lock-roster"
                icon="lock"
                onClick={closeRound}
                disabled={busy}
              >
                {closeLabel(event)}
              </Button>
            </>
          }
        >
          <p>
            {queueMode
              ? "New seeds stop and joining closes."
              : "New seeds stop. This also closes joining."}{" "}
            {event.seeded} of {Math.max(0, event.participants - event.fillIns)} people seeded a
            track. New people cannot join after this.
            {missingSeeds > 0
              ? ` ${missingSeeds === 1 ? "One person without a first track leaves the event and gets one message." : `${missingSeeds} people without a first track leave the event and get one message.`}`
              : ""}{" "}
            {queueMode
              ? "You can reopen joining before the queue starts."
              : "You can reopen Round 1 before the schedule starts."}{" "}
            People who left need you to restore them.
          </p>
        </Dialog>
      ) : null}
    </section>
  );
}
