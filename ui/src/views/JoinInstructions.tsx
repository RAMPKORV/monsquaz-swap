import { useEffect, useRef, useState } from "react";
import { Button } from "../components";
import { format, joinInstructions, joinOptions, joinSeedLine, messages } from "../i18n";

/**
 * The exact join text that the card previews and posts. One builder for the
 * card and the phase's top action, so the two can never post different words.
 */
export function joinMessageText({
  formats,
  maxMib,
  openSchedule = false,
  exchangeRounds = 0,
  handoffPolicy = "Strict",
  mode = "Classic",
  botOnline = false,
  hasPack = true,
  seedStep = joinSeedLine(hasPack, mode),
}: {
  formats: string[];
  maxMib: number;
  /** R3 #8: the same step 3 the screen shows; null leaves it out. */
  seedStep?: string | null;
  openSchedule?: boolean;
  exchangeRounds?: number;
  handoffPolicy?: "Strict" | "Flexible";
  mode?: "Classic" | "Queue";
  botOnline?: boolean;
  /** D-117: the event has an uploaded starter pack. */
  hasPack?: boolean;
}): string {
  return [
    joinInstructions(
      formats,
      maxMib,
      mode,
      exchangeRounds,
      handoffPolicy,
      botOnline,
      hasPack,
      seedStep,
    ),
    openSchedule
      ? // D-114, D-125: no participant message promises secrecy in the open
        // schedule. Queue mode shows who edited what so far.
        mode === "Queue"
        ? "Open schedule: this event is not anonymous. Everyone can see who edited which track so far."
        : "Open schedule: this event is not anonymous. Everyone can see who edits which track in each round."
      : "",
  ]
    .filter(Boolean)
    .join("\n\n");
}

