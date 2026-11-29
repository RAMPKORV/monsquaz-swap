import { useEffect, useState } from "react";
import type { CSSProperties } from "react";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import type { Decision, FillInCandidate, MissionControl, PackInfo } from "../types";
import {
  Button,
  Dialog,
  EmptyState,
  Field,
  Meter,
  PageHeader,
  Skeleton,
  StatusPill,
} from "../components";
import { Icon } from "../icons";
import { JoinInstructions } from "./JoinInstructions";

function stageTone(stage: string) {
  if (stage === "Active") return "ok" as const;
  if (stage === "Paused") return "warn" as const;
  if (stage === "Reveal") return "info" as const;
  return "muted" as const;
}

function claimsLabel(count: number) {
  const shown = Math.min(count, 40);
  return shown === 1 ? "1 claim" : `${shown} claims`;
}

function editorsLabel(count: number) {
  return count === 1 ? "1 editor" : `${count} editors`;
}

function lateSeedFix(reasonCode: string | null) {
  if (reasonCode === "not_active") {
    return "Start the event, then accept this seed.";
  }
  if (reasonCode === "late_seeds_off") {
    return "Turn on late seeds in Basics, then accept this seed.";
  }
  if (reasonCode === "no_participants") {
    return "Invite another participant, then accept this seed.";
  }
  if (reasonCode === "already_seeded") {
    return "Decline this seed. The person already has a seed.";
  }
  if (reasonCode === "signup_closed") {
    return "Decline this seed. Round 1 is closed, so the seed cannot join.";
  }
  if (reasonCode === "capacity_full") {
    return "Raise the claim cap in Basics, or decline this seed.";
  }
  return "Decline this seed.";
}

function LateSeedDecision({
  seed,
  anchor,
  asyncMode,
  stage,
  departedPairs = 0,
  onDecide,
  onDecline,
}: {
  seed: MissionControl["lateSeeds"][number];
  anchor: string;
  asyncMode: boolean;
  stage: string;
  departedPairs?: number;
  onDecide: (id: string, accept: boolean, displayName: string) => Promise<void>;
  onDecline: (seed: MissionControl["lateSeeds"][number]) => void;
}) {
  const feasible = seed.feasibility;
  const allowed = feasible === null || feasible.allowed;
  const reasonId = `${anchor}-${seed.id}-reason`;
  const acceptLabel = `Accept late seed ${seed.trackCode} from ${seed.displayName}`;
  const declineLabel = `Decline late seed ${seed.trackCode} from ${seed.displayName}`;

  return (
    <div
      className={`warning warning--${allowed ? "warn" : "danger"}`}
      key={seed.id}
    >
      <Icon name={allowed ? "clock" : "alert"} size={18} />
      <div>
        <h3
          id={`${anchor}-${seed.id}-title`}
          tabIndex={-1}
        >
          {seed.displayName} sent a late seed for {seed.trackCode}
        </h3>
        {feasible === null ? null : allowed ? (
          <dl className="late-seed-facts">
            <div>
              <dt>Adds</dt>
              <dd>
                {feasible.addedTracks} track and {feasible.addedParticipants}{" "}
                person
              </dd>
            </div>
            {asyncMode ? (
              <>
                <div>
                  <dt>Claim cap</dt>
                  <dd>{claimsLabel(feasible.lateJoinerQuota)}</dd>
                </div>
                {feasible.trackMinEditors > 0 ? (
                  <div>
                    <dt>Minimum editors</dt>
                    <dd>{editorsLabel(feasible.trackMinEditors)}</dd>
                  </div>
                ) : null}
                <div>
                  <dt>Pairs</dt>
                  <dd>
                    Exposed {feasible.exposedPairs} of{" "}
                    {feasible.possiblePairs - feasible.extraPairs} now;{" "}
                    {feasible.possiblePairs} possible after
                  </dd>
                </div>
              </>
            ) : (
              <div>
                <dt>Effect</dt>
                <dd>
                  The seed joins the roster for Round 1. You can replace it
                  until you close Round 1.
                </dd>
              </div>
            )}
          </dl>
        ) : (
          <>
            <p>
              {seed.displayName} cannot join:{" "}
              {(feasible.reason ?? "the host review refused it").replace(
                /\.$/,
                "",
              )}
              .
            </p>
            {asyncMode && feasible.trackMinEditors > 0 ? (
              <p className="field-help">
                The late track needs {editorsLabel(feasible.trackMinEditors)}.
              </p>
            ) : null}
            <p className="field-help" id={reasonId}>
              {lateSeedFix(feasible.reasonCode)}
            </p>
            <p className="field-help">
              {stage === "Active" || stage === "Reveal"
                ? "A pending seed blocks the reveal."
                : "A pending seed blocks the roster lock and the reveal."}
            </p>
          </>
        )}
        {allowed && departedPairs > 0 ? (
          <p className="field-help">
            {departedPairs} more{" "}
            {departedPairs === 1 ? "pair" : "pairs"} excluded (people left).
          </p>
        ) : null}
        <div className="seed-round-actions">
          <Button
            variant={allowed ? "primary" : "secondary"}
            id={`${anchor}-${seed.id}-accept`}
            className="late-seed-accept"
            ariaLabel={acceptLabel}
            ariaDisabled={!allowed}
            describedBy={allowed ? undefined : reasonId}
            onClick={() => void onDecide(seed.id, true, seed.displayName)}
          >
            {acceptLabel}
          </Button>
          <Button
            variant={allowed ? "quiet" : "primary"}
            id={`${anchor}-${seed.id}-decline`}
            ariaLabel={declineLabel}
            className="late-seed-action"
            onClick={() => onDecline(seed)}
          >
            {declineLabel}
          </Button>
        </div>
      </div>
    </div>
  );
}

