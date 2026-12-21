import { useState } from "react";
import { Button, PageHeader } from "../components";
import { Icon } from "../icons";
import { formatInstant } from "../format";
import { countOf } from "../i18n";
import type { EventSummary, QueueOverview } from "../types";
import { StopQueueDialog } from "../StopQueueDialog";
import {
  canStopQueue as queueCanStop,
  missionPhaseLine,
  queueTitlePassed,
  turnsLine,
} from "./mission/phase";

/**
 * D-126: the Queue nav page is a real page, not a pointer back to Mission
 * control. It shows the queue state and the three actions a queue has: send a
 * batch now, stop the queue, or open the reveal.
 */
export function QueueView({
  event,
  overview,
  timezone,
  onAction,
  onStopQueue,
  onResumeEvent,
  onOpenReveal,
  onOpenMission,
}: {
  event: EventSummary;
  overview: QueueOverview;
  timezone?: string;
  onAction: (label: string) => void;
  onStopQueue: () => Promise<void>;
  onResumeEvent?: () => void;
  onOpenReveal: () => void;
  onOpenMission: () => void;
}) {
  const [confirmStop, setConfirmStop] = useState(false);
  const [stopBusy, setStopBusy] = useState(false);
  const paused = event.stage === "Paused";
  const revealed = event.stage === "Reveal";
  const notStarted =
    event.stage !== "Active" && event.stage !== "Paused" && event.stage !== "Reveal";
  // The engine starts a queue only from schedule review.
  // The engine refuses a cap at or above the track count.
  const capTooHigh = event.claimCap !== null && event.tracks > 0 && event.claimCap >= event.tracks;
  const canStart = event.stage === "Schedule review" && !capTooHigh;
  const stopped = overview.stopped === true;
  // D-127: the reveal ends the queue. An older overview that still says
  // "running" must not advertise a next batch on this page.
  const done = overview.done === true || revealed;
  const canStop = onStopQueue !== undefined && queueCanStop(event, overview);
  const canSend =
    !paused && !stopped && !done && event.stage === "Active" && (overview.readyNow ?? 0) > 0;
  const sendHeld = !paused && !stopped && !done && event.stage === "Active" && !canSend;
  const line = missionPhaseLine(event, timezone, overview);
  // D-126/D-127: a paused clock has no live title time. The server answers at
  // the pause clock, and an older snapshot falls back only when not paused.
  const titlesPassed = queueTitlePassed(event, overview);
  const clearToPublish = done && (overview.openTurns ?? 0) === 0;
  const titleLine =
    (stopped || done) && !revealed && overview.titlesDueAt
      ? titlesPassed
        ? `The title window ended ${formatInstant(overview.titlesDueAt, timezone)}. ${
            clearToPublish ? "You can publish." : "Publish opens when the last open turn ends."
          }`
        : paused
          ? "The title window waits until you resume."
          : `Final editors have until ${formatInstant(
              overview.titlesDueAt,
              timezone,
            )} to name tracks. The host can still name the rest in the reveal preview.`
      : null;

  async function stop() {
    setStopBusy(true);
    try {
      await onStopQueue();
      setConfirmStop(false);
    } finally {
      setStopBusy(false);
    }
  }

  return (
    <div className="view">
      <PageHeader
        title="Queue"
        description="Everyone shares one queue. The bot offers a track to a person, and they claim it when they are ready."
      />
      <section className="card" aria-labelledby="queue-page-status">
        <div className="card__header">
          <div>
            <h2 id="queue-page-status">{line}</h2>
            <p className="card__subtitle">
              {notStarted
                ? "The queue has not started. Start it when participants and seeds are ready."
                : revealed
                  ? "The reveal is published. This queue is complete."
                  : paused && event.seedRoundOpen
                    ? "Joining is paused. Seeds still arrive. The deadline waits."
                    : stopped || done
                      ? done
                        ? "The queue is done. The final editors can name their tracks, then the reveal can publish."
                        : "The bot sends no more offers. Open turns finish, then the reveal can publish."
                      : paused
                        ? "The queue is paused. No batch goes out until you resume."
                        : "A batch is one group of offers the bot sends. The queue sends each batch by itself at the release time."}
            </p>
          </div>
          {stopped ? (
            <span className="card__meta">Stopped</span>
          ) : done ? (
            <span className="card__meta">Done</span>
          ) : paused ? (
            <span className="card__meta">Paused</span>
          ) : null}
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
          <div>
            <dt>Next batch</dt>
            <dd>
              {notStarted
                ? "No batch yet"
                : paused && event.seedRoundOpen
                  ? "No batch yet"
                  : stopped || done
                    ? "No batch"
                    : paused
                      ? "On hold until you resume"
                      : `Batch ${overview.nextWave}${
                          overview.nextReleaseAt
                            ? ` · ${formatInstant(overview.nextReleaseAt, timezone)}`
                            : ""
                        }`}
            </dd>
          </div>
          <div>
            <dt>Open turns</dt>
            <dd>{countOf(overview.openTurns ?? 0, "turn")}</dd>
          </div>
        </dl>
        {titleLine ? (
          <p className="field-help" role="status">
            <Icon name="clock" size={16} /> {titleLine}
          </p>
        ) : null}
        {notStarted && !canStart ? (
          <p className="field-help" id="queue-start-help">
            {capTooHigh
              ? `Reopen joining in Mission control to lower the claim cap. It must be under the ${event.tracks} tracks in the queue.`
              : event.seedRoundOpen
                ? "Close joining first. Then start the queue here."
                : "Open joining on Mission control, then close it. Then start the queue here."}
          </p>
        ) : null}
        {sendHeld ? (
          <p className="field-help" id="send-now-help">
            No offer can go out now. No person is ready for one.
          </p>
        ) : null}
        <div className="header-actions">
          {!paused && !stopped && !done && event.stage === "Active" ? (
            <Button
              variant="secondary"
              icon="arrow-right"
              disabled={!canSend}
              describedBy={sendHeld ? "send-now-help" : undefined}
              onClick={() => onAction("Send now")}
            >
              Send now
            </Button>
          ) : null}
          {canStop ? (
            <Button variant="danger" icon="stop" onClick={() => setConfirmStop(true)}>
              Stop the queue
            </Button>
          ) : null}
          {paused && onResumeEvent ? (
            <Button variant="primary" icon="play" onClick={onResumeEvent}>
              Resume
            </Button>
          ) : notStarted ? (
            <Button
              variant="primary"
              icon="play"
              disabled={!canStart}
              describedBy={!canStart ? "queue-start-help" : undefined}
              onClick={() => onAction("Start queue")}
            >
              Start queue
            </Button>
          ) : (
            <Button variant="primary" icon="play" onClick={onOpenReveal}>
              {revealed ? "Open the reveal" : "Open reveal preview"}
            </Button>
          )}
          <Button variant="quiet" onClick={onOpenMission}>
            Open Mission control
          </Button>
        </div>
      </section>
      {confirmStop ? (
        <StopQueueDialog
          tracksOut={overview.tracksOut ?? 0}
          paused={paused}
          busy={stopBusy}
          onStop={stop}
          onClose={() => setConfirmStop(false)}
        />
      ) : null}
    </div>
  );
}
