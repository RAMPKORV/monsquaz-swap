import { useEffect, useId, useMemo, useRef, useState } from "react";
import {
  Button,
  Dialog,
  EmptyState,
  NoEventState,
  PageHeader,
  Skeleton,
  StatusChip,
} from "../components";
import { SplitButton } from "../components/SplitButton";
import { Icon } from "../icons";
import { previewUrl } from "../data/client";
import { formatInstant } from "../format";
import { countOf } from "../i18n";
import { HOST_COMMENT_AUTHOR } from "../types";
import { PublishDialog, shortBlocker } from "../PublishDialog";
import type { PublishResult } from "../PublishDialog";
import { StopQueueDialog } from "../StopQueueDialog";
import { trackLabel } from "../untitled";
import { maskNames, trackOf } from "../trackNames";
import type {
  AudioStatus,
  HostSettings,
  ChangeSummary,
  Decision,
  EventSummary,
  PublishBlocker,
  QueueOverview,
  RevealAlbumTrack,
  RevealComment,
  RevealPackage,
  RevealVersion,
} from "../types";
import { cycleLabel } from "./mission/terms";
import { canStopQueue as queueCanStop, queueTitlePassed } from "./mission/phase";
import { CompareDialog } from "../components/CompareDialog";
import { NewNames } from "../components/NewNames";
import { compareTurns } from "../components/compare";

/**
 * What one version holds and what its editor changed (D-102): the length, the
 * change against the version that the editor received, and the names that are
 * new. The names are where a host sees a name that gives a person away, so
 * the stream-safe view leaves them out.
 */
export function VersionSummary({
  summary,
  showNames,
}: {
  summary: ChangeSummary | null | undefined;
  showNames: boolean;
}) {
  if (!summary) {
    return null;
  }
  if (!summary.summarised) {
    return <span className="reveal-lineage__change">Not measured</span>;
  }
  const facts = [summary.length, summary.change].filter(Boolean).join(" · ");
  return (
    <>
      {facts ? <span className="reveal-lineage__change">{facts}</span> : null}
      {showNames && summary.newNames.length > 0 ? (
        <div className="reveal-lineage__change">
          {summary.newNames.length === 1 ? "New name:" : "New names:"}
          <NewNames names={summary.newNames} />
        </div>
      ) : null}
    </>
  );
}

export function RevealSkeleton() {
  return (
    <div
      className="view reveal-view"
      role="status"
      aria-busy="true"
      aria-label="Loading the reveal show"
    >
      <span className="visually-hidden">Loading the reveal show</span>
      <h1 className="visually-hidden" tabIndex={-1}>
        Reveal show
      </h1>
      <div className="page-header">
        <div className="page-header__copy">
          <Skeleton width="130px" height={12} />
          <Skeleton width="360px" height={44} className="skeleton--title" />
          <Skeleton width="min(100%, 540px)" height={16} />
        </div>
      </div>
      <div className="reveal-layout">
        <Skeleton width="100%" height={420} />
        <div className="reveal-detail">
          <Skeleton width="100%" height={150} />
          <Skeleton width="100%" height={220} />
          <Skeleton width="100%" height={220} />
        </div>
      </div>
    </div>
  );
}

/** D-134: the one warning that the setup and the reveal page share. */
export function revealChannelWarning(
  settings: Pick<
    HostSettings,
    "announcementChannelId" | "revealChannelId" | "hostChannelId"
  > | null,
): string | null {
  if (!settings?.revealChannelId) {
    return null;
  }
  if (settings.revealChannelId === settings.announcementChannelId) {
    return "The reveal posts to the announcement channel. A separate reveal channel keeps the album easy to find.";
  }
  if (settings.hostChannelId && settings.revealChannelId === settings.hostChannelId) {
    return "The reveal posts to the host channel. Participants cannot see it.";
  }
  return null;
}