export function MissionControlView({
  data,
  timezone,
  onAction,
  onDecision,
  onNavigate,
  onUploadPack,
  onOpenSeedRound,
  onCloseSeedRound,
  onExtendSeedDeadline,
  onDecideLateSeed,
  onMoveRoundDeadline,
  onLoadFillInCandidates,
  onAssignFillIn,
  onStartFillInList,
}: {
  data: MissionControl;
  timezone?: string;
  onAction: (label: string) => void;
  onDecision: (decision: Decision, action: string) => void;
  onNavigate: (view: "audit" | "settings") => void;
  onUploadPack: (path: string) => Promise<PackInfo>;
  onOpenSeedRound: (deadlineAt: number, channelId: string | null) => Promise<void>;
  onCloseSeedRound: () => Promise<void>;
  onExtendSeedDeadline: (deadlineAt: number) => Promise<void>;
  onDecideLateSeed: (id: string, accept: boolean, displayName: string) => Promise<void>;
  onMoveRoundDeadline: (
    roundNo: number,
    deadlineAt: number,
    reason: string,
  ) => Promise<void>;
  onLoadFillInCandidates: (
    trackCode: string,
    roundNo: number,
  ) => Promise<FillInCandidate[]>;
  onAssignFillIn: (
    trackCode: string,
    roundNo: number,
    participantId: string,
    dueAt?: number,
  ) => Promise<void>;
  onStartFillInList?: (
    trackCode: string,
    roundNo: number,
    participantIds: string[],
  ) => Promise<void>;
}) {
  const initialDialog = new URLSearchParams(window.location.search).get("dialog");
  const [confirmReveal, setConfirmReveal] = useState(initialDialog === "reveal");
  const [confirmLock, setConfirmLock] = useState(initialDialog === "lock");
  const [confirmDecline, setConfirmDecline] = useState<
    MissionControl["lateSeeds"][number] | null
  >(null);
  const [moveDeadline, setMoveDeadline] = useState<string | null>(null);
  const [moveReason, setMoveReason] = useState("");
  const [fillInOpen, setFillInOpen] = useState(
    () => new URLSearchParams(window.location.search).get("dialog") === "fillin",
  );
  const [fillInTrack, setFillInTrack] = useState("");
  const [fillInRound, setFillInRound] = useState("2");
  const [fillInCandidates, setFillInCandidates] = useState<FillInCandidate[]>(
    [],
  );
  const [fillInChoice, setFillInChoice] = useState("");
  const [fillInDue, setFillInDue] = useState("");
  const [fillInList, setFillInList] = useState<string[]>(() =>
    new URLSearchParams(window.location.search).get("fillinlist") === "1"
      ? ["user-08", "user-04"]
      : [],
  );
  const [selectedDecision, setSelectedDecision] = useState<Decision | null>(
    initialDialog === "decision" ? (data.decisions[0] ?? null) : null,
  );
  const [confirmMiss, setConfirmMiss] = useState(
    initialDialog === "decision" &&
      new URLSearchParams(window.location.search).get("confirm") === "missed",
  );
  useEffect(() => {
    if (new URLSearchParams(window.location.search).get("fillinlist") !== "1") {
      return;
    }
    onLoadFillInCandidates("S7F3A", 2)
      .then(setFillInCandidates)
      .catch(() => undefined);
    // The URL parameter is fixed for the life of this screen.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  useEffect(() => {
    const params = new URLSearchParams(window.location.search);
    const scrollSeed = params.get("scroll") === "late-seed";
    const focusAccept = params.get("focus") === "late-seed-accept";
    if (!scrollSeed && !focusAccept) {
      return;
    }
    const timer = window.setTimeout(() => {
      if (focusAccept) {
        document.querySelector<HTMLElement>(".late-seed-accept")?.focus();
        return;
      }
      document
        .querySelector<HTMLElement>(".late-seed-action")
        ?.scrollIntoView?.({ block: "center" });
    }, 100);
    return () => window.clearTimeout(timer);
  }, []);
  if (data.firstRun || !data.event) {
    return <FirstRun onAction={onAction} />;
  }

  const event = data.event;
  const lateSeedsPending = data.lateSeeds.length > 0;
  const waitingCount = data.decisions.length + data.lateSeeds.length;
  const revealBlocked =
    data.nextAction?.actionLabel === "Reveal event" && lateSeedsPending;
  const botTone =
    data.bot.status === "Online"
      ? "ok"
      : data.bot.status === "Connecting" || data.bot.status === "Reconnecting"
        ? "warn"
        : data.bot.status === "Offline"
          ? "danger"
          : "muted";

  return (
    <div className="view">
      <PageHeader
        title={event.name}
        description={`${
          event.mode === "Classic" ? "Classic relay" : "Async queue"
        }, host view.`}
        actions={
          <div className="header-actions">
            <StatusPill tone={stageTone(event.stage)}>
              {event.stage}
            </StatusPill>
            <StatusPill tone={botTone}>{data.bot.status}</StatusPill>
          </div>
        }
      />

      {data.bot.status === "Offline" ? (
        <div className="banner banner--danger" role="status">
          <Icon name="alert" size={20} />
          <div>
            <strong>Bot offline.</strong> Offers, reminders, and receipts wait in
            the local queue. A file sent while the bot is offline is not
            guaranteed to arrive. Ask people to send it again after the bot
            reconnects.
          </div>
        </div>
      ) : data.bot.status === "Connecting" || data.bot.status === "Reconnecting" ? (
        <div className="banner banner--warn" role="status">
          <Icon name="clock" size={20} />
          <div>
            <strong>
              {data.bot.status === "Connecting"
                ? "Bot connecting."
                : "Bot reconnecting."}
            </strong>{" "}
            {data.bot.detail} Offers, reminders, and receipts wait in the local
            queue. A file sent now may need a resend.
          </div>
        </div>
      ) : null}

      <p
        className={`privacy-line${
          event.openSchedule ? " privacy-line--warn" : ""
        }`}
      >
        <Icon name={event.openSchedule ? "eye-off" : "shield"} size={16} />
        {event.openSchedule
          ? "Open schedule is on. Everyone can see the matrix, owners, names, titles, and comments. The event has no anonymity."
          : "Participants are anonymous to each other until the reveal. You can see the mapping."}
      </p>

      {event.stage === "Setup" || event.stage === "Join phase" ? (
        <SeedRoundCard
          event={event}
          lateSeeds={data.lateSeeds}
          timezone={timezone}
          onUploadPack={onUploadPack}
          onOpenSeedRound={onOpenSeedRound}
          onCloseSeedRound={onCloseSeedRound}
          onExtendSeedDeadline={onExtendSeedDeadline}
          onDecideLateSeed={onDecideLateSeed}
          onDeclineLateSeed={setConfirmDecline}
        />
      ) : null}

      {event.stage === "Join phase" ? (
        <JoinInstructions
          formats={data.join.formats}
          maxMib={data.join.maxFileMib}
          exampleTimezone={timezone}
          openSchedule={event.openSchedule}
          showOpenBanner={false}
          exchangeRounds={event.exchangeRounds}
          handoffPolicy={event.handoffPolicy}
          mode={event.mode}
          packType={event.packType}
          packAvailable={event.packId !== null}
        />
      ) : null}

      {data.nextAction &&
      event.stage !== "Setup" &&
      (!data.asyncOverview || event.stage === "Join phase") ? (
        <section
          className={`next-action next-action--${data.nextAction.tone}`}
          aria-labelledby="next-action-title"
        >
          <div className="next-action__copy">
            <h2 id="next-action-title">{data.nextAction.title}</h2>
            <p>{data.nextAction.detail}</p>
            {revealBlocked ? (
              <p className="field-help" id="reveal-late-seed-reason">
                {event.mode === "Async"
                ? "Accept or decline the late seed in the queue above. A pending seed blocks the reveal."
                : "Accept or decline the late seed in Late seeds. A pending seed blocks the reveal."}
              </p>
            ) : null}
          </div>
          <div className="next-action__actions">
            <Button
              variant={
                data.nextAction?.actionLabel.startsWith("Decide ")
                  ? "secondary"
                  : "primary"
              }
              icon="arrow-right"
              ariaDisabled={revealBlocked}
              describedBy={revealBlocked ? "reveal-late-seed-reason" : undefined}
              onClick={() => {
                if (data.nextAction?.actionLabel.startsWith("Decide ")) {
                  const target =
                    document.getElementById("late-seeds-title") ??
                    document.getElementById("seed-round-title") ??
                    document.getElementById("async-overview-title");
                  target?.focus();
                  target?.scrollIntoView?.({ block: "center" });
                  return;
                }
                if (data.nextAction?.actionLabel === "Reveal event") {
                  setConfirmReveal(true);
                  return;
                }
                if (data.nextAction?.actionLabel === "Lock roster") {
                  setConfirmLock(true);
                  return;
                }
                onAction(data.nextAction?.actionLabel ?? "");
              }}
            >
              {data.nextAction.actionLabel}
            </Button>
            {data.nextAction.secondaryLabel &&
            !/^pause/i.test(data.nextAction.secondaryLabel) ? (
              <Button
                variant="quiet"
                icon={
                  /^pause/i.test(data.nextAction.secondaryLabel)
                    ? "pause"
                    : "arrow-right"
                }
                onClick={() => onAction(data.nextAction?.secondaryLabel ?? "")}
              >
                {data.nextAction.secondaryLabel}
              </Button>
            ) : null}
          </div>
        </section>
      ) : null}

      {!data.asyncOverview &&
      data.lateSeeds.length > 0 &&
      event.stage !== "Setup" &&
      event.stage !== "Join phase" ? (
        <section className="card" aria-labelledby="late-seeds-title">
          <div className="card__header">
            <div>
              <h2 id="late-seeds-title" tabIndex={-1}>
                Late seeds
              </h2>
              <p className="card__subtitle">
                A pending seed blocks the reveal. Accept or decline it first.
              </p>
            </div>
            <StatusPill tone="warn">
              {data.lateSeeds.length} pending
            </StatusPill>
          </div>
          <p className="visually-hidden" role="status" aria-live="polite">
            {data.lateSeeds.length === 1
              ? "1 late seed needs a decision."
              : `${data.lateSeeds.length} late seeds need a decision.`}
          </p>
          <div className="warnings">
            {data.lateSeeds.map((seed) => (
              <LateSeedDecision
                key={seed.id}
                seed={seed}
                anchor="late-standing"
                asyncMode={event.mode === "Async"}
                stage={event.stage}
                onDecide={onDecideLateSeed}
                onDecline={setConfirmDecline}
              />
            ))}
          </div>
        </section>
      ) : null}

      <div className="mission-grid">
        <div className="mission-main">
          {data.asyncOverview ? (
            <section className="card" aria-labelledby="async-overview-title">
              <div className="card__header">
                <div>
                  <h2 id="async-overview-title" tabIndex={-1}>Async queue</h2>
                  <p className="card__subtitle">
                    One global queue. People claim when they are ready. No
                    rounds and no group labels.
                  </p>
                </div>
                <StatusPill tone="info">Claim-first</StatusPill>
              </div>
              {data.lateSeeds.length > 0 ? (
                <>
                  <p className="visually-hidden" role="status" aria-live="polite">
                    {data.lateSeeds.length === 1
                      ? "1 late seed needs a decision."
                      : `${data.lateSeeds.length} late seeds need a decision.`}
                  </p>
                  <div className="warnings">
                    {data.lateSeeds.map((seed) => (
                      <LateSeedDecision
                        key={seed.id}
                        seed={seed}
                        anchor="late-async"
                        asyncMode
                        stage={event.stage}
                        departedPairs={data.asyncOverview?.departedPairs ?? 0}
                        onDecide={onDecideLateSeed}
                        onDecline={setConfirmDecline}
                      />
                    ))}
                  </div>
                </>
              ) : null}
              {event.stage === "Schedule review" ? (
                <div className="seed-round-actions">
                  <p className="field-help">
                    The roster is locked. Starting freezes the claim and edit
                    windows and opens the first release wave.
                  </p>
                  <Button
                    variant="primary"
                    icon="play"
                    onClick={() => onAction("Start async queue")}
                  >
                    Start async queue
                  </Button>
                </div>
              ) : null}
              <dl className="review-grid review-grid--three">
                <div>
                  <dt>Seed tracks</dt>
                  <dd>
                    {data.asyncOverview.tracks} of{" "}
                    {data.asyncOverview.expectedSongs ??
                      data.asyncOverview.tracks}
                  </dd>
                </div>
                <div>
                  <dt>Claims</dt>
                  <dd>
                    {data.asyncOverview.claimedHandoffs} of{" "}
                    {data.asyncOverview.targetHandoffs} (
                    {Math.round(
                      (data.asyncOverview.claimedHandoffs /
                        Math.max(1, data.asyncOverview.targetHandoffs)) *
                        100,
                    )}
                    %).{" "}
                    {Math.max(
                      0,
                      data.asyncOverview.targetHandoffs -
                        data.asyncOverview.claimedHandoffs,
                    )}{" "}
                    remain.{" "}
                    {Number.isInteger(
                      data.asyncOverview.targetHandoffs /
                        Math.max(1, data.asyncOverview.tracks),
                    )
                      ? data.asyncOverview.targetHandoffs /
                        Math.max(1, data.asyncOverview.tracks)
                      : (
                          data.asyncOverview.targetHandoffs /
                          Math.max(1, data.asyncOverview.tracks)
                        ).toFixed(1)}{" "}
                    editors per track.
                  </dd>
                </div>
                <div>
                  <dt>Pairs</dt>
                  <dd>
                    {data.asyncOverview.exposedPairs} of{" "}
                    {data.asyncOverview.possiblePairs} possible
                    {data.asyncOverview.departedPairs > 0 ? (
                      <span className="card__meta">
                        {" "}
                        · {data.asyncOverview.departedPairs} with people who
                        left
                      </span>
                    ) : null}
                  </dd>
                </div>
              </dl>
              <p className="visually-hidden" aria-live="polite">
                {data.asyncOverview.claimedHandoffs} of{" "}
                {data.asyncOverview.targetHandoffs} claims.{" "}
                {data.asyncOverview.gapCount}{" "}
                {data.asyncOverview.gapCount === 1 ? "pair" : "pairs"} not
                exposed yet.
              </p>
              <div className="seed-round-row">
                <p className="field-help" id="async-next-wave">
                  Next offers ·{" "}
                  {formatDeadline(data.asyncOverview.nextReleaseAt, timezone)}
                  {timezone ? ` (${timezone})` : ""}
                </p>
                {event.stage === "Active" ? (
                  <Button
                    variant={data.lateSeeds.length > 0 ? "secondary" : "primary"}
                    icon="refresh"
                    describedBy="async-next-wave"
                    onClick={() => onAction("Dispatch async wave")}
                  >
                    Send offers now
                  </Button>
                ) : null}
              </div>
              <div className="async-gap-summary">
                <h3 id="async-gaps-title">
                  {data.asyncOverview.gapCount}{" "}
                  {data.asyncOverview.gapCount === 1 ? "pair" : "pairs"} not
                  exposed yet
                </h3>
                {data.asyncOverview.paused > 0 ? (
                  <p className="field-help">
                    {data.asyncOverview.paused}{" "}
                    {data.asyncOverview.paused === 1
                      ? "paused participant gets"
                      : "paused participants get"}{" "}
                    no offers until they use /swap resume, or you resume them on
                    Participants.
                  </p>
                ) : null}
                <ul
                  className="seed-band__list"
                  role="list"
                  aria-labelledby="async-gaps-title"
                >
                  {data.asyncOverview.gapReasons.map((gap) => (
                    <li key={gap.reason}>
                      <span>
                        {gap.reason.charAt(0).toUpperCase() + gap.reason.slice(1)}:
                      </span>
                      <code>{gap.count}</code>
                    </li>
                  ))}
                </ul>
                {data.asyncOverview.gaps.length > 0 ? (
                  <details>
                    <summary>
                      Show {Math.min(20, data.asyncOverview.gaps.length)} of{" "}
                      {data.asyncOverview.gapCount} pairs
                    </summary>
                    <ul
                      className="seed-band__list"
                      role="list"
                      aria-label="Gap pairs"
                    >
                      {data.asyncOverview.gaps.slice(0, 20).map((gap) => (
                        <li key={`${gap.trackCode}-${gap.participantId}`}>
                          <code>{gap.trackCode}</code>
                          <span>{gap.participantName}</span>
                          <small>{gap.reason}</small>
                        </li>
                      ))}
                    </ul>
                  </details>
                ) : null}
              </div>
            </section>
          ) : null}
          {!data.asyncOverview ? (
          <section className="card" aria-labelledby="round-progress-title">
            <div className="card__header">
              <div>
                <h2 id="round-progress-title">Round progress</h2>
                <p className="card__subtitle">
                  {event.round === 0
                    ? "The seed round is not open."
                    : event.seedRoundOpen
                      ? event.packType === "none" ||
                        (event.packId === null && !event.packRequired)
                        ? "Round 1 is the seed round. Each person makes one track."
                        : "Round 1 is the seed round. Each person makes one track from the host pack."
                      : `${event.rounds - event.round} rounds remain after this one.`}
                </p>
              </div>
              <div className="header-actions">
                <span className="card__meta">
                  {event.round === 0
                    ? "Not started"
                    : event.seedRoundOpen
                      ? `Seed round · R1 of ${event.rounds}`
                      : `Round ${event.round} of ${event.rounds}`}
                </span>
                {event.stage === "Active" && event.round >= 2 ? (
                  <>
                    <Button
                      variant="quiet"
                      icon="clock"
                      onClick={() => {
                        const next = new Date(Date.now() + 24 * 60 * 60 * 1000);
                        const offset = next.getTimezoneOffset() * 60_000;
                        setMoveDeadline(
                          new Date(next.getTime() - offset)
                            .toISOString()
                            .slice(0, 16),
                        );
                      }}
                    >
                      Move deadline
                    </Button>
                    <Button
                      variant="quiet"
                      icon="shuffle"
                      onClick={() => setFillInOpen(true)}
                    >
                      Fill-in
                    </Button>
                  </>
                ) : null}
              </div>
            </div>
            <Meter
              value={event.round}
              max={event.rounds}
              label="Classic round progress"
            />
            <ol
              className="timeline"
              style={
                {
                  "--timeline-steps": Math.max(1, data.timeline.length),
                } as CSSProperties
              }
            >
              {data.timeline.map((step) => (
                <li
                  key={step.id}
                  className={`timeline__step timeline__step--${step.state}`}
                  aria-current={step.state === "current" ? "step" : undefined}
                >
                  <span className="timeline__dot" aria-hidden="true" />
                  <span className="timeline__label">
                    <span className="visually-hidden">
                      {step.state === "done"
                        ? "Done: "
                        : step.state === "current"
                          ? "Current: "
                          : "Next: "}
                    </span>
                    {step.label}
                  </span>
                  <span className="timeline__caption">{step.caption}</span>
                </li>
              ))}
            </ol>
          </section>
          ) : null}

          <section className="card" aria-labelledby="decisions-title">
            <div className="card__header">
              <div>
                <h2 id="decisions-title" tabIndex={-1}>
                  Decisions waiting
                </h2>
                <p className="card__subtitle">
                  Nothing moves until you choose. No silent auto-advance.
                </p>
              </div>
              <StatusPill tone={waitingCount > 0 ? "warn" : "ok"}>
                {waitingCount}{" "}
                {waitingCount === 1 ? "open decision" : "open decisions"}
              </StatusPill>
            </div>
            {waitingCount === 0 ? (
              <EmptyState
                icon="check"
                title="No decisions waiting"
                detail={
                  data.asyncOverview
                    ? "No host decisions. Waves and reminders run on their own."
                    : event.stage === "Active" &&
                        event.round > 0 &&
                        event.round >= event.rounds
                      ? "Every round is complete. Reveal when the stream ends."
                      : "The round is healthy. Reminders and deadlines run on their own."
                }
              />
            ) : data.decisions.length === 0 ? (
              <p className="field-help">
                {data.lateSeeds.length === 1
                  ? "1 late seed waits for a decision."
                  : `${data.lateSeeds.length} late seeds wait for a decision.`}{" "}
                Use the late-seed card above.
              </p>
            ) : (
              <>
                {data.lateSeeds.length > 0 ? (
                  <p className="field-help">
                    {data.lateSeeds.length === 1
                      ? "1 late seed also waits for a decision."
                      : `${data.lateSeeds.length} late seeds also wait for a decision.`}{" "}
                    Use the late-seed card above.
                  </p>
                ) : null}
                <ul className="decision-list">
                {data.decisions.map((decision) => (
                  <li className="decision" key={decision.id}>
                    <div
                      className={`decision__kind ${
                        decision.kind === "Schedule"
                          ? "decision__kind--info"
                          : ""
                      }`}
                    >
                      <Icon
                        name={decision.kind === "Schedule" ? "calendar" : "alert"}
                        size={16}
                      />
                      <span>{decision.kind}</span>
                    </div>
                    <div className="decision__copy">
                      <h3>{decision.title}</h3>
                      <p>{decision.detail}</p>
                    </div>
                    <div className="decision__side">
                      <span className="decision__due">{decision.due}</span>
                      {decision.kind === "Schedule" ? (
                        <Button
                          variant="secondary"
                          ariaLabel={`${decision.actionLabel}: ${decision.title}`}
                          onClick={() => onAction("Open schedule planner")}
                        >
                          {decision.actionLabel}
                        </Button>
                      ) : decision.kind === "Fill-in" ? (
                        <Button
                          variant="secondary"
                          ariaLabel={`${decision.actionLabel}: ${decision.title}`}
                          onClick={() => {
                            setFillInTrack(decision.trackCode ?? "");
                            setFillInRound(String(decision.roundNo ?? 2));
                            setFillInOpen(true);
                          }}
                        >
                          {decision.actionLabel}
                        </Button>
                      ) : decision.kind === "Deadline" ||
                        decision.kind === "Extension" ||
                        decision.kind === "Expiry" ? (
                        <Button
                          variant="secondary"
                          ariaLabel={`${decision.actionLabel}: ${decision.title}`}
                          onClick={() => {
                            setSelectedDecision(decision);
                            setConfirmMiss(false);
                          }}
                        >
                          {decision.actionLabel}
                        </Button>
                      ) : (
                        <StatusPill tone="muted">Soon</StatusPill>
                      )}
                    </div>
                  </li>
                ))}
                </ul>
              </>
            )}
          </section>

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
              {data.activity.map((entry) => (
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
        </div>

        <aside className="mission-aside" aria-label="Event health">
          <section className="card" aria-labelledby="bot-health-title">
            <div className="card__header">
              <h2 id="bot-health-title">Bot health</h2>
              <StatusPill tone={botTone}>{data.bot.status}</StatusPill>
            </div>
            <div className="bot-card">
              <Icon name="bot" size={18} className="bot-card__mark" />
              <div>
                <p className="bot-card__name">{data.bot.label}</p>
                <p className="bot-card__detail">{data.bot.detail}</p>
                {data.bot.lastSeen ? (
                  <p className="bot-card__seen">
                    Last check-in {data.bot.lastSeen}
                  </p>
                ) : null}
              </div>
            </div>
            {data.bot.status === "Online" ? (
              <Button
                variant="secondary"
                icon="settings"
                onClick={() => onAction("Connection settings")}
              >
                Connection settings
              </Button>
            ) : null}
          </section>

          <section className="card" aria-labelledby="event-facts-title">
            <div className="card__header">
              <h2 id="event-facts-title">Event facts</h2>
            </div>
            <dl className="facts">
              {data.facts.map((fact) => (
                <div className="facts__row" key={fact.label}>
                  <dt>{fact.label}</dt>
                  <dd>{fact.value}</dd>
                </div>
              ))}
            </dl>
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

      {selectedDecision ? (
        <Dialog
          key={confirmMiss ? "missed-confirm" : "decision-review"}
          title={
            confirmMiss ? "Mark the turn missed?" : selectedDecision.title
          }
          initialFocusId="decision-cancel"
          onClose={() => {
            setSelectedDecision(null);
            setConfirmMiss(false);
          }}
          footer={
            <>
              <Button
                id="decision-cancel"
                variant="secondary"
                onClick={() => {
                  if (confirmMiss) {
                    setConfirmMiss(false);
                  } else {
                    setSelectedDecision(null);
                  }
                }}
              >
                Cancel
              </Button>
              {confirmMiss ? (
                <Button
                  variant="danger"
                  onClick={() => {
                    onDecision(selectedDecision, "missed");
                    setSelectedDecision(null);
                    setConfirmMiss(false);
                  }}
                >
                  Mark turn missed
                </Button>
              ) : selectedDecision.kind === "Extension" ? (
                <>
                  <Button
                    variant="danger"
                    className="dialog__danger-action"
                    onClick={() => {
                      onDecision(selectedDecision, "refuse");
                      setSelectedDecision(null);
                    }}
                  >
                    Refuse
                  </Button>
                  <Button
                    variant="primary"
                    onClick={() => {
                      onDecision(selectedDecision, "approve");
                      setSelectedDecision(null);
                    }}
                  >
                    Approve
                  </Button>
                </>
              ) : selectedDecision.kind === "Expiry" ? (
                <>
                  <Button
                    variant="secondary"
                    onClick={() => {
                      onDecision(selectedDecision, "ignore");
                      setSelectedDecision(null);
                    }}
                  >
                    Ignore
                  </Button>
                  <Button
                    variant="secondary"
                    onClick={() => {
                      onDecision(selectedDecision, "cooldown");
                      setSelectedDecision(null);
                    }}
                  >
                    Cooldown 24h
                  </Button>
                  <Button
                    variant="danger"
                    className="dialog__danger-action"
                    onClick={() => {
                      onDecision(selectedDecision, "pause");
                      setSelectedDecision(null);
                    }}
                  >
                    Pause
                  </Button>
                  {selectedDecision.canReoffer ? (
                    <Button
                      variant="primary"
                      onClick={() => {
                        onDecision(selectedDecision, "reoffer");
                        setSelectedDecision(null);
                      }}
                    >
                      Re-offer the track
                    </Button>
                  ) : null}
                </>
              ) : (
                <>
                  <Button
                    variant="secondary"
                    onClick={() => {
                      onDecision(selectedDecision, "wait");
                      setSelectedDecision(null);
                    }}
                  >
                    Keep waiting
                  </Button>
                  <Button
                    variant="danger"
                    className="dialog__danger-action"
                    onClick={() => setConfirmMiss(true)}
                  >
                    Mark turn missed
                  </Button>
                  <Button
                    variant="primary"
                    disabled={(selectedDecision.extensionsUsed ?? 0) >= 2}
                    onClick={() => {
                      onDecision(selectedDecision, "extend");
                      setSelectedDecision(null);
                    }}
                  >
                    {(selectedDecision.extensionsUsed ?? 0) >= 2
                      ? "Extension limit reached"
                      : "Extend 6 hours"}
                  </Button>
                </>
              )}
            </>
          }
        >
          {confirmMiss ? (
            <>
              <p>
                The pair counts as seen. The track returns to the pool and the
                participant is notified. This cannot be undone.
              </p>
              <p className="dialog__meta">
                Cancel returns to the decision without a change.
              </p>
            </>
          ) : (
            <>
              <p>{selectedDecision.detail}</p>
              {selectedDecision.kind === "Extension" ? (
                <p className="dialog__meta">
                  Deadline {selectedDecision.deadline ?? "not set"}. Approving
                  moves it to {selectedDecision.newDeadline ?? "a later time"} and
                  uses extension {(selectedDecision.extensionsUsed ?? 0) + 1} of
                  2. Refusing keeps the deadline. The participant is notified
                  either way.
                </p>
              ) : selectedDecision.kind === "Expiry" ? (
                <p className="dialog__meta">
                  The offer expired and the pair does not count as seen. Pause
                  stops new offers until a resume. Cooldown waits 24 hours.
                  Re-offer sends the same track again and keeps the expiry rule.
                  Every action writes an audit entry.
                </p>
              ) : (
                <p className="dialog__meta">
                  Nothing has moved. Deadline {selectedDecision.deadline ?? "passed"}. Extend adds
                  6 hours to {selectedDecision.newDeadline ?? "a later time"} and
                  uses extension {(selectedDecision.extensionsUsed ?? 0) + 1} of
                  2. Mark turn
                  missed counts the pair as seen, returns the track to the pool,
                  and cannot be undone. Keep waiting leaves this card open.
                </p>
              )}
            </>
          )}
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

      {confirmDecline ? (
        <Dialog
          title={`Decline ${confirmDecline.displayName}'s late seed?`}
          initialFocusId="decline-cancel"
          onClose={() => setConfirmDecline(null)}
          footer={
            <>
              <Button
                id="decline-cancel"
                variant="secondary"
                onClick={() => setConfirmDecline(null)}
              >
                Cancel
              </Button>
              <Button
                variant="danger"
                onClick={() => {
                  const seed = confirmDecline;
                  setConfirmDecline(null);
                  void onDecideLateSeed(
                    seed.id,
                    false,
                    seed.displayName,
                  );
                }}
              >
                Decline seed
              </Button>
            </>
          }
        >
          <p>
            The person gets a DM that says the host declined the seed. This
            cannot be undone. The track is not added to the event.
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
                ariaDisabled={revealBlocked}
                describedBy={
                  revealBlocked ? "reveal-dialog-late-seed-reason" : undefined
                }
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
          {revealBlocked ? (
            <p className="field-help" id="reveal-dialog-late-seed-reason">
              {event.mode === "Async"
                ? "Accept or decline the late seed in the queue above. A pending seed blocks the reveal."
                : "Accept or decline the late seed in Late seeds. A pending seed blocks the reveal."}
            </p>
          ) : null}
        </Dialog>
      ) : null}

      {fillInOpen ? (
        <Dialog
          title="Assign a fill-in"
          onClose={() => setFillInOpen(false)}
          footer={
            <>
              <Button variant="secondary" onClick={() => setFillInOpen(false)}>
                Cancel
              </Button>
              <Button
                variant="primary"
                disabled={!fillInChoice}
                onClick={async () => {
                  const dueAt = fillInDue ? fromDateTimeInput(fillInDue) : NaN;
                  await onAssignFillIn(
                    fillInTrack.trim().toUpperCase(),
                    Number(fillInRound),
                    fillInChoice,
                    Number.isFinite(dueAt) ? dueAt : undefined,
                  );
                  setFillInOpen(false);
                  setFillInChoice("");
                  setFillInDue("");
                  setFillInList([]);
                  setFillInCandidates([]);
                }}
              >
                Assign fill-in
              </Button>
              {onStartFillInList ? (
                <Button
                  variant="secondary"
                  disabled={fillInList.length === 0}
                  onClick={async () => {
                    await onStartFillInList(
                      fillInTrack.trim().toUpperCase(),
                      Number(fillInRound),
                      fillInList,
                    );
                    setFillInOpen(false);
                    setFillInList([]);
                    setFillInCandidates([]);
                  }}
                >
                  Offer in list order
                </Button>
              ) : null}
            </>
          }
        >
          <p>
            A fill-in covers a stranded track. Dedicated fill-ins come first. A
            participant can take one extra turn in the round, only when no
            dedicated fill-in can. Each chain or list offer has a{" "}
            {event.fillInClaimWindowHours}-hour claim window. A claim starts a{" "}
            {event.fillInWindowHours}-hour edit window. The current flow is{" "}
            {event.fillInFlow === "host_appoints"
              ? "host appointment"
              : event.fillInFlow === "auto_chain"
                ? "automatic chain"
                : "an ordered host list"}
            . The bot checks eligibility again before each offer.
          </p>
          <Field
            label="Track code"
            htmlFor="fill-in-track"
            helpId="fill-in-track-help"
            help="Use the code the bot sent. Example: S7F3A."
          >
            <input
              id="fill-in-track"
              className="input"
              aria-describedby="fill-in-track-help"
              value={fillInTrack}
              onChange={(event) => setFillInTrack(event.target.value)}
            />
          </Field>
          <Field label="Round" htmlFor="fill-in-round">
            <input
              id="fill-in-round"
              className="input"
              type="number"
              min={2}
              max={event.rounds}
              value={fillInRound}
              onChange={(event) => setFillInRound(event.target.value)}
            />
          </Field>
          <Button
            variant="secondary"
            onClick={async () => {
              setFillInCandidates(
                await onLoadFillInCandidates(
                  fillInTrack.trim().toUpperCase(),
                  Number(fillInRound),
                ),
              );
            }}
          >
            Find people
          </Button>
          <Field
            label="Person"
            htmlFor="fill-in-person"
            helpId="fill-in-person-help"
            help="Only eligible people appear. The list shows seen tracks and the handoff cap."
          >
            <select
              id="fill-in-person"
              className="input"
              aria-describedby="fill-in-person-help"
              value={fillInChoice}
              onChange={(event) => setFillInChoice(event.target.value)}
            >
              <option value="">Choose a person</option>
              {fillInCandidates.map((candidate) => (
                <option
                  key={candidate.participantId}
                  value={candidate.participantId}
                >
                  {candidate.displayName}
                  {candidate.tier === "extra_turn"
                    ? " · Participant (extra turn)"
                    : ""}{" "}
                  · edits {candidate.edits} · seen {candidate.seen}
                </option>
              ))}
            </select>
          </Field>
          <Field
            label="Due time (optional)"
            htmlFor="fill-in-due"
            helpId="fill-in-due-help"
            help="Your local time. Empty means the later of the round deadline and the fill-in edit window. A host due time is the edit deadline and the claim deadline for this appointment."
          >
            <input
              id="fill-in-due"
              className="input"
              type="datetime-local"
              aria-describedby="fill-in-due-help"
              value={fillInDue}
              onChange={(event) => setFillInDue(event.target.value)}
            />
          </Field>
          {onStartFillInList ? (
            <>
              <Button
                variant="secondary"
                disabled={!fillInChoice || fillInList.includes(fillInChoice)}
                onClick={() => setFillInList([...fillInList, fillInChoice])}
              >
                Add to offer list
              </Button>
              {fillInList.length === 0 ? (
                <p id="fill-in-list">Offer list: empty.</p>
              ) : (
                <ul
                  className="away-list"
                  id="fill-in-list"
                  role="list"
                  aria-live="polite"
                >
                  {fillInList.map((id, index) => {
                    const name =
                      fillInCandidates.find(
                        (candidate) => candidate.participantId === id,
                      )?.displayName ?? id;
                    return (
                      <li key={id}>
                        <span>
                          {index + 1}. {name}
                        </span>
                        <div className="header-actions">
                          <Button
                            variant="quiet"
                            ariaLabel={`Move ${name} up`}
                            disabled={index === 0}
                            onClick={() => {
                              const next = [...fillInList];
                              [next[index - 1], next[index]] = [
                                next[index]!,
                                next[index - 1]!,
                              ];
                              setFillInList(next);
                            }}
                          >
                            Up
                          </Button>
                          <Button
                            variant="quiet"
                            ariaLabel={`Move ${name} down`}
                            disabled={index === fillInList.length - 1}
                            onClick={() => {
                              const next = [...fillInList];
                              [next[index], next[index + 1]] = [
                                next[index + 1]!,
                                next[index]!,
                              ];
                              setFillInList(next);
                            }}
                          >
                            Down
                          </Button>
                          <Button
                            variant="quiet"
                            ariaLabel={`Remove ${name} from the offer list`}
                            onClick={() =>
                              setFillInList(
                                fillInList.filter((entry) => entry !== id),
                              )
                            }
                          >
                            Remove
                          </Button>
                        </div>
                      </li>
                    );
                  })}
                </ul>
              )}
            </>
          ) : null}
        </Dialog>
      ) : null}

      {moveDeadline ? (
        <Dialog
          title={`Move the Round ${event.round} deadline`}
          onClose={() => setMoveDeadline(null)}
          footer={
            <>
              <Button variant="secondary" onClick={() => setMoveDeadline(null)}>
                Cancel
              </Button>
              <Button
                variant="primary"
                onClick={async () => {
                  const deadlineAt = fromDateTimeInput(moveDeadline);
                  if (!Number.isFinite(deadlineAt)) {
                    return;
                  }
                  await onMoveRoundDeadline(
                    event.round,
                    deadlineAt,
                    moveReason || "host moved the round deadline",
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
            The new deadline applies to offered, claimed, and overdue work in
            Round {event.round}. Overdue work returns to claimed. Later
            individual extensions are preserved. Submitted work stays final.
          </p>
          <Field
            label="New deadline"
            htmlFor="move-round-deadline"
            helpId="move-round-deadline-help"
            help="Use the host timezone. The bot sends the new time to every holder."
          >
            <input
              id="move-round-deadline"
              className="input"
              type="datetime-local"
              aria-describedby="move-round-deadline-help"
              value={moveDeadline}
              onChange={(event) => setMoveDeadline(event.target.value)}
            />
          </Field>
          <Field
            label="Reason"
            htmlFor="move-round-reason"
            helpId="move-round-reason-help"
            help="The reason appears in the audit log. It is not sent to participants."
          >
            <input
              id="move-round-reason"
              className="input"
              aria-describedby="move-round-reason-help"
              value={moveReason}
              onChange={(event) => setMoveReason(event.target.value)}
              placeholder="A server outage delayed three edits"
            />
          </Field>
        </Dialog>
      ) : null}
    </div>
  );
}

function FirstRun({ onAction }: { onAction: (label: string) => void }) {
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
              <h2>Connect the bot</h2>
              <p>
                Add your own Discord bot token. It stays in secure system storage
                and never appears in this window.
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
            onClick={() => onAction("Start setup")}
          >
            Start setup
          </Button>
          <p>
            You can run a dry run with fake participants before anything touches
            Discord.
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
          <Skeleton width="420px" height={14} />
        </div>
      </div>
      <div className="next-action next-action--skeleton">
        <div className="next-action__copy">
          <Skeleton width="90px" height={12} />
          <Skeleton width="340px" height={28} />
          <Skeleton width="100%" height={16} />
          <Skeleton width="70%" height={16} />
        </div>
        <div className="next-action__actions">
          <Skeleton width="150px" height={40} />
          <Skeleton width="120px" height={20} />
        </div>
      </div>
      <div className="mission-grid">
        <div className="mission-main">
          <section className="card">
            <div className="card__header">
              <Skeleton width="160px" height={22} />
              <Skeleton width="80px" height={14} />
            </div>
            <div className="skeleton-stack">
              <Skeleton width="100%" height={7} />
            </div>
            <div className="skeleton-timeline">
              {Array.from({ length: 6 }, (_, index) => (
                <div key={index}>
                  <Skeleton width="20px" height={20} />
                  <Skeleton width="80%" height={12} />
                  <Skeleton width="60%" height={10} />
                </div>
              ))}
            </div>
          </section>
          <SkeletonCard lines={4} />
          <SkeletonCard lines={5} />
        </div>
        <aside className="mission-aside">
          <SkeletonCard lines={3} />
          <SkeletonCard lines={6} />
        </aside>
      </div>
    </div>
  );
}

function SkeletonCard({ lines }: { lines: number }) {
  return (
    <section className="card">
      <Skeleton width="45%" height={22} />
      <div className="skeleton-stack">
        {Array.from({ length: lines }, (_, index) => (
          <Skeleton
            key={index}
            width={index % 3 === 0 ? "92%" : index % 3 === 1 ? "78%" : "64%"}
            height={14}
          />
        ))}
      </div>
    </section>
  );
}

function defaultSeedDeadline() {
  return Math.floor(Date.now() / 1000) + 7 * 24 * 60 * 60;
}

function toDateTimeInput(epochSeconds: number) {
  const date = new Date(epochSeconds * 1000);
  const offset = date.getTimezoneOffset() * 60_000;
  return new Date(date.getTime() - offset).toISOString().slice(0, 16);
}

function fromDateTimeInput(value: string) {
  return Math.floor(new Date(value).getTime() / 1000);
}

function formatDeadline(epochSeconds: number, timezone?: string) {
  return new Intl.DateTimeFormat("en-GB", {
    dateStyle: "medium",
    timeStyle: "short",
    timeZone: timezone,
  }).format(new Date(epochSeconds * 1000));
}

function SeedRoundCard({
  event,
  lateSeeds,
  timezone,
  onUploadPack,
  onOpenSeedRound,
  onCloseSeedRound,
  onExtendSeedDeadline,
  onDecideLateSeed,
  onDeclineLateSeed,
}: {
  event: NonNullable<MissionControl["event"]>;
  lateSeeds: MissionControl["lateSeeds"];
  timezone?: string;
  onUploadPack: (path: string) => Promise<PackInfo>;
  onOpenSeedRound: (deadlineAt: number, channelId: string | null) => Promise<void>;
  onCloseSeedRound: () => Promise<void>;
  onExtendSeedDeadline: (deadlineAt: number) => Promise<void>;
  onDecideLateSeed: (id: string, accept: boolean, displayName: string) => Promise<void>;
  onDeclineLateSeed: (seed: MissionControl["lateSeeds"][number]) => void;
}) {
  const [pack, setPack] = useState<PackInfo | null>(null);
  const [deadline, setDeadline] = useState(() =>
    toDateTimeInput(event.seedDeadlineAt ?? defaultSeedDeadline()),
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
    let path = "demo-pack.zip";
    if (isTauri) {
      const picked = await openDialog({
        multiple: false,
        directory: false,
        filters: [
          {
            name: "Host pack",
            extensions: ["zip", "7z", "rar", "it", "xm", "mod", "s3m"],
          },
        ],
      });
      if (!picked || Array.isArray(picked)) {
        return;
      }
      path = picked;
    }
    setBusy(true);
    setError(null);
    try {
      setPack(await onUploadPack(path));
    } catch (uploadError) {
      setError(
        uploadError instanceof Error
          ? uploadError.message
          : "The host pack could not be uploaded.",
      );
    } finally {
      setBusy(false);
    }
  }

  async function openRound() {
    const deadlineAt = fromDateTimeInput(deadline);
    if (!Number.isFinite(deadlineAt)) {
      setDeadlineError("Choose a date and a time for the seed deadline.");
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
    const deadlineAt = fromDateTimeInput(deadline);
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

  const noPack = event.packType === "none";
  const packMissing = !noPack && event.packId === null;
  const requiredPackMissing = packMissing && event.packRequired;
  const ownTrack = noPack || (packMissing && !event.packRequired);
  const ready =
    !event.packRequired || noPack || pack !== null || event.packId !== null;
  const asyncMode = event.mode === "Async";
  const seedLength =
    event.rounds === 1
      ? "1 round is planned: the seed round"
      : `${event.rounds} rounds are planned: the seed round and ${
          event.rounds - 1
        } ${event.rounds - 1 === 1 ? "exchange round" : "exchange rounds"}`;

  return (
    <section className="card seed-round-card" aria-labelledby="seed-round-title">
      <div className="card__header">
        <div>
          <h2 id="seed-round-title" tabIndex={-1}>
            {asyncMode ? "Seed intake" : "Round 1 · Seed round"}
          </h2>
          <p className="card__subtitle">
            {asyncMode
              ? ownTrack
                ? "Each participant makes one track. When intake closes, the roster locks and the queue opens."
                : "Each participant makes one track from the host pack. When intake closes, the roster locks and the queue opens."
              : `${
                  ownTrack
                    ? "Each seeded participant makes one track."
                    : "Each seeded participant makes one track from the host pack."
                } Round 1 is the seed round and counts in the event length. ${seedLength}. Unseeded signups become fill-ins.`}
          </p>
        </div>
        <StatusPill tone={event.seedRoundOpen ? "ok" : "info"}>
          {event.seedRoundOpen ? "Open" : "Not open"}
        </StatusPill>
      </div>

      {error ? (
        <div className="banner banner--danger" role="alert">
          <Icon name="alert" size={20} />
          <div>
            <strong>The host pack could not be uploaded.</strong> {error} Try
            again, or choose a different file.
          </div>
        </div>
      ) : null}

      {!event.seedRoundOpen ? (
        <>
          <div className="seed-round-row">
            <div>
              <strong>{noPack ? "No host pack" : "Host pack"}</strong>
              <p className="field-help">
                {noPack
                  ? "This event has no host pack. Participants make a track from their own template and samples."
                  : requiredPackMissing
                    ? `The host pack is required. Upload it to open ${asyncMode ? "seed intake" : "Round 1"}.`
                    : packMissing
                      ? "The host pack is optional and not uploaded. Participants can use their own template and samples."
                      : event.packType === "samples_only"
                        ? "Samples only. Participants use their own module template."
                        : event.packType === "reference_track"
                          ? "One reference track. Participants make a new track in the same style."
                          : "A module template and samples. Participants start from this pack."}
              </p>
              {!noPack ? (
                <p className="card__meta">
                  {pack
                    ? `${pack.filename} · ${(pack.size / (1024 * 1024)).toFixed(1)} MiB`
                    : event.packId
                      ? "Uploaded"
                      : event.packRequired
                        ? "No pack uploaded yet"
                        : "No pack required. Upload one if you want to share the pack."}
                </p>
              ) : null}
            </div>
            {!noPack ? (
              <Button
                variant={!ready ? "primary" : "secondary"}
                icon="file"
                onClick={choosePack}
                disabled={busy}
              >
                {pack || event.packId ? "Replace host pack…" : "Upload host pack…"}
              </Button>
            ) : null}
          </div>

          <div className="seed-round-row seed-round-row--field">
            <Field
              label={`${asyncMode ? "Seed intake deadline" : "Seed deadline"}${timezone ? ` (${timezone})` : ""}`}
              htmlFor="seed-deadline"
              helpId="seed-deadline-help"
              help={`${
                asyncMode ? "Seed intake closes" : "Round 1 closes"
              } at ${formatDeadline(
                fromDateTimeInput(deadline),
                timezone,
              )}. The default is 7 days after you open ${
                asyncMode ? "seed intake" : "Round 1"
              }. A late seed does not count until you accept it. The date field
              uses your system date format.`}
            >
              <input
                id="seed-deadline"
                className="input"
                type="datetime-local"
                aria-describedby={`seed-deadline-help${deadlineError ? " seed-deadline-error" : ""}`}
                aria-errormessage={
                  deadlineError ? "seed-deadline-error" : undefined
                }
                aria-invalid={deadlineError ? true : undefined}
                value={deadline}
                onChange={(event) => setDeadline(event.target.value)}
              />
            </Field>
            <Button
              variant="primary"
              icon="play"
              onClick={openRound}
              disabled={busy || !ready}
              describedBy={!ready ? "seed-open-help" : undefined}
            >
              {asyncMode ? "Open seed intake" : "Open Round 1"}
            </Button>
          </div>
          {deadlineError ? (
            <p
              className="field-help field-help--danger"
              id="seed-deadline-error"
              role="alert"
            >
              {deadlineError}
            </p>
          ) : null}
          {!ready ? (
            <p className="field-help" id="seed-open-help">
              {asyncMode
                ? "Upload the host pack to open seed intake."
                : "Upload the host pack to open Round 1."}{" "}
              The pack is stored locally and sent by DM. It never travels
              through the app window.
            </p>
          ) : noPack ? (
            <p className="field-help" id="seed-open-help">
              {asyncMode
                ? "No pack is required. Seed intake opens with a deadline only."
                : "No pack is required. The seed round opens with a deadline only."}
            </p>
          ) : null}
        </>
      ) : (
        <>
          {lateSeeds.length > 0 ? (
            <p className="field-help field-help--danger" id="late-seed-help">
              Accept or decline {lateSeeds.length} late{" "}
              {lateSeeds.length === 1 ? "seed" : "seeds"} before you close{" "}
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
                <Button variant="secondary" onClick={() => setExtending(false)}>
                  Cancel
                </Button>
                <Button variant="primary" onClick={extend} disabled={busy}>
                  Save deadline
                </Button>
              </div>
            </div>
          ) : (
            <div className="header-actions seed-round-actions">
              <Button
                variant={lateSeeds.length > 0 ? "secondary" : "primary"}
                icon="lock"
                onClick={() => setConfirmClose(true)}
                disabled={
                  busy || event.seeded < 2 || lateSeeds.length > 0
                }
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
                variant="secondary"
                icon="clock"
                onClick={() => setExtending(true)}
                disabled={busy}
              >
                Extend deadline
              </Button>
            </div>
          )}
          <p className="field-help">
            {asyncMode
              ? "Closing stops seed intake and locks the roster."
              : "Closing stops the seed round and locks the roster."}{" "}
            {asyncMode
              ? "The queue can start after the roster is locked."
              : `New participants cannot join. Rounds 2 to ${event.rounds} start when you continue.`}
          </p>
          {event.seeded < 2 ? (
            <p className="field-help" id="seed-minimum-help">
              At least two seeds are needed before the roster can lock.
            </p>
          ) : null}
          <dl className="review-grid review-grid--three">
            <div>
              <dt>{asyncMode ? "Seed intake deadline" : "Seed deadline"}{timezone ? ` (${timezone})` : ""}</dt>
              <dd>
                {event.seedDeadlineAt
                  ? formatDeadline(event.seedDeadlineAt, timezone)
                  : formatDeadline(fromDateTimeInput(deadline), timezone)}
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
                {noPack
                  ? "No pack · participants use their own"
                  : event.packId
                    ? "Uploaded"
                    : event.packRequired
                      ? "Required · missing"
                      : "Optional · none uploaded"}
              </dd>
            </div>
          </dl>

          {lateSeeds.length > 0 ? (
            <>
              <p className="visually-hidden" role="status" aria-live="polite">
                {lateSeeds.length === 1
                  ? "1 late seed needs a decision."
                  : `${lateSeeds.length} late seeds need a decision.`}
              </p>
              <div className="warnings">
                {lateSeeds.map((seed) => (
                  <LateSeedDecision
                    key={seed.id}
                    seed={seed}
                    anchor="late-seed"
                    asyncMode={asyncMode}
                    stage={event.stage}
                    onDecide={onDecideLateSeed}
                    onDecline={onDeclineLateSeed}
                  />
                ))}
              </div>
            </>
          ) : null}
        </>
      )}

      {confirmClose ? (
        <Dialog
          title={asyncMode ? "Close seed intake?" : "Close the seed round?"}
          initialFocusId="close-cancel"
          onClose={() => setConfirmClose(false)}
          footer={
            <>
              <Button
                id="close-cancel"
                variant="secondary"
                onClick={() => setConfirmClose(false)}
              >
                Cancel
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
            {event.mode === "Async" ? "Seed intake" : "The seed round"} stops
            and the roster locks with {event.seeded} seeded participants. New
            participants cannot join after this.{" "}
            {event.mode === "Async"
              ? "You cannot reopen seed intake in this version."
              : "You cannot reopen Round 1 in this version."}
          </p>
        </Dialog>
      ) : null}
    </section>
  );
}
