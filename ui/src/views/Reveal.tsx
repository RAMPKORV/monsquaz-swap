import { useEffect, useId, useMemo, useState } from "react";
import {
  Button,
  Dialog,
  EmptyState,
  NoEventState,
  PageHeader,
  Skeleton,
  StatusChip,
} from "../components";
import { Icon } from "../icons";
import { previewUrl } from "../data/client";
import { countOf } from "../i18n";
import { HOST_COMMENT_AUTHOR } from "../types";
import { lateSeedWait } from "./mission/lateSeeds";
import type {
  AudioStatus,
  Decision,
  EventSummary,
  PublishBlocker,
  RevealAlbumTrack,
  RevealComment,
  RevealPackage,
  RevealVersion,
} from "../types";
import { cycleLabel } from "./mission/terms";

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

export function RevealView({
  data,
  streamSafe,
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
  decisions = [],
  onDecision,
  mode,
}: {
  data: RevealPackage;
  streamSafe: boolean;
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
  onPublish: () => Promise<{ published: boolean; blocked: PublishBlocker[] }>;
  onAction: (message: string) => void;
  onExport: () => Promise<void>;
  onGoToMission: (blocker: PublishBlocker) => void;
  decisions?: Decision[];
  onDecision?: (
    decision: Decision,
    action: "extend" | "missed" | "wait",
  ) => void;
  mode?: EventSummary["mode"];
}) {
  const [selectedCode, setSelectedCode] = useState(
    () =>
      new URLSearchParams(window.location.search).get("track") ??
      data.album[0]?.trackCode ??
      "",
  );
  const [confirmStreamOff, setConfirmStreamOff] = useState(false);
  // The engine refuses a reveal while a round is open or still to come. The
  // package says why before the host tries.
  // The package is the single source for the round, the track, and the
  // reason. A demo overlay must never invent a different turn than the
  // sidebar and the album show.
  const [publishBlocked, setPublishBlocked] = useState<PublishBlocker[]>(
    () => data.publishBlockers ?? [],
  );
  const [missTarget, setMissTarget] = useState<Decision | null>(null);
  const [titleDraft, setTitleDraft] = useState("");
  const [commentBody, setCommentBody] = useState("");
  const [commentKind, setCommentKind] = useState("comment");
  const [commentAuthor, setCommentAuthor] = useState("");
  const [confirmPublishRequested, setConfirmPublish] = useState(
    () => new URLSearchParams(window.location.search).get("dialog") === "publish",
  );
  // While publishing is blocked, the banner explains; no dialog opens.
  const confirmPublish = confirmPublishRequested && publishBlocked.length === 0;
  const [redactTarget, setRedactTarget] = useState<RevealComment | null>(() => {
    if (new URLSearchParams(window.location.search).get("dialog") !== "redact") {
      return null;
    }
    const track =
      data.album.find(
        (item) =>
          item.trackCode ===
          new URLSearchParams(window.location.search).get("track"),
      ) ?? data.album[0];
    return track?.comments[0] ?? null;
  });
  const [busy, setBusy] = useState(false);

  const selected =
    data.album.find((track) => track.trackCode === selectedCode) ??
    data.album[0];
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
    return Array.from(found, ([id, name]) => ({ id, name })).sort(
      (left, right) => left.name.localeCompare(right.name),
    );
  }, [selected]);
  // The host is a separate choice, so a host note does not add a second
  // "host" option to the list.
  const commentChoices = (
    trackPeople.length > 0 ? trackPeople : people
  ).filter((person) => person.id !== HOST_COMMENT_AUTHOR);
  const previewOnly = !data.published;
  const untitledTracks = data.album.filter((track) => !track.title?.trim());
  const blockedTurns = publishBlocked.filter(
    (blocked) => blocked.trackCode !== null,
  ).length;
  const decisionFor = (blocked: PublishBlocker) =>
    decisions.find(
      (decision) =>
        decision.trackCode === blocked.trackCode &&
        decision.roundNo === blocked.roundNo,
    );

  useEffect(() => {
    setTitleDraft(selected?.title ?? "");
  }, [selected?.trackCode, selected?.title]);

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
      (entry) =>
        entry.participantId === participantId && entry.status === "Submitted",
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
                (entry) =>
                  entry.participantId === id && entry.status === "Submitted",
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
      await onAddComment(
        selected.trackCode,
        commentAuthor,
        commentKind,
        commentBody,
      );
      setCommentBody("");
      onAction("Comment added to the reveal package.");
    } catch {
      // The app reports the error.
    } finally {
      setBusy(false);
    }
  }

  async function publish() {
    if (busy) {
      return;
    }
    setBusy(true);
    try {
      const result = await onPublish();
      if (!result.published) {
        setPublishBlocked(result.blocked);
        return;
      }
      setPublishBlocked([]);
      setConfirmPublish(false);
      onAction("Reveal published to the reveal channel.");
    } catch {
      // The app reports the error.
    } finally {
      setBusy(false);
    }
  }

  function reviewBlockers() {
    const heading = document.getElementById("publish-blockers-title");
    heading?.scrollIntoView?.({ block: "start" });
    heading?.focus();
  }

  function nameTrack(trackCode: string) {
    setConfirmPublish(false);
    setSelectedCode(trackCode);
    // Wait for the selected track's host tools to render, then focus the
    // title field. The track is already chosen, so nothing is asked again.
    window.setTimeout(() => {
      const field = document.getElementById("reveal-title");
      field?.scrollIntoView?.({ block: "center" });
      field?.focus();
    }, 0);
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
          description={`The host-only presenter appears after the event has tracks. Start the event and open ${mode === "Async" ? "the queue" : "a round"} first.`}
        />
        {data.eventName ? (
          <EmptyState
            icon="sparkles"
            title="The album is not ready"
            detail={`The reveal show appears after the event has tracks. Start the event and open ${mode === "Async" ? "the queue" : "a round"} first.`}
            action={
              <Button
                variant="primary"
                onClick={() => onAction("Open event setup")}
              >
                Open event setup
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
          <StatusChip tone={data.published ? "ok" : "warn"} icon="eye-off">
            {data.published ? "Published" : "Not published"}
          </StatusChip>
          <span id="stream-safe-help" className="visually-hidden">
            Hides participant names for screen sharing.
          </span>
          <Button
            variant="secondary"
            icon={streamSafe ? "eye-off" : "monitor"}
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
          <Button
            variant="secondary"
            icon="download"
            onClick={onExport}
          >
            Export ZIP
          </Button>
          {!data.published ? (
            <Button
              variant="primary"
              icon="sparkles"
              onClick={() => setConfirmPublish(true)}
              disabled={publishBlocked.length > 0}
              describedBy={publishBlocked.length > 0 ? "publish-blockers" : undefined}
            >
              Publish reveal
            </Button>
          ) : null}
        </div>
      </header>

      {!data.published && publishBlocked.length > 0 ? (
        <div className="warning warning--warn">
          <Icon name="clock" size={18} />
          <div>
            <strong>
              {blockedTurns > 0
                ? `${countOf(blockedTurns, "track")} still ${
                    blockedTurns === 1 ? "needs" : "need"
                  } a decision.`
                : mode === "Async"
                  ? "You can publish when the queue is done."
                  : "You can publish when every round is done."}
            </strong>
            <p className="reveal-gate__note">
              Publish stays off until each track is resolved. The tracks are
              listed after the album.
            </p>
            <Button variant="secondary" onClick={reviewBlockers}>
              Review the tracks
            </Button>
          </div>
        </div>
      ) : null}

      {streamSafe ? (
        <p className="reveal-safe-note" role="status">
          <Icon name="shield" size={16} />
          {data.published
            ? " Names are hidden on this screen only. Choose Show names to read the published credits here."
            : " Names are hidden on this screen only. The published reveal keeps every name and credit. Comment text is shown as written. Publishing stays available."}
        </p>
      ) : data.published ? null : (
        // A published reveal says so in the header; no second notice.
        <p className="reveal-names-note" role="status">
          <span>
            {data.published
              ? "Names are shown. Choose Hide names before you share your screen."
              : "Participant names and the host tools are visible. Choose Hide names before you share your screen."}
          </span>
        </p>
      )}

      <div className="reveal-layout">
        <p className="visually-hidden" role="status">
          Showing {selected?.title ?? "Untitled track"}, position{" "}
          {selected?.position ?? 1} of {data.album.length}.
        </p>
        <nav className="card reveal-album" aria-label="Album order">
          <div className="card__header">
            <h2>Album</h2>
            <span className="card__meta">
              {countOf(data.album.length, "track")}
            </span>
          </div>
          <ol className="reveal-album__list" role="list">
            {data.album.map((track) => (
              <li key={track.trackCode}>
                <button
                  type="button"
                  className={`reveal-album__item${
                    track.trackCode === selected?.trackCode
                      ? " reveal-album__item--current"
                      : ""
                  }`}
                  aria-current={
                    track.trackCode === selected?.trackCode ? "true" : undefined
                  }
                  title={track.title ?? "Untitled track"}
                  onClick={() => setSelectedCode(track.trackCode)}
                >
                  <span className="reveal-album__position">
                    {String(track.position).padStart(2, "0")}
                  </span>
                  <span className="reveal-album__title">
                    <strong>{track.title ?? "Untitled track"}</strong>
                    <span>
                      {track.trackCode} ·{" "}
                      {countOf(track.stats.edits, "edit")}
                    </span>
                  </span>
                  <Icon name="arrow-right" size={15} />
                </button>
              </li>
            ))}
          </ol>
        </nav>

        {selected ? (
          <article className="reveal-detail" aria-labelledby="reveal-track-title">
            <div className="card reveal-track-head">
              <div>
                <p className="eyebrow">
                  Track {selected.position} of {data.album.length}
                </p>
                <h2 id="reveal-track-title">
                  {selected.title ?? "Untitled track"}
                </h2>
                <p className="reveal-track-code">
                  {selected.trackCode} · seeded by{" "}
                  {roleFor(selected.seedOwnerId, selected.seedOwnerName)}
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
                  <dt>Gaps</dt>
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
                <span className="card__meta">Seed and final version</span>
              </div>
              <div className="reveal-audio-grid">
                {/* AudioPlayer shows its own capability note only when a
                    preview fails. A missing preview says nothing here. */}
                {seedVersion ? (
                  <AudioPlayer
                    label={mode === "Async" ? "Seed" : "Seed (Round 1)"}
                    version={seedVersion}
                    audio={audio}
                    name={roleFor(seedVersion.holderId, seedVersion.holderName)}
                  />
                ) : null}
                {finalVersion ? (
                  <AudioPlayer
                    label="Final"
                    version={finalVersion}
                    audio={audio}
                    name={roleFor(finalVersion.holderId, finalVersion.holderName)}
                  />
                ) : null}
              </div>
            </section>

            <section className="card" aria-labelledby="reveal-lineage-title">
              <div className="card__header">
                <h2 id="reveal-lineage-title">Versions</h2>
                <span className="card__meta">
                  {countOf(selected.versions.length, "version")}
                </span>
              </div>
              <ol className="reveal-lineage" role="list">
                {selected.versions.map((version) => (
                  <li key={version.fileId}>
                    <span className="reveal-lineage__dot" aria-hidden="true" />
                    <div>
                      <strong>
                        {version.role === "seed" ? "Seed" : "Edit"} · v
                        {version.version}
                      </strong>
                      <span>
                        {roleFor(version.holderId, version.holderName)}
                        {version.round !== null ? ` · ${cycleLabel(mode ?? "Classic", version.round)}` : ""}
                        {version.finalVersion ? " · Final" : ""}
                      </span>
                    </div>
                    <span className="reveal-lineage__kind">
                      .{version.extension}
                    </span>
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
                        <strong>Gap · no edit</strong>
                        <span>{cycleLabel(mode ?? "Classic", credit.round)} · the pair is anonymous</span>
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
                  Seed owner and every {mode === "Async" ? "wave" : "round"}
                </span>
              </div>
              <ol className="reveal-credits" role="list">
                <li className="reveal-credits__seed">
                  <span>Seed</span>
                  <strong>
                    {roleFor(selected.seedOwnerId, selected.seedOwnerName)}
                  </strong>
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
                      {credit.fillIn ? (
                        <span className="badge badge--info">Fill-in</span>
                      ) : null}
                      {credit.status !== "Submitted" ? (
                        <span className="badge">Gap</span>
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
                <span className="card__meta">
                  {countOf(selected.comments.length, "comment")}
                </span>
              </div>
              {selected.comments.length === 0 ? (
                <p className="muted">
                  No comments or questionnaire answers for this track.
                </p>
              ) : (
                <ul className="reveal-comments" role="list">
                  {selected.comments.map((comment) => (
                    <li key={comment.id}>
                      <div>
                        <strong>
                          {roleFor(comment.participantId, comment.authorName)}
                        </strong>
                        <span className="badge">
                          {comment.kind === "questionnaire"
                            ? "Questionnaire"
                            : "Comment"}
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

            {previewOnly ? (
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
                      Up to 80 characters. The host can change this until the
                      reveal.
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
                            className="input"
                            value={commentAuthor}
                            onChange={(event) =>
                              setCommentAuthor(event.target.value)
                            }
                          >
                            <option value="" disabled>
                              Choose a person
                            </option>
                            <option value={HOST_COMMENT_AUTHOR}>
                              Host (you)
                            </option>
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
                            className="input"
                            value={commentKind}
                            onChange={(event) =>
                              setCommentKind(event.target.value)
                            }
                          >
                            <option value="comment">Comment</option>
                            <option value="questionnaire">
                              Questionnaire answer
                            </option>
                          </select>
                        </div>
                      </div>
                      <label htmlFor="reveal-comment">Comment or answer</label>
                      <textarea
                        id="reveal-comment"
                        className="input"
                        rows={3}
                        maxLength={1000}
                        value={commentBody}
                        placeholder="Add the quote or answer for this track"
                        aria-describedby="reveal-comment-limit"
                        onChange={(event) => setCommentBody(event.target.value)}
                      />
                      <span id="reveal-comment-limit" className="reveal-tool__hint">
                        Up to 1,000 characters. Redact it before the reveal if it
                        must not appear.
                      </span>
                      <Button
                        variant="secondary"
                        type="submit"
                        disabled={
                          commentBody.trim().length === 0 ||
                          commentAuthor.length === 0
                        }
                      >
                        Add comment
                      </Button>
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
              Turns to resolve
            </h2>
            <span className="card__meta">
              {blockedTurns > 0
                ? countOf(blockedTurns, "turn")
                : countOf(publishBlocked.length, "turn")}
            </span>
          </div>
          <ul className="publish-blockers" role="list">
            {publishBlocked
              .filter((blocked) => blocked.trackCode)
              .map((blocked) => {
              const decision = decisionFor(blocked);
              return (
                <li key={blocked.message} className="publish-blocker">
                  <span className="publish-blocker__text">
                    {shortBlocker(blocked.message)}
                  </span>
                  {blocked.trackCode ? (
                    <span className="publish-blocker__actions">
                      <Button
                        variant="quiet"
                        onClick={() => onGoToMission(blocked)}
                      >
                        Fix this turn
                      </Button>
                      {decision ? (
                        <select
                          className="input publish-blocker__menu"
                          aria-label={`More actions for ${blocked.trackCode}`}
                          value=""
                          onChange={(event) => {
                            const action = event.target.value;
                            if (action === "missed") {
                              setMissTarget(decision);
                            } else if (action === "extend" || action === "wait") {
                              onDecision?.(decision, action);
                            }
                          }}
                        >
                          <option value="" disabled>
                            More actions
                          </option>
                          <option value="extend">Extend 6 hours</option>
                          <option value="missed">Mark missed…</option>
                          <option value="wait">Keep waiting</option>
                        </select>
                      ) : null}
                    </span>
                  ) : null}
                </li>
              );
            })}
          </ul>
          {publishBlocked
            .filter((blocked) => !blocked.trackCode)
            .map((blocked) => (
              <p key={blocked.message} className="reveal-blockers__round">
                {blocked.message}{" "}
                <Button variant="secondary" onClick={() => onGoToMission(blocked)}>
                  Go to mission control
                </Button>
              </p>
            ))}
        </section>
      ) : null}

      {missTarget ? (
        <Dialog
          title="Mark the turn missed?"
          initialFocusId="reveal-miss-cancel"
          onClose={() => setMissTarget(null)}
          footer={
            <>
              <Button
                id="reveal-miss-cancel"
                variant="quiet"
                onClick={() => setMissTarget(null)}
              >
                Keep waiting
              </Button>
              <Button
                variant="danger"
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
            Missed turn: {missTarget.holderName ?? "this person"} never gets
            this track again;{" "}
            {mode === "Async"
              ? "it goes back to the queue."
              : "it moves on unchanged or to a fill-in."}{" "}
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
                onClick={() => setConfirmStreamOff(false)}
              >
                Cancel
              </Button>
              <Button
                variant="danger"
                className="dialog__danger-action"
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

      {confirmPublish ? (
        <Dialog
          title="Publish the reveal?"
          initialFocusId="publish-cancel"
          onClose={() => setConfirmPublish(false)}
          footer={
            <>
              <Button
                id="publish-cancel"
                variant="secondary"
                onClick={() => setConfirmPublish(false)}
              >
                Cancel
              </Button>
              <Button
                variant="danger"
                className="dialog__danger-action"
                onClick={() => void publish()}
              >
                Publish reveal
              </Button>
            </>
          }
        >
          <p>
            The bot publishes every title, name, credit, and comment in the
            reveal channel. This ends anonymity and cannot be undone.
          </p>
          {(data.posts?.length ?? 0) > 0 ? (
            <div className="reveal-publish__post">
              <h3>What the bot posts</h3>
              {streamSafe ? (
                <p className="dialog__meta">
                  The post names every track, seed owner, and editor. Choose
                  Show names to read it.
                </p>
              ) : (
                data.posts!.map((post, index) => (
                  <pre key={index} tabIndex={0}>
                    {post}
                  </pre>
                ))
              )}
            </div>
          ) : null}
          {untitledTracks.length > 0 ? (
            <div className="reveal-publish__untitled">
              <p>
                <strong>
                  {countOf(untitledTracks.length, "track")}{" "}
                  {untitledTracks.length === 1 ? "has" : "have"} no title.
                </strong>{" "}
                {untitledTracks.length === 1 ? "It publishes" : "Each publishes"}{" "}
                as “Untitled track”.
              </p>
              {streamSafe ? (
                <p className="dialog__meta">
                  Choose Show names to name them before you publish.
                </p>
              ) : (
                <ul className="reveal-publish__fixes" role="list">
                  {untitledTracks.map((track) => (
                    <li key={track.trackCode}>
                      <span>
                        Track {track.position} · {track.trackCode}
                      </span>
                      <Button
                        variant="quiet"
                        onClick={() => nameTrack(track.trackCode)}
                      >
                        Name this track
                      </Button>
                    </li>
                  ))}
                </ul>
              )}
            </div>
          ) : null}
          {pendingLateSeeds > 0 ? (
            <p className="dialog__meta">
              {lateSeedWait(pendingLateSeeds)} Resolve them in mission control
              before you publish.
            </p>
          ) : null}
          <p className="dialog__meta">
            The album has {countOf(data.album.length, "track")}. Check every
            comment first.{" "}
            <button
              type="button"
              className="link-button"
              onClick={() => {
                setConfirmPublish(false);
                // Focus moves after the dialog has closed and given focus back.
                window.setTimeout(() => {
                  const heading = document.getElementById("reveal-comments-title");
                  heading?.scrollIntoView?.({ block: "start" });
                  heading?.focus();
                }, 0);
              }}
            >
              Open comments
            </button>
          </p>
        </Dialog>
      ) : null}

      {redactTarget ? (
        <Dialog
          title="Redact this comment?"
          initialFocusId="redact-cancel"
          onClose={() => setRedactTarget(null)}
          footer={
            <>
              <Button
                id="redact-cancel"
                variant="secondary"
                onClick={() => setRedactTarget(null)}
              >
                Cancel
              </Button>
              <Button
                variant="danger"
                className="dialog__danger-action"
                onClick={() => void confirmRedact()}
              >
                Redact comment
              </Button>
            </>
          }
        >
          <p>
            The comment will not appear in the reveal, the presenter, or the
            album package. This cannot be undone.
          </p>
          <p className="dialog__meta">“{redactTarget.body}”</p>
        </Dialog>
      ) : null}
    </div>
  );
}

/** The row states the turn; the menu states the choices. */
function shortBlocker(message: string): string {
  return message.replace(
    / Mark the turn missed, extend the deadline, or keep waiting\.$/,
    "",
  );
}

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
        <p className="muted">
          Install openmpt123 (or use the bundled copy) for preview.
        </p>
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
              Audio preview needs openmpt123. The album export has the full
              files.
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
  return track.title?.slice(0, 2).toUpperCase() ?? track.trackCode.slice(0, 2);
}