export function RevealView({
  data,
  streamSafe,
  channelWarning,
  revealChannelName,
  channelMissing = false,
  audio,
  pendingLateSeeds = 0,
  onStreamSafeChange,
  onSetTitle,
  onAddComment,
  onRedact,
  onPublish,
  onAction,
  onExport,
  onGoToMission,
  onStopQueue,
  decisions = [],
  onDecision,
  mode,
  event,
  queue,
}: {
  data: RevealPackage;
  streamSafe: boolean;
  /** D-134: a plain warning when the reveal channel is not a good home. */
  channelWarning?: string | null;
  /** The channel that the published album is in. */
  revealChannelName?: string;
  /** True when the app knows that no reveal channel is mapped. */
  channelMissing?: boolean;
  audio?: AudioStatus;
  pendingLateSeeds?: number;
  onStreamSafeChange: (value: boolean) => void;
  onSetTitle: (trackCode: string, title: string) => Promise<void>;
  onAddComment: (
    trackCode: string,
    participantId: string,
    kind: string,
    body: string,
  ) => Promise<void>;
  onRedact: (commentId: string) => Promise<void>;
  onPublish: (albumLink?: string) => Promise<PublishResult>;
  onAction: (message: string) => void;
  onExport: () => Promise<void>;
  onGoToMission: (blocker: PublishBlocker) => void;
  /** D-125: stop the queue from the blocked card. */
  onStopQueue?: () => Promise<void>;
  decisions?: Decision[];
  onDecision?: (decision: Decision, action: "extend" | "missed" | "wait", hours?: number) => void;
  mode?: EventSummary["mode"];
  /** The live event, so a mid-event preview never reads as final (R1 #3). */
  event?: EventSummary | null;
  /** D-126: the queue state, so a stopped queue never reads as still running. */
  queue?: QueueOverview | null;
}) {
  // R12: a link request is honored only when the queue can stop now, so a
  // later start cannot open the destructive dialog without a click.
  const canStopQueue = onStopQueue !== undefined && queueCanStop(event, queue);
  const [selectedCode, setSelectedCode] = useState(
    () =>
      new URLSearchParams(window.location.search).get("track") ?? data.album[0]?.trackCode ?? "",
  );
  // One tab stop for the album: the arrow keys move between tracks.
  const [albumFocus, setAlbumFocus] = useState(0);
  const albumItems = useRef<(HTMLButtonElement | null)[]>([]);
  // The author and the body belong to one track. A new track starts blank and
  // on the host, so a comment never lands on the wrong person.
  function resetCommentDraft() {
    setCommentBody("");
    setCommentKind("comment");
    setCommentAuthor(HOST_COMMENT_AUTHOR);
  }
  const focusAlbum = (index: number) => {
    const next = Math.max(0, Math.min(index, data.album.length - 1));
    setAlbumFocus(next);
    albumItems.current[next]?.focus();
    const track = data.album[next];
    if (track) {
      setSelectedCode(track.trackCode);
      resetCommentDraft();
    }
  };
  const [confirmStreamOff, setConfirmStreamOff] = useState(false);
  // The engine refuses a reveal while a round is open or still to come. The
  // package says why before the host tries.
  // The package is the single source for the round, the track, and the
  // reason. A demo overlay must never invent a different turn than the
  // sidebar and the album show.
  const [publishBlocked, setPublishBlocked] = useState<PublishBlocker[]>(
    () => data.publishBlockers ?? [],
  );
  // The package is the source. A resolved turn must clear the gate without a
  // reload, or the card and Publish stay disabled forever.
  useEffect(() => {
    const frame = window.requestAnimationFrame(() => setPublishBlocked(data.publishBlockers ?? []));
    return () => window.cancelAnimationFrame(frame);
  }, [data.publishBlockers]);
  const [missTarget, setMissTarget] = useState<Decision | null>(null);
  // D-123: the A/B player opens on one turn of the selected track.
  const [compareKey, setCompareKey] = useState<string | null>(null);
  const [titleDraft, setTitleDraft] = useState("");
  const [commentBody, setCommentBody] = useState("");
  const [commentKind, setCommentKind] = useState("comment");
  const [commentAuthor, setCommentAuthor] = useState(HOST_COMMENT_AUTHOR);
  const [confirmPublishRequested, setConfirmPublish] = useState(
    () => new URLSearchParams(window.location.search).get("dialog") === "publish",
  );
  const [confirmStopQueue, setConfirmStopQueue] = useState(
    () =>
      new URLSearchParams(window.location.search).get("dialog") === "stop-queue" && canStopQueue,
  );
  const [stopBusy, setStopBusy] = useState(false);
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
  // R10 #5: a queue before its first batch has nothing to stop and nothing to
  // publish. The gate says so instead of naming a Stop that is not there.
  // The engine publishes only from active or paused. A signup event has no
  // album yet, even when it has no blocking turn.
  // A paused signup is still collecting seeds: the reveal would end it.
  const canPublishState =
    data.eventState === "Active" || (data.eventState === "Paused" && event?.seedRoundOpen !== true);
  const queueNotStarted =
    !data.published &&
    event?.mode === "Queue" &&
    (event.seedRoundOpen ||
      event.stage === "Setup" ||
      event.stage === "Join phase" ||
      event.stage === "Schedule review" ||
      (queue != null && queue.nextWave <= 1 && !queue.stopped));
  // While publishing is blocked, the banner explains; no dialog opens.
  const confirmPublish =
    confirmPublishRequested && publishBlocked.length === 0 && !queueNotStarted && canPublishState;
  const [redactTarget, setRedactTarget] = useState<RevealComment | null>(() => {
    if (new URLSearchParams(window.location.search).get("dialog") !== "redact") {
      return null;
    }
    const track =
      data.album.find(
        (item) => item.trackCode === new URLSearchParams(window.location.search).get("track"),
      ) ?? data.album[0];
    return track?.comments[0] ?? null;
  });
  const [busy, setBusy] = useState(false);

  const selected = data.album.find((track) => track.trackCode === selectedCode) ?? data.album[0];
  const people = useParticipants(data);
  const trackPeople = useMemo(() => {
    if (!selected) {
      return [];
    }
    const found = new Map<string, string>();
    found.set(selected.seedOwnerId, selected.seedOwnerName);
    for (const credit of selected.credits) {
      if (credit.participantId) {
        found.set(credit.participantId, credit.displayName);
      }
    }
    for (const comment of selected.comments) {
      if (comment.participantId) {
        found.set(comment.participantId, comment.authorName);
      }
    }
    return Array.from(found, ([id, name]) => ({ id, name })).sort((left, right) =>
      left.name.localeCompare(right.name),
    );
  }, [selected]);
  // The host is a separate choice, so a host note does not add a second
  // "host" option to the list.
  const commentChoices = (trackPeople.length > 0 ? trackPeople : people).filter(
    (person) => person.id !== HOST_COMMENT_AUTHOR,
  );
  const commentAuthorValid =
    commentAuthor === HOST_COMMENT_AUTHOR ||
    commentChoices.some((person) => person.id === commentAuthor);
  const previewOnly = !data.published;
  // Titles and comments are refused before the event starts.
  const toolsOpen = data.eventState === "Active" || data.eventState === "Paused";
  // A publish with no channel would be refused after the dialog.
  const noRevealChannel = channelMissing;
  const blockedTurns = publishBlocked.filter((blocked) => blocked.trackCode !== null).length;
  // D-124: a queue blocker names one track still out, so the count is the
  // blocker count, not only the turn-linked ones.
  // Every blocker is something to resolve, linked to a turn or not.
  const blockedCount = publishBlocked.length;
  const blockedRounds = blockedCount - blockedTurns;
  // The meta names what each line is: a turn, a round, or a queue track.
  const blockedMeta =
    event?.mode === "Queue"
      ? countOf(blockedCount, "track")
      : [
          blockedTurns > 0 ? countOf(blockedTurns, "turn") : "",
          blockedRounds > 0 ? countOf(blockedRounds, "round") : "",
        ]
          .filter(Boolean)
          .join(" · ");
  // The album row carries its own state, so the gate above needs one line.
  const blockedCodes = new Set(
    publishBlocked.flatMap((blocked) => (blocked.trackCode ? [blocked.trackCode] : [])),
  );
  // The blockers follow the album, so the host matches a line to a row without
  // hunting. An unlinked blocker stays last.
  const albumOrder = new Map(data.album.map((track, index) => [track.trackCode, index]));
  const orderedBlockers = [...publishBlocked].sort(
    (left, right) =>
      (albumOrder.get(left.trackCode ?? "") ?? Number.MAX_SAFE_INTEGER) -
      (albumOrder.get(right.trackCode ?? "") ?? Number.MAX_SAFE_INTEGER),
  );
  const decisionFor = (blocked: PublishBlocker) =>
    decisions.find(
      (decision) =>
        // Only a deadline card has Extend / Mark missed / Keep waiting. An
        // extension or expiry card with the same track must not answer as a
        // refusal of the turn.
        decision.kind === "Deadline" &&
        decision.trackCode === blocked.trackCode &&
        decision.roundNo === blocked.roundNo,
    );

  useEffect(() => {
    setTitleDraft(selected?.title ?? "");
  }, [selected?.trackCode, selected?.title]);

  useEffect(() => {
    setCommentAuthor(HOST_COMMENT_AUTHOR);
    setCommentBody("");
  }, [selected?.trackCode]);

  useEffect(() => {
    const section = new URLSearchParams(window.location.search).get("section");
    if (section) {
      document
        .getElementById(`reveal-${section}-title`)
        ?.scrollIntoView({ block: section === "tools" ? "center" : "start" });
    }
  }, [data]);

  const seedVersion = selected?.versions[0];
  const finalVersion = selected?.versions[selected.versions.length - 1];
  // MSW-305: an empty player frame reads as broken. If the build cannot
  // render a preview, the section says so once and shows no frames.
  const previewAvailable =
    (seedVersion ?? finalVersion)
      ? previewUrl((seedVersion ?? finalVersion)!.fileId).length > 0
      : false;
  // R1 #3: while rounds remain, the newest version is the latest, not the
  // final one, and the open round's turns are not decisions yet.
  const roundsRemain =
    !data.published && !!event && event.phase !== "rounds-complete" && event.phase !== "revealed";
  // D-126: a stopped queue can still hold open turns. The gate must say
  // "stopped", not "running", and Stop is offered while the queue can stop.
  const queueStopped = event?.mode === "Queue" && queue?.stopped === true;
  const queuePaused = event?.mode === "Queue" && event.stage === "Paused";
  const titlesPassed = queueTitlePassed(event, queue);
  const lastWord = roundsRemain ? "Latest" : "Final";
  const label = (track: RevealAlbumTrack) => trackLabel(track, streamSafe);
  // D-113: stream-safe masks "Mira's seed" in the server's blocker lines too.
  const albumOwners = Object.fromEntries(
    data.album.map((track) => [track.trackCode, track.seedOwnerName]),
  );
  // D-124/D-127: an editor or holder name in a blocker line is a person name
  // too, including a fill-in who never seeded and never submitted.
  const albumPeople = [
    ...new Set([
      ...(data.people ?? []),
      ...data.album.flatMap((track) => [
        track.seedOwnerName,
        ...track.credits.map((credit) => credit.displayName),
        ...track.comments.map((comment) => comment.authorName),
      ]),
    ]),
  ].filter(Boolean);
  const maskBlocker = (text: string) => {
    if (!streamSafe) {
      return text;
    }
    let out = text;
    // D-124/D-125: keep each track distinct while names are hidden.
    for (const track of [...data.album].sort(
      (left, right) => right.seedOwnerName.length - left.seedOwnerName.length,
    )) {
      // The server may write either possessive form.
      for (const phrase of [
        trackOf(track.seedOwnerName),
        `${track.seedOwnerName}'s track`,
        `${track.seedOwnerName}' track`,
      ]) {
        out = out.split(phrase).join(`Track ${track.position}`);
      }
    }
    return maskNames({ owners: albumOwners, people: albumPeople, hidden: true }, out);
  };

  function roleFor(participantId: string, realName: string) {
    if (participantId === HOST_COMMENT_AUTHOR) {
      return "Host";
    }
    if (!streamSafe) {
      return realName;
    }
    if (selected?.seedOwnerId === participantId) {
      return "Seed owner";
    }
    const credit = selected?.credits.find(
      (entry) => entry.participantId === participantId && entry.status === "Submitted",
    );
    if (credit) {
      return `${cycleLabel(mode ?? "Classic", credit.round)} editor`;
    }
    const unknown = Array.from(
      new Set(
        selected?.comments
          .map((comment) => comment.participantId)
          .filter(
            (id) =>
              id.length > 0 &&
              id !== selected?.seedOwnerId &&
              !selected?.credits.some(
                (entry) => entry.participantId === id && entry.status === "Submitted",
              ),
          ) ?? [],
      ),
    ).sort();
    const index = unknown.indexOf(participantId);
    return index >= 0 ? `Participant ${index + 1}` : "Participant";
  }

  async function saveTitle() {
    if (!selected || busy) {
      return;
    }
    setBusy(true);
    try {
      await onSetTitle(selected.trackCode, titleDraft);
      onAction("Track title saved.");
    } catch {
      // The app reports the error.
    } finally {
      setBusy(false);
    }
  }

  async function saveComment() {
    if (!selected || !commentAuthor || busy) {
      return;
    }
    setBusy(true);
    try {
      await onAddComment(selected.trackCode, commentAuthor, commentKind, commentBody);
      setCommentBody("");
      onAction("Comment added to the reveal package.");
    } catch {
      // The app reports the error.
    } finally {
      setBusy(false);
    }
  }

  async function publish(albumLink?: string) {
    const result = await onPublish(albumLink);
    if (!result.published) {
      setPublishBlocked(result.blocked);
    } else {
      setPublishBlocked([]);
    }
    return result;
  }

  function reviewBlockers() {
    // The dialog covers the blocker list: close it, then move the focus.
    setConfirmPublish(false);
    const heading = document.getElementById("publish-blockers-title");
    window.requestAnimationFrame(() => {
      heading?.scrollIntoView?.({ block: "start" });
      heading?.focus();
    });
  }

  async function confirmRedact() {
    if (!redactTarget || busy) {
      return;
    }
    setBusy(true);
    try {
      await onRedact(redactTarget.id);
      setRedactTarget(null);
      onAction("Comment redacted. It will not appear in the reveal.");
    } catch {
      // The app reports the error.
    } finally {
      setBusy(false);
    }
  }

  if (data.album.length === 0) {
    return (
      <div className="view">
        <PageHeader
          title="Reveal show"
          description={`The host-only presenter appears after the event has tracks. Start the event and open ${mode === "Queue" ? "the queue" : "a round"} first.`}
        />
        {data.eventName ? (
          <EmptyState
            icon="play"
            title="The album is not ready"
            detail={`The reveal show appears after the event has tracks. Start the event and open ${mode === "Queue" ? "the queue" : "a round"} first.`}
            action={
              <Button
                variant="primary"
                actionId="open-event-setup"
                onClick={() => onAction("Open Mission control")}
              >
                Open Mission control
              </Button>
            }
          />
        ) : (
          <NoEventState onOpenSetup={() => onAction("Open event setup")} />
        )}
      </div>
    );
  }

  return (
    <div className={`view reveal-view${streamSafe ? " reveal-view--safe" : ""}`}>
      <header className="reveal-header">
        <div>
          <h1 tabIndex={-1}>Reveal show</h1>
          <p className="lede">
            {data.published
              ? "The reveal is published. Names, titles, credits, and comments are public in the reveal channel."
              : "Check titles, credits, comments, and audio before you publish. Nothing is public yet."}
          </p>
        </div>
        <div className="reveal-header__actions">
          {/* One icon, one meaning: a check for published, a lock for not yet
              public, an eye for names. */}
          <StatusChip
            tone={data.published ? "muted" : "warn"}
            icon={data.published ? "check" : "lock"}
          >
            {data.published ? "Published" : "Not published"}
          </StatusChip>
          {/* The state stays on screen in both modes: the chip says what the
              room can read, and the toggle says what the next click does. */}
          <StatusChip tone={streamSafe ? "muted" : "warn"} icon={streamSafe ? "eye-off" : "eye"}>
            {streamSafe ? "Names hidden" : "Names visible"}
          </StatusChip>
          <span id="stream-safe-help" className="visually-hidden">
            {streamSafe
              ? "Participant names are hidden on this screen."
              : "Participant names are visible on this screen."}
          </span>
          <Button
            variant="secondary"
            icon={streamSafe ? "eye" : "eye-off"}
            readOnlyAllowed
            describedBy="stream-safe-help"
            onClick={() => {
              if (streamSafe) {
                setConfirmStreamOff(true);
              } else {
                onStreamSafeChange(true);
              }
            }}
          >
            {streamSafe ? "Show names" : "Hide names"}
          </Button>
          <Button variant="secondary" icon="download" readOnlyAllowed onClick={onExport}>
            Export ZIP
          </Button>
          {!data.published ? (
            <Button
              variant="primary"
              actionId="publish-reveal"
              icon="play"
              onClick={() => setConfirmPublish(true)}
              disabled={
                publishBlocked.length > 0 || queueNotStarted || !canPublishState || noRevealChannel
              }
              describedBy={
                publishBlocked.length > 0
                  ? "publish-blockers"
                  : noRevealChannel
                    ? "reveal-channel-gate"
                    : queueNotStarted
                      ? "reveal-queue-gate"
                      : !canPublishState
                        ? "reveal-round-gate"
                        : undefined
              }
            >
              Publish reveal
            </Button>
          ) : null}
        </div>
      </header>

      {roundsRemain ? (
        event?.mode === "Queue" ? (
          // D-124/D-126: the queue gate is true while an offer or turn still
          // blocks the reveal, and it names the tracks that are still out.
          // Stop sits in this banner, above the long list (R7 #12).
          publishBlocked.length > 0 || queueStopped || canStopQueue || queueNotStarted ? (
            <div
              className="reveal-gate"
              id={queueNotStarted ? "reveal-queue-gate" : undefined}
              role="status"
            >
              <Icon name="clock" size={16} />
              <span>
                {queueNotStarted
                  ? "Preview. The queue has not started. You can check titles and credits now."
                  : queuePaused
                    ? `Preview. The event is paused${
                        queueStopped ? " and the queue is stopped" : ""
                      }, so every deadline waits. Resume the event in Mission control.`
                    : queueStopped
                      ? blockedCount > 0
                        ? `Preview. The queue is stopped. ${countOf(blockedCount, "track")} ${
                            blockedCount === 1 ? "is" : "are"
                          } still out; the list below names ${
                            blockedCount === 1 ? "it" : "each one"
                          }. Publish opens when the last open turn ends.`
                        : "Preview. The queue is stopped. You can publish when you are ready."
                      : `Preview. The queue is still running. ${countOf(
                          blockedCount,
                          "track",
                        )} ${blockedCount === 1 ? "is" : "are"} still out; the list below names ${
                          blockedCount === 1 ? "it" : "each one"
                        }. Publish opens when the queue is done, or when you stop it.`}
              </span>
              {canStopQueue ? (
                <Button
                  variant="danger"
                  actionId="stop-queue"
                  icon="stop"
                  onClick={() => setConfirmStopQueue(true)}
                >
                  Stop the queue
                </Button>
              ) : null}
            </div>
          ) : null
        ) : (
          <p
            className="reveal-gate"
            role="status"
            id={canPublishState ? undefined : "reveal-round-gate"}
          >
            <Icon name="clock" size={16} />
            {event?.phase === "paused"
              ? "Preview. The event is paused, so every deadline waits. Resume it in Mission control."
              : event?.phase === "exchange-round"
                ? `Preview. Round ${Math.max(1, event?.round ?? 1)} of ${event?.totalRounds ?? "?"} is still running. You can check titles and credits now.`
                : event?.phase === "seed-round"
                  ? "Preview. Round 1 is open and people are joining. You can check titles and credits now."
                  : event?.phase === "between-rounds"
                    ? `Preview. Round ${event.round} is complete. Open the next round from Mission control. You can check titles and credits now.`
                    : event?.phase === "rounds-complete"
                      ? "Preview. Every round is complete. Publish when you are ready."
                      : "Preview. Finish the setup and open the first round. You can check titles and credits now."}
          </p>
        )
      ) : !data.published && publishBlocked.length > 0 ? (
        <p className="reveal-gate" role="status">
          <Icon name="clock" size={16} />
          {blockedTurns > 0
            ? `${countOf(blockedTurns, "track")} still ${
                blockedTurns === 1 ? "needs" : "need"
              } a decision; marked in the album.`
            : mode === "Queue"
              ? "You can publish when the queue is done."
              : "You can publish when every round is done."}
        </p>
      ) : null}

      {!data.published && noRevealChannel ? (
        <p className="reveal-gate" role="status" id="reveal-channel-gate">
          <Icon name="alert" size={16} />
          Map the reveal channel in Settings before you publish.
        </p>
      ) : null}

      {!data.published && channelWarning ? (
        <p className="reveal-gate" role="status">
          <Icon name="alert" size={16} />
          {channelWarning}
        </p>
      ) : null}

      {data.published ? (
        <div className="reveal-gate reveal-gate--done" role="status">
          <Icon name="check" size={16} />
          <span>
            {revealChannelName
              ? `The album is in #${revealChannelName}.`
              : "The album is in the reveal channel."}
          </span>
          <Button variant="secondary" onClick={() => onAction("Back to mission control")}>
            Back to mission control
          </Button>
        </div>
      ) : null}

      {!data.published && event?.mode === "Queue" && queue?.titlesDueAt ? (
        <p className="field-help" role="status">
          <Icon name="clock" size={16} />
          {titlesPassed
            ? ` The title window ended ${formatInstant(queue.titlesDueAt, event.hostTimezone)}. ${
                publishBlocked.length === 0
                  ? "You can name any remaining track in Host tools, or publish."
                  : "You can name any remaining track in Host tools. Publish opens when the last open turn ends."
              }`
            : queuePaused
              ? " The title window waits until you resume the event in Mission control."
              : ` Final editors can name tracks until ${formatInstant(
                  queue.titlesDueAt,
                  event.hostTimezone,
                )}. You can name any remaining track in Host tools.`}
        </p>
      ) : null}

      {streamSafe ? (
        <p className="reveal-safe-note" role="status">
          <Icon name="shield" size={16} />
          {data.published
            ? " Names are hidden on this screen only. Titles and “Seed owner” stay visible."
            : ` Names are hidden on this screen only. Titles and “Seed owner” stay visible. The published reveal keeps every name and credit. Comment text is shown as written.${
                publishBlocked.length > 0 || !canPublishState || queueNotStarted || noRevealChannel
                  ? ""
                  : " Publishing stays available."
              }`}
        </p>
      ) : data.published ? null : (
        // A published reveal says so in the header; no second notice.
        <p className="reveal-names-note" role="status">
          <span>
            {data.published
              ? "Names are shown on this screen."
              : "Participant names and the host tools are visible on this screen."}
          </span>
        </p>
      )}

      <div className="reveal-layout">
        <p className="visually-hidden" role="status">
          Showing {selected ? label(selected) : "Untitled track"}, position{" "}
          {selected?.position ?? 1} of {data.album.length}.
        </p>
        <nav className="card reveal-album" aria-label="Album order">
          <div className="card__header">
            <h2>Album</h2>
            <span className="card__meta">{countOf(data.album.length, "track")}</span>
          </div>
          <ol className="reveal-album__list" role="list">
            {data.album.map((track, index) => {
              const blocked = blockedCodes.has(track.trackCode);
              return (
                <li key={track.trackCode}>
                  <button
                    type="button"
                    data-read-only-allowed
                    ref={(node) => {
                      albumItems.current[index] = node;
                    }}
                    className={`reveal-album__item${
                      track.trackCode === selected?.trackCode ? " reveal-album__item--current" : ""
                    }`}
                    aria-current={track.trackCode === selected?.trackCode ? "true" : undefined}
                    title={label(track)}
                    tabIndex={index === Math.min(albumFocus, data.album.length - 1) ? 0 : -1}
                    onClick={() => {
                      setAlbumFocus(index);
                      setSelectedCode(track.trackCode);
                      resetCommentDraft();
                    }}
                    onKeyDown={(event) => {
                      const step =
                        event.key === "ArrowDown"
                          ? 1
                          : event.key === "ArrowUp"
                            ? -1
                            : event.key === "Home"
                              ? 0
                              : event.key === "End"
                                ? 0
                                : null;
                      if (step === null) {
                        return;
                      }
                      event.preventDefault();
                      focusAlbum(
                        event.key === "Home"
                          ? 0
                          : event.key === "End"
                            ? data.album.length - 1
                            : index + step,
                      );
                    }}
                  >
                    <span className="reveal-album__position">
                      {String(track.position).padStart(2, "0")}
                    </span>
                    <span className="reveal-album__title">
                      {/* An untitled track keeps its code, so two seeds never
                        read the same in the album list (MSW-262). */}
                      <strong>{label(track)}</strong>
                      <span>
                        {streamSafe ? "Seed owner" : track.seedOwnerName} ·{" "}
                        {countOf(track.stats.edits, "edit")}
                      </span>
                    </span>
                    {data.published ? (
                      <Icon name="arrow-right" size={15} />
                    ) : (
                      <span
                        className={`reveal-album__mark reveal-album__mark--${
                          blocked ? "blocked" : "ready"
                        }`}
                      >
                        <Icon name={blocked ? "alert" : "check"} size={15} />
                        <span className="visually-hidden">{blocked ? "Blocked" : "Ready"}</span>
                      </span>
                    )}
                  </button>
                </li>
              );
            })}
          </ol>
        </nav>

        {selected ? (
          <article className="reveal-detail" aria-labelledby="reveal-track-title">
            <div className="card reveal-track-head">
              <div>
                <p className="eyebrow">
                  Track {selected.position} of {data.album.length}
                </p>
                <h2 id="reveal-track-title">{label(selected)}</h2>
                <p className="reveal-track-code">
                  Seeded by {roleFor(selected.seedOwnerId, selected.seedOwnerName)}
                </p>
              </div>
              <dl className="reveal-stats">
                <div>
                  <dt>Edits</dt>
                  <dd>{selected.stats.edits}</dd>
                </div>
                <div>
                  <dt>Fill-ins</dt>
                  <dd>{selected.stats.fillIns}</dd>
                </div>
                <div>
                  <dt>Empty spots</dt>
                  <dd>{selected.stats.skips}</dd>
                </div>
                <div>
                  <dt>People</dt>
                  <dd>{selected.stats.contributors}</dd>
                </div>
              </dl>
            </div>

            <section className="card" aria-labelledby="reveal-audio-title">
              <div className="card__header">
                <h2 id="reveal-audio-title">Listen</h2>
                {previewAvailable ? (
                  <span className="card__meta">Seed and {lastWord.toLowerCase()} version</span>
                ) : null}
              </div>
              {/* One note for the section, never one per box: a box with
                  nothing in it reads as a broken player. */}
              {!previewAvailable && (seedVersion || finalVersion) ? (
                <p className="muted">
                  {audio && !audio.available
                    ? "Install openmpt123 (or use the bundled copy) for preview."
                    : "No audio preview is available here."}
                </p>
              ) : null}
              {previewAvailable ? (
                <div className="reveal-audio-grid">
                  {/* AudioPlayer shows its own capability note only when a
                      preview fails. A missing preview shows no frame. */}
                  {seedVersion ? (
                    <AudioPlayer
                      label={mode === "Queue" ? "Seed" : "Seed (Round 1)"}
                      version={seedVersion}
                      audio={audio}
                      name={roleFor(seedVersion.holderId, seedVersion.holderName)}
                    />
                  ) : null}
                  {finalVersion ? (
                    <AudioPlayer
                      label={lastWord}
                      version={finalVersion}
                      audio={audio}
                      name={roleFor(finalVersion.holderId, finalVersion.holderName)}
                    />
                  ) : null}
                </div>
              ) : null}
            </section>

            <section className="card" aria-labelledby="reveal-lineage-title">
              <div className="card__header">
                <h2 id="reveal-lineage-title">Versions</h2>
                <span className="card__meta">{countOf(selected.versions.length, "version")}</span>
              </div>
              <ol className="reveal-lineage" role="list">
                {selected.versions.map((version) => (
                  <li key={version.fileId}>
                    <span className="reveal-lineage__dot" aria-hidden="true" />
                    <div>
                      <strong>
                        {version.extraMaterial
                          ? "Extra material"
                          : version.role === "seed"
                            ? "Seed"
                            : "Edit"}{" "}
                        · v{version.version}
                      </strong>
                      <span>
                        {roleFor(version.holderId, version.holderName)}
                        {version.round !== null
                          ? ` · ${cycleLabel(mode ?? "Classic", version.round)}`
                          : ""}
                        {version.extraMaterial ? " · kept as a B-side" : ""}
                        {version.finalVersion ? ` · ${lastWord}` : ""}
                        {version.late ? " · late" : ""}
                      </span>
                      <VersionSummary summary={version.summary} showNames={!streamSafe} />
                      {version.role === "edit" && !version.extraMaterial ? (
                        <Button
                          variant="quiet"
                          icon="play"
                          readOnlyAllowed
                          ariaLabel={`Compare before/after, v${version.version}`}
                          onClick={() => setCompareKey(`${selected.trackCode}:${version.version}`)}
                        >
                          Compare before/after
                        </Button>
                      ) : null}
                    </div>
                    <span className="reveal-lineage__kind">.{version.extension}</span>
                  </li>
                ))}
                {selected.credits
                  .filter((credit) => credit.status !== "Submitted")
                  .map((credit) => (
                    <li key={`gap-${credit.round}`} className="reveal-lineage__gap">
                      <span
                        className="reveal-lineage__dot reveal-lineage__dot--gap"
                        aria-hidden="true"
                      />
                      <div>
                        <strong>Empty spot · no edit</strong>
                        <span>
                          {cycleLabel(mode ?? "Classic", credit.round)} · the pair is anonymous
                        </span>
                      </div>
                      <span className="reveal-lineage__kind">No file</span>
                    </li>
                  ))}
              </ol>
            </section>

            <section className="card" aria-labelledby="reveal-credits-title">
              <div className="card__header">
                <h2 id="reveal-credits-title">Credits</h2>
                <span className="card__meta">
                  Seed owner and every {mode === "Queue" ? "step" : "round"}
                </span>
              </div>
              <ol className="reveal-credits" role="list">
                <li className="reveal-credits__seed">
                  <span>Seed</span>
                  <strong>{roleFor(selected.seedOwnerId, selected.seedOwnerName)}</strong>
                  <span className="badge">Original track</span>
                </li>
                {selected.credits.map((credit, index) => (
                  <li key={`${credit.round}-${index}`}>
                    <span>{cycleLabel(mode ?? "Classic", credit.round)}</span>
                    <strong>
                      {credit.status === "Submitted"
                        ? roleFor(credit.participantId, credit.displayName)
                        : "No edit"}
                    </strong>
                    <span className="reveal-credits__marks">
                      {credit.fillIn ? <span className="badge badge--info">Fill-in</span> : null}
                      {credit.status !== "Submitted" ? (
                        <span className="badge">Empty spot</span>
                      ) : null}
                    </span>
                  </li>
                ))}
              </ol>
            </section>

            <section className="card" aria-labelledby="reveal-comments-title">
              <div className="card__header">
                <h2 id="reveal-comments-title" tabIndex={-1}>
                  Comments and answers
                </h2>
                <span className="card__meta">{countOf(selected.comments.length, "comment")}</span>
              </div>
              {selected.comments.length === 0 ? (
                <p className="muted">No comments or questionnaire answers for this track.</p>
              ) : (
                <ul className="reveal-comments" role="list">
                  {selected.comments.map((comment) => (
                    <li key={comment.id}>
                      <div>
                        <strong>{roleFor(comment.participantId, comment.authorName)}</strong>
                        <span className="badge">
                          {comment.kind === "questionnaire" ? "Questionnaire" : "Comment"}
                        </span>
                      </div>
                      <p>{comment.body}</p>
                      {previewOnly ? (
                        <Button
                          variant="quiet"
                          icon="eye-off"
                          ariaLabel={`Redact the comment by ${roleFor(
                            comment.participantId,
                            comment.authorName,
                          )}`}
                          onClick={() => setRedactTarget(comment)}
                        >
                          Redact
                        </Button>
                      ) : null}
                    </li>
                  ))}
                </ul>
              )}
            </section>

            {previewOnly && toolsOpen ? (
              <section className="card" aria-labelledby="reveal-tools-title">
                <div className="card__header">
                  <h2 id="reveal-tools-title">Host tools</h2>
                  <span className="card__meta">Before publish only</span>
                </div>
                <div className="reveal-tools">
                  <form
                    className="reveal-tool"
                    onSubmit={(event) => {
                      event.preventDefault();
                      void saveTitle();
                    }}
                  >
                    <label htmlFor="reveal-title">Track title</label>
                    <div className="reveal-tool__row">
                      <input
                        id="reveal-title"
                        data-field="reveal-title"
                        className="input"
                        value={titleDraft}
                        maxLength={80}
                        placeholder="Name the final track"
                        aria-describedby="reveal-title-limit"
                        onChange={(event) => setTitleDraft(event.target.value)}
                      />
                      <Button
                        variant="secondary"
                        type="submit"
                        disabled={titleDraft.trim().length === 0}
                      >
                        Save title
                      </Button>
                    </div>
                    <span id="reveal-title-limit" className="reveal-tool__hint">
                      Up to 80 characters. The host can change this until the reveal.
                    </span>
                  </form>
                  <form
                    className="reveal-tool"
                    onSubmit={(event) => {
                      event.preventDefault();
                      void saveComment();
                    }}
                  >
                    <fieldset className="reveal-tool__fieldset">
                      <legend>Add a comment or answer</legend>
                      <div className="reveal-tool__row">
                        <div className="reveal-tool__pair">
                          <label htmlFor="comment-author">Author</label>
                          <select
                            id="comment-author"
                            data-field="comment-author"
                            className="input"
                            value={commentAuthor}
                            onChange={(event) => setCommentAuthor(event.target.value)}
                          >
                            <option value="" disabled>
                              Choose a person
                            </option>
                            <option value={HOST_COMMENT_AUTHOR}>Host (you)</option>
                            {commentChoices.map((person) => (
                              <option key={person.id} value={person.id}>
                                {roleFor(person.id, person.name)}
                              </option>
                            ))}
                          </select>
                        </div>
                        <div className="reveal-tool__pair">
                          <label htmlFor="comment-kind">Kind</label>
                          <select
                            id="comment-kind"
                            data-field="comment-kind"
                            className="input"
                            value={commentKind}
                            onChange={(event) => setCommentKind(event.target.value)}
                          >
                            <option value="comment">Comment</option>
                            <option value="questionnaire">Questionnaire answer</option>
                          </select>
                        </div>
                      </div>
                      <label htmlFor="reveal-comment">Comment or answer</label>
                      <textarea
                        id="reveal-comment"
                        data-field="reveal-comment"
                        className="input"
                        rows={3}
                        maxLength={1000}
                        value={commentBody}
                        placeholder="Add the quote or answer for this track"
                        aria-describedby="reveal-comment-limit"
                        onChange={(event) => setCommentBody(event.target.value)}
                      />
                      <span id="reveal-comment-limit" className="reveal-tool__hint">
                        Up to 1,000 characters. Redact it before the reveal if it must not appear.
                      </span>
                      <Button
                        variant="secondary"
                        type="submit"
                        disabled={
                          commentBody.trim().length === 0 ||
                          commentAuthor.length === 0 ||
                          !commentAuthorValid
                        }
                        describedBy={!commentAuthorValid ? "reveal-comment-author-help" : undefined}
                      >
                        Add comment
                      </Button>
                      {!commentAuthorValid ? (
                        <span id="reveal-comment-author-help" className="reveal-tool__hint">
                          Choose a person on this track, or the host.
                        </span>
                      ) : null}
                    </fieldset>
                  </form>
                </div>
              </section>
            ) : null}
          </article>
        ) : null}
      </div>

      {publishBlocked.length > 0 ? (
        <section
          className="card reveal-blockers"
          id="publish-blockers"
          aria-labelledby="publish-blockers-title"
        >
          <div className="card__header">
            <h2 id="publish-blockers-title" tabIndex={-1}>
              {event?.mode === "Queue" ? "Tracks to resolve" : "Turns to resolve"}
            </h2>
            <span className="card__meta">{blockedMeta}</span>
          </div>
          <ul className="publish-blockers" role="list">
            {orderedBlockers
              .filter((blocked) => blocked.trackCode)
              .map((blocked) => {
                const decision = decisionFor(blocked);
                const extensionLimit = (decision?.extensionsUsed ?? 0) >= 2;
                return (
                  <li key={blocked.trackCode} className="publish-blocker">
                    <span className="publish-blocker__text">
                      {maskBlocker(shortBlocker(blocked.message))}
                    </span>
                    {blocked.trackCode ? (
                      <span className="publish-blocker__actions">
                        <Button variant="quiet" onClick={() => onGoToMission(blocked)}>
                          Fix this turn
                        </Button>
                        {decision ? (
                          <>
                            {/* A select ran on change: arrow keys could
                                extend a turn. The split button needs a press
                                and offers the length in its own menu. */}
                            <SplitButton
                              actionId="extend-turn-deadline"
                              label={(hours) => `Extend ${countOf(hours, "hour")}`}
                              consequence={(hours) =>
                                `The deadline moves ${countOf(hours, "hour")}. Nothing is marked missed.`
                              }
                              menuConsequence="The deadline moves by the length you choose. Nothing is marked missed."
                              onChoose={(hours) => onDecision?.(decision, "extend", hours)}
                              variant="quiet"
                              icon="clock"
                              disabled={extensionLimit}
                              help={
                                extensionLimit ? "A turn can be extended 2 times only." : undefined
                              }
                            />
                            <Button variant="quiet" onClick={() => setMissTarget(decision)}>
                              Mark missed…
                            </Button>
                            <Button variant="quiet" onClick={() => onDecision?.(decision, "wait")}>
                              Keep waiting
                            </Button>
                          </>
                        ) : null}
                      </span>
                    ) : null}
                  </li>
                );
              })}
          </ul>
          {orderedBlockers
            .filter((blocked) => !blocked.trackCode)
            .map((blocked) => (
              <p key={blocked.message} className="reveal-blockers__round">
                {maskBlocker(shortBlocker(blocked.message))}{" "}
                <Button variant="secondary" onClick={() => onGoToMission(blocked)}>
                  Go to mission control
                </Button>
              </p>
            ))}
        </section>
      ) : null}

      {compareKey && selected ? (
        <CompareDialog
          title="Compare before and after"
          turns={compareTurns([selected])}
          initialKey={compareKey}
          roundLabel={(index) =>
            index === null ? "Round 1" : cycleLabel(mode ?? "Classic", index)
          }
          onClose={() => setCompareKey(null)}
        />
      ) : null}
      {missTarget ? (
        <Dialog
          title="Mark the turn missed?"
          initialFocusId="reveal-miss-cancel"
          onClose={() => setMissTarget(null)}
          footer={
            <>
              <Button id="reveal-miss-cancel" variant="quiet" onClick={() => setMissTarget(null)}>
                Keep waiting
              </Button>
              <Button
                variant="danger"
                actionId="mark-turn-missed"
                onClick={() => {
                  const decision = missTarget;
                  setMissTarget(null);
                  onDecision?.(decision, "missed");
                }}
              >
                Mark missed
              </Button>
            </>
          }
        >
          <p>
            Missed turn: {streamSafe ? "this person" : (missTarget.holderName ?? "this person")}{" "}
            never gets this track again;{" "}
            {mode === "Queue"
              ? queueStopped
                ? "the queue is stopped, so the track stays out."
                : "it goes back to the queue."
              : event?.fillInFlow === "host_appoints"
                ? "it becomes an empty spot until you choose a fill-in, or pass the track on unchanged."
                : "it moves on unchanged or to someone who will take it."}{" "}
            This cannot be undone.
          </p>
        </Dialog>
      ) : null}

      {confirmStreamOff ? (
        <Dialog
          title="Show names on screen?"
          initialFocusId="stream-off-cancel"
          onClose={() => setConfirmStreamOff(false)}
          footer={
            <>
              <Button
                id="stream-off-cancel"
                variant="secondary"
                readOnlyAllowed
                onClick={() => setConfirmStreamOff(false)}
              >
                Cancel
              </Button>
              {/* Showing names is passive and reversible, so it warns
                  instead of taking the danger tone that Publish and Redact
                  keep. */}
              <Button
                variant="warn"
                actionId="show-names"
                readOnlyAllowed
                onClick={() => {
                  onStreamSafeChange(false);
                  setConfirmStreamOff(false);
                }}
              >
                Show names
              </Button>
            </>
          }
        >
          <p>
            {data.published
              ? "Participant names become visible to the stream. This is the published reveal."
              : "Participant names become visible. Show them only when the screen is not shared."}
          </p>
        </Dialog>
      ) : null}

      {confirmStopQueue && canStopQueue && onStopQueue ? (
        <StopQueueDialog
          tracksOut={publishBlocked.length}
          paused={queuePaused}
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

      {confirmPublish ? (
        <PublishDialog
          album={data.album}
          blockers={publishBlocked}
          posts={data.posts}
          maskPosts={streamSafe}
          names={{ owners: albumOwners, people: albumPeople, hidden: streamSafe }}
          pendingLateSeeds={pendingLateSeeds}
          albumBytes={data.albumBytes ?? null}
          uploadLimit={data.uploadLimit ?? null}
          mode={mode ?? "Classic"}
          channelWarning={channelWarning}
          channelMissing={noRevealChannel}
          onSetTitle={onSetTitle}
          onPublish={publish}
          onClose={() => setConfirmPublish(false)}
          onReviewTurns={reviewBlockers}
        />
      ) : null}

      {redactTarget ? (
        <Dialog
          title="Redact this comment?"
          initialFocusId="redact-cancel"
          onClose={() => setRedactTarget(null)}
          footer={
            <>
              <Button id="redact-cancel" variant="secondary" onClick={() => setRedactTarget(null)}>
                Cancel
              </Button>
              <Button
                variant="danger"
                actionId="redact-comment"
                className="dialog__danger-action"
                onClick={() => void confirmRedact()}
              >
                Redact comment
              </Button>
            </>
          }
        >
          <p>
            The comment will not appear in the reveal, the presenter, or the album package. This
            cannot be undone.
          </p>
          <p className="dialog__meta">“{redactTarget.body}”</p>
        </Dialog>
      ) : null}
    </div>
  );
}

/** The row states the turn; the menu states the choices. */
function AudioPlayer({
  label,
  version,
  audio,
  name,
}: {
  label: string;
  version: RevealVersion;
  audio?: AudioStatus;
  name: string;
}) {
  const url = previewUrl(version.fileId);
  const noteId = useId();
  const [failed, setFailed] = useState(false);
  return (
    <div className="reveal-audio">
      <div className="reveal-audio__head">
        <strong>{label}</strong>
        <span>
          v{version.version} · {name}
        </span>
      </div>
      {audio && !audio.available ? (
        <p className="muted">Install openmpt123 (or use the bundled copy) for preview.</p>
      ) : url ? (
        <>
          <audio
            controls
            preload="none"
            src={url}
            aria-label={`${label} audio preview, version ${version.version}, ${name}`}
            aria-describedby={noteId}
            onError={() => setFailed(true)}
          />
          <span id={noteId} className="reveal-audio__note">
            Preview clip, up to 2 minutes.
          </span>
          {failed ? (
            <span className="reveal-audio__error" role="alert">
              Audio preview needs openmpt123. The album export has the full files.
            </span>
          ) : null}
        </>
      ) : null}
      <span className="reveal-audio__kind">.{version.extension}</span>
    </div>
  );
}

function useParticipants(data: RevealPackage) {
  return useMemo(() => {
    const found = new Map<string, string>();
    for (const track of data.album) {
      found.set(track.seedOwnerId, track.seedOwnerName);
      for (const credit of track.credits) {
        if (credit.participantId) {
          found.set(credit.participantId, credit.displayName);
        }
      }
      for (const comment of track.comments) {
        if (comment.participantId) {
          found.set(comment.participantId, comment.authorName);
        }
      }
    }
    return Array.from(found, ([id, name]) => ({ id, name })).sort((left, right) =>
      left.name.localeCompare(right.name),
    );
  }, [data]);
}

export function revealInitials(track: RevealAlbumTrack): string {
  return track.title?.slice(0, 2).toUpperCase() ?? String(track.position).padStart(2, "0");
}
