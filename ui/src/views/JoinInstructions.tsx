import { useEffect, useRef, useState } from "react";
import { Button } from "../components";
import { format, joinInstructions, joinOptions, messages } from "../i18n";
import { localZone } from "../format";

export function JoinInstructions({
  formats,
  maxMib,
  exampleTimezone,
  closed = false,
  preview = false,
  headingLevel = 2,
  openSchedule = false,
  showOpenBanner = openSchedule,
  exchangeRounds = 0,
  handoffPolicy = "Strict",
  mode = "Classic",
  primary = false,
  copyRequest = 0,
  hideCopy = false,
  meta,
  detail = messages.join.detail,
  seedStep = messages.join.seedLabel,
  note = null,
  open = true,
  botOnline = false,
}: {
  formats: string[];
  maxMib: number;
  exampleTimezone?: string;
  closed?: boolean;
  preview?: boolean;
  headingLevel?: 2 | 3;
  openSchedule?: boolean;
  showOpenBanner?: boolean;
  exchangeRounds?: number;
  handoffPolicy?: "Strict" | "Flexible";
  mode?: "Classic" | "Async";
  /** True when the join card owns the page's single primary action. */
  primary?: boolean;
  /** The next step owns the copy action: each new value copies once. */
  copyRequest?: number;
  /** Hide the card's own copy button while the next step carries it. */
  hideCopy?: boolean;
  /** The state word the event gives the card: open, closed, or every seed in. */
  meta?: string;
  /** The line under the title. */
  detail?: string;
  /** Step 3, or null when seed intake has closed. */
  seedStep?: string | null;
  /** The line that replaces step 3 when intake has closed. */
  note?: string | null;
  /** False when a person can no longer join: the card shows no instruction. */
  open?: boolean;
  /** True when the gateway answers, so retrying would join twice. */
  botOnline?: boolean;
}) {
  const [status, setStatus] = useState<"idle" | "copied" | "failed">("idle");
  const timer = useRef<number | null>(null);
  const exampleOverride = new URLSearchParams(window.location.search).get(
    "joinTimezone",
  );
  const zone =
    exampleOverride?.trim() ||
    exampleTimezone?.trim() ||
    localZone();
  const text = [
    joinInstructions(
      zone,
      formats,
      maxMib,
      mode,
      exchangeRounds,
      handoffPolicy,
      botOnline,
    ),
    openSchedule
      ? "Open schedule: everyone can see who edits which track in each round. Seed owners, titles, and comments stay hidden until the reveal."
      : "",
  ]
    .filter(Boolean)
    .join("\n\n");
  const Heading = headingLevel === 3 ? "h3" : "h2";
  const state =
    meta ??
    (preview
      ? messages.join.preview
      : closed
        ? messages.join.closed
        : messages.join.open);

  useEffect(() => {
    return () => {
      if (timer.current !== null) {
        window.clearTimeout(timer.current);
      }
    };
  }, []);

  useEffect(() => {
    if (copyRequest > 0) {
      void copy();
    }
    // copy() reads the current text; a new request is the only trigger.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [copyRequest]);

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
        <span className="card__meta">{state}</span>
      </div>
      <p>{detail}</p>
      {showOpenBanner ? (
        <div className="banner banner--warn" role="status">
          This event uses an open schedule. Everyone can see who edits which
          track in each round. Seed owners, titles, and comments stay hidden
          until the reveal.
        </div>
      ) : null}
      {note ? (
        <p className="field-help">{note}</p>
      ) : preview ? (
        <p className="field-help">{messages.join.previewHelp}</p>
      ) : closed ? (
        <p className="field-help">{messages.join.closed}</p>
      ) : null}
      {/* A closed card sells no join: it keeps only the record of the formats. */}
      {open ? (
        <ol className="join-steps" role="list">
          {/* Plain steps: the numbers carry the order, no bold needed. */}
          <li>
            <p>{messages.join.commandLead}</p>
            <code>{messages.join.command}</code>
            {botOnline ? null : <p>{messages.join.retryShort}</p>}
          </li>
          <li>
            <p>{joinOptions(zone, mode, exchangeRounds, handoffPolicy)}</p>
          </li>
          {seedStep ? (
            <li>
              <p>
                {seedStep} {messages.join.seedHelp}
              </p>
            </li>
          ) : null}
        </ol>
      ) : null}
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
      {open ? (
        <p className="field-help">
          {mode === "Async" ? messages.join.asyncNext : messages.join.next}
        </p>
      ) : null}
      {/* The copied text repeats the "what happens next" line above. */}
      <div className="join-actions">
        {hideCopy ? null : (
          <Button
            variant={primary ? "primary" : "secondary"}
            icon="copy"
            disabled={preview}
            onClick={() => void copy()}
          >
            {messages.join.copy}
          </Button>
        )}
        <span
          className={`join-copied${
            status === "failed" ? " join-copied--error" : ""
          }`}
          role="status"
        >
          {status === "copied"
            ? messages.join.copied
            : status === "failed"
              ? messages.join.copyFailed
              : ""}
        </span>
      </div>
      {status === "failed" ? (
        <div className="join-fallback">
          <p>{messages.join.copyFallback}</p>
          <pre tabIndex={0}>{text}</pre>
        </div>
      ) : null}
    </section>
  );
}