export function JoinInstructions({
  formats,
  maxMib,
  closed = false,
  preview = false,
  headingLevel = 2,
  openSchedule = false,
  showOpenBanner = openSchedule,
  exchangeRounds = 0,
  handoffPolicy = "Strict",
  mode = "Classic",
  hasPack = true,
  printSteps = true,
  meta,
  detail = messages.join.detail,
  seedStep = joinSeedLine(hasPack, mode),
  note = null,
  open = true,
  botOnline = false,
  onPost,
  primary = false,
}: {
  formats: string[];
  maxMib: number;
  closed?: boolean;
  preview?: boolean;
  headingLevel?: 2 | 3;
  openSchedule?: boolean;
  showOpenBanner?: boolean;
  exchangeRounds?: number;
  handoffPolicy?: "Strict" | "Flexible";
  mode?: "Classic" | "Queue";
  /** D-117: the event has an uploaded starter pack. */
  hasPack?: boolean;
  /**
   * Print the steps on screen. On while a person can join: the copy action is
   * a secondary shortcut, never the only place for the instructions.
   */
  printSteps?: boolean;
  /** The state word the event gives the card: open, closed, or every seed in. */
  meta?: string;
  /** The line under the title. */
  detail?: string;
  /** Step 3, or null when joining has closed. */
  seedStep?: string | null;
  /** The line that replaces step 3 when intake has closed. */
  note?: string | null;
  /** False when a person can no longer join: the card shows no instruction. */
  open?: boolean;
  /** True when the gateway answers, so retrying would join twice. */
  botOnline?: boolean;
  /** True while this card owns the page's one primary action. */
  primary?: boolean;
  /**
   * MSW-240: post this exact text to the announcement channel through the
   * outbox. Absent when the host cannot post now.
   */
  onPost?: (content: string) => Promise<boolean>;
}) {
  const showSteps = printSteps && open;
  const [status, setStatus] = useState<"idle" | "copied" | "failed" | "posting" | "posted">("idle");
  const [postFailed, setPostFailed] = useState(false);
  const [postAlready, setPostAlready] = useState(false);
  const [showPreview, setShowPreview] = useState(false);
  const timer = useRef<number | null>(null);
  const text = joinMessageText({
    formats,
    maxMib,
    openSchedule,
    exchangeRounds,
    handoffPolicy,
    mode,
    botOnline,
    hasPack,
    seedStep,
  });
  const Heading = headingLevel === 3 ? "h3" : "h2";
  const state =
    meta ?? (preview ? messages.join.preview : closed ? messages.join.closed : messages.join.open);

  useEffect(() => {
    return () => {
      if (timer.current !== null) {
        window.clearTimeout(timer.current);
      }
    };
  }, []);

  async function copy() {
    if (timer.current !== null) {
      window.clearTimeout(timer.current);
      timer.current = null;
    }
    if (!navigator.clipboard) {
      setStatus("failed");
      return;
    }
    try {
      await navigator.clipboard.writeText(text);
      setStatus("copied");
      timer.current = window.setTimeout(() => {
        setStatus("idle");
        timer.current = null;
      }, 2500);
    } catch {
      setStatus("failed");
    }
  }

  return (
    <section className="card join-card" aria-labelledby="join-title">
      <div className="card__header">
        <Heading id="join-title">{messages.join.title}</Heading>
        {state ? <span className="card__meta">{state}</span> : null}
      </div>
      <p>{detail}</p>
      {showOpenBanner ? (
        <div className="banner banner--warn" role="status">
          This event uses an open schedule. It is not anonymous between participants: everyone can
          {mode === "Queue"
            ? " see who edited which track so far."
            : " see who edits which track in each round."}
        </div>
      ) : null}
      {note ? (
        <p className="field-help">{note}</p>
      ) : preview ? (
        <p className="field-help">{messages.join.previewHelp}</p>
      ) : closed ? (
        <p className="field-help">{messages.join.closed}</p>
      ) : null}
      {showSteps ? (
        // R1 #19: the steps speak to participants, so they sit in one quoted
        // message box with a label for the host.
        <blockquote className="join-quote" aria-labelledby="join-quote-label">
          <p className="field-label" id="join-quote-label">
            Copy this to your server
          </p>
          <ol className="join-steps" role="list">
            {/* Plain steps: the numbers carry the order, no bold needed. */}
            <li>
              <p>{messages.join.commandLead}</p>
              <code>{messages.join.command}</code>
              {botOnline ? null : <p>{messages.join.retryShort}</p>}
            </li>
            <li>
              <p>{joinOptions(mode, exchangeRounds, handoffPolicy, hasPack)}</p>
            </li>
            {seedStep ? (
              <li>
                <p>{seedStep}</p>
              </li>
            ) : null}
          </ol>
          <p className="field-help">
            {mode === "Queue" ? messages.join.queueNext : messages.join.next}
          </p>
          <p className="field-help">{messages.join.samePerson}</p>
        </blockquote>
      ) : null}
      {/* The formats stay as the record of what people could send, even when
          joining has closed. */}
      <div className="join-formats">
        <span>{messages.join.formats}</span>
        <ul role="list">
          {formats.map((item) => (
            <li key={item}>
              <code>.{item}</code>
            </li>
          ))}
        </ul>
        <span>{format(messages.join.size, { size: maxMib })}</span>
      </div>
      {/* The steps above are the one printed place; the copied text holds
          them when the card offers the copy action. */}
      <div className="join-actions">
        {!open || !onPost ? null : (
          <Button
            id="post-join-message"
            variant={primary ? "primary" : "secondary"}
            icon="mail"
            disabled={preview || status === "posting" || status === "posted"}
            describedBy="post-join-help"
            onClick={async () => {
              setPostFailed(false);
              setPostAlready(false);
              setStatus("posting");
              try {
                const sent = await onPost(text);
                if (sent) {
                  setStatus("posted");
                } else {
                  // The identical message is already in the channel.
                  setStatus("posted");
                  setPostAlready(true);
                }
              } catch {
                setStatus("idle");
                setPostFailed(true);
              }
            }}
          >
            {status === "posted" ? "Join message posted" : "Post the join message"}
          </Button>
        )}
        {!open ? null : (
          <Button variant="secondary" icon="copy" disabled={preview} onClick={() => void copy()}>
            {messages.join.copy}
          </Button>
        )}
        <span
          className={`join-copied${status === "failed" ? " join-copied--error" : ""}`}
          role="status"
        >
          {postAlready
            ? "The message was already in the announcement channel."
            : postFailed
              ? messages.join.postFailed
              : status === "copied"
                ? messages.join.copied
                : status === "failed"
                  ? messages.join.copyFailed
                  : ""}
        </span>
        {!open || !onPost ? null : (
          <span className="field-help" id="post-join-help">
            {status === "posted"
              ? "The message is in the announcement channel."
              : "Sends this text to the announcement channel for you."}
          </span>
        )}
      </div>
      {!open ? null : (
        <details
          className="join-preview"
          onToggle={(event) => setShowPreview(event.currentTarget.open)}
        >
          <summary>Preview the message</summary>
          {showPreview ? <pre tabIndex={0}>{text}</pre> : null}
        </details>
      )}
      {status === "failed" ? (
        <div className="join-fallback">
          <p>{messages.join.copyFallback}</p>
          <pre tabIndex={0}>{text}</pre>
        </div>
      ) : null}
    </section>
  );
}
