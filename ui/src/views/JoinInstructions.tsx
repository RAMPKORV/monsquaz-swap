import { useEffect, useRef, useState } from "react";
import { Button } from "../components";
import { format, joinInstructions, messages, seedInstruction } from "../i18n";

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
  packType = "template_samples",
  packAvailable = true,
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
  packType?: "template_samples" | "samples_only" | "reference_track" | "none";
  packAvailable?: boolean;
}) {
  const [status, setStatus] = useState<"idle" | "copied" | "failed">(() =>
    new URLSearchParams(window.location.search).get("copied") === "1"
      ? "copied"
      : "idle",
  );
  const timer = useRef<number | null>(null);
  const exampleOverride = new URLSearchParams(window.location.search).get(
    "joinTimezone",
  );
  const zone =
    exampleOverride?.trim() ||
    exampleTimezone?.trim() ||
    Intl.DateTimeFormat().resolvedOptions().timeZone ||
    "Europe/Stockholm";
  const asyncMode = mode === "Async";
  const text = [
    joinInstructions(zone, formats, maxMib, mode, packType, packAvailable),
    mode === "Classic" && exchangeRounds > 0
      ? handoffPolicy === "Strict"
        ? `For this event, set max_handoffs to at least ${exchangeRounds}. A lower cap blocks the schedule. The command accepts 1 to 40.`
        : `For this event, choose max_handoffs from 1 to 40. The planner gives you your earliest exchange rounds up to your cap.`
      : "",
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
    if (
      new URLSearchParams(window.location.search).get("scroll") !== "join"
    ) {
      return;
    }
    const target = document.getElementById("join-title");
    target?.scrollIntoView?.({ block: "center" });
    target?.focus();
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
        <Heading id="join-title" tabIndex={-1}>{messages.join.title}</Heading>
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
        <li>
          <strong>{messages.join.commandLabel}</strong>
          <code>{messages.join.command}</code>
        </li>
        <li>
          <strong>
            {format(
              asyncMode ? messages.join.asyncOptions : messages.join.options,
              { timezone: zone },
            )}
          </strong>
        </li>
        <li>
          <strong>{seedInstruction(packType, packAvailable, mode)}</strong>
          <p>{mode === "Async" ? messages.join.asyncSeedHelp : messages.join.seedHelp}</p>
        </li>
      </ol>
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
      <p className="join-next">{asyncMode ? messages.join.asyncNext : messages.join.next}</p>
      <div className="join-actions">
        <Button
          variant="secondary"
          icon="copy"
          disabled={preview}
          onClick={() => void copy()}
        >
          {messages.join.copy}
        </Button>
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
