import { useEffect, useRef, useState } from "react";
import { Button } from "../components";
import {
  format,
  formatsLine,
  joinInstructions,
  joinOptions,
  messages,
} from "../i18n";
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
}) {
  const [status, setStatus] = useState<"idle" | "copied" | "failed">("idle");
  const timer = useRef<number | null>(null);
  const exampleOverride = new URLSearchParams(window.location.search).get(
    "joinTimezone",
  );
  const zone =
    exampleOverride?.trim() ||
    exampleTimezone?.trim() ||
    localZone() ||
    "Europe/Stockholm";
  const text = [
    joinInstructions(zone, formats, maxMib, mode, exchangeRounds, handoffPolicy),
    openSchedule
      ? "Open schedule: everyone can see the full matrix, seed owners, editor names, titles, and comments. This event has no anonymity."
      : "",
  ]
    .filter(Boolean)
    .join("\n\n");
  const Heading = headingLevel === 3 ? "h3" : "h2";
  const meta = preview
    ? messages.join.preview
    : closed
      ? messages.join.closed
      : messages.join.open;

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
        <span className="card__meta">{meta}</span>
      </div>
      <p>{messages.join.detail}</p>
      {showOpenBanner ? (
        <div className="banner banner--warn" role="status">
          This event uses an open schedule. Everyone can see the full matrix,
          seed owners, editor names, titles, and comments. The event has no
          anonymity.
        </div>
      ) : null}
      {preview ? (
        <p className="field-help">{messages.join.previewHelp}</p>
      ) : closed ? (
        <p className="field-help">{messages.join.closed}</p>
      ) : null}
      <ol className="join-steps" role="list">
        {/* Plain steps: the numbers carry the order, no bold needed. */}
        <li>
          <span>{messages.join.commandLabel}</span>
          <code>{messages.join.command}</code>
          <p>{messages.join.retry}</p>
        </li>
        <li>
          <span>{format(messages.join.timezone, { timezone: zone })}</span>
        </li>
        <li>
          <span>{joinOptions(mode, exchangeRounds, handoffPolicy)}</span>
        </li>
        <li>
          <span>{messages.join.seedLabel}</span>
          <p>{messages.join.seedHelp}</p>
        </li>
      </ol>
      <div className="join-formats">
        {formats.length > 1 ? (
          <>
            <span>{messages.join.formats}</span>
            <ul role="list">
              {formats.map((item) => (
                <li key={item}>
                  <code>.{item}</code>
                </li>
              ))}
            </ul>
          </>
        ) : (
          <span>{formatsLine(formats) || messages.join.templateFormat}</span>
        )}
        <span>{format(messages.join.size, { size: maxMib })}</span>
      </div>
      {/* The copied text keeps the "what happens next" line; the host knows it. */}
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
