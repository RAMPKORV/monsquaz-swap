import { Button, Dialog } from "./components";
import { countOf } from "./i18n";

/**
 * D-125: one confirmation for Stop the queue, wherever the host starts it.
 * It names what stops: the offers, the next batch, and the tracks that are
 * still out. Open offers and claimed turns finish, so the sentence never
 * promises that a track stops at once.
 */
export function StopQueueDialog({
  tracksOut,
  paused = false,
  busy = false,
  onStop,
  onClose,
}: {
  /** The tracks the queue still waits on, from the mission snapshot. */
  tracksOut: number;
  /** D-126: a stop during a pause shifts the title deadline on resume. */
  paused?: boolean;
  busy?: boolean;
  onStop: () => Promise<void>;
  onClose: () => void;
}) {
  return (
    <Dialog
      title="Stop the queue?"
      initialFocusId="stop-queue-cancel"
      onClose={onClose}
      closeDisabled={busy}
      busy={busy}
      footer={
        <>
          <Button id="stop-queue-cancel" variant="quiet" onClick={onClose} disabled={busy}>
            {paused ? "Keep the queue paused" : "Keep the queue running"}
          </Button>
          <Button
            variant="danger"
            actionId="stop-queue"
            className="dialog__danger-action"
            onClick={() => void onStop()}
            disabled={busy}
          >
            {busy ? "Stopping…" : "Stop the queue"}
          </Button>
        </>
      }
    >
      <p>
        The bot sends no more offers and starts no new batch. Open offers and claimed turns finish.
        {tracksOut > 0
          ? ` ${countOf(tracksOut, "track")} ${tracksOut === 1 ? "is" : "are"} still out now.`
          : ""}
      </p>
      <p>
        {paused
          ? "The title deadline moves with the resume. Each track's final editor then gets 24 hours to name it before you publish the reveal."
          : "Each track's final editor gets 24 hours to name it before you publish the reveal."}
      </p>
    </Dialog>
  );
}
