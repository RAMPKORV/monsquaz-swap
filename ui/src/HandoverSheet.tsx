import { useEffect, useRef, useState } from "react";
import { Button, Dialog } from "./components";
import { describeHostError } from "./data/client";
import type { HandoverSheet, HostProblem } from "./types";

/**
 * The handover sheet is a read-only export. The host sees the counts and
 * chooses a spreadsheet or a printable page. The sheet never asks for a track
 * code, a round, or any value that the app already knows.
 */
export function HandoverSheetDialog({
  open,
  onClose,
  onLoad,
  onExport,
}: {
  open: boolean;
  onClose: () => void;
  onLoad: () => Promise<HandoverSheet>;
  onExport: (format: "csv" | "html") => Promise<boolean>;
}) {
  const [sheet, setSheet] = useState<HandoverSheet | null>(null);
  const [problem, setProblem] = useState<HostProblem | null>(null);
  const [busy, setBusy] = useState(false);
  // A failed read can try again without closing the dialog.
  const [attempt, setAttempt] = useState(0);
  const loadRef = useRef(onLoad);
  loadRef.current = onLoad;

  useEffect(() => {
    if (!open) {
      return;
    }
    let live = true;
    setSheet(null);
    setProblem(null);
    loadRef
      .current()
      .then((value) => {
        if (live) {
          setSheet(value);
        }
      })
      .catch((error) => {
        if (live) {
          setProblem(describeHostError(error));
        }
      });
    return () => {
      live = false;
    };
  }, [open, attempt]);

  if (!open) {
    return null;
  }

  async function save(format: "csv" | "html") {
    if (!sheet || busy) {
      return;
    }
    setBusy(true);
    setProblem(null);
    try {
      const saved = await onExport(format);
      if (saved) {
        onClose();
      }
    } catch (error) {
      setProblem(describeHostError(error));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      title="Handover sheet"
      onClose={onClose}
      busy={busy}
      initialFocusId="handover-close"
      footer={
        <>
          <Button
            id="handover-close"
            variant="secondary"
            readOnlyAllowed
            onClick={onClose}
            disabled={busy}
          >
            Close
          </Button>
          <Button
            variant="secondary"
            icon="download"
            readOnlyAllowed
            onClick={() => void save("csv")}
            disabled={!sheet || busy}
          >
            Save CSV
          </Button>
          <Button
            variant="primary"
            icon="file"
            readOnlyAllowed
            onClick={() => void save("html")}
            disabled={!sheet || busy}
          >
            Save printable page
          </Button>
        </>
      }
    >
      <p>
        Use this sheet when a co-host or a second computer takes over: it shows where every turn is
        now.
      </p>
      <p>
        Every planned turn: the person editing it, its status, the deadline, the delivered file
        hash, and what each edit changed. Save it any time. The page prints offline.
      </p>
      {problem ? (
        <>
          <p className="banner banner--danger" role="alert">
            {problem.message}
          </p>
          <Button
            variant="secondary"
            icon="refresh"
            onClick={() => setAttempt((count) => count + 1)}
          >
            Try again
          </Button>
        </>
      ) : null}
      {sheet ? (
        <dl className="handover-summary" aria-label="Sheet contents">
          <div>
            <dt>Event</dt>
            <dd>{sheet.header.eventName}</dd>
          </div>
          <div>
            <dt>Mode</dt>
            <dd>{sheet.header.mode}</dd>
          </div>
          <div>
            <dt>Schedule version</dt>
            <dd>
              {sheet.header.scheduleVersion > 0
                ? `v${sheet.header.scheduleVersion}`
                : "No plan yet"}
            </dd>
          </div>
          <div>
            <dt>Rows</dt>
            <dd>{sheet.header.rows}</dd>
          </div>
          <div>
            <dt>Empty spots</dt>
            <dd>{sheet.header.gaps}</dd>
          </div>
          <div>
            <dt>Fill-ins</dt>
            <dd>{sheet.header.fillIns}</dd>
          </div>
          <div>
            <dt>Late files</dt>
            <dd>{sheet.lateCells?.length ?? 0}</dd>
          </div>
        </dl>
      ) : problem ? null : (
        <p className="card__meta" role="status">
          Reading the schedule…
        </p>
      )}
      <p className="card__meta">
        The CSV opens in a spreadsheet with UTC times. The printable page uses the event time zone.
      </p>
    </Dialog>
  );
}
