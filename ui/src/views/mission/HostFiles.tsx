import { useEffect, useState } from "react";
import { save } from "@tauri-apps/plugin-dialog";
import {
  describeHostError,
  exportRunbook,
  isDemoMode,
  loadExportReadiness,
} from "../../data/client";
import { Button } from "../../components";
import { Icon } from "../../icons";

/**
 * D-123: the two host files sit side by side on Mission control, each with
 * its one-line purpose (D-121). The handover sheet opens its own dialog; the
 * runbook saves a ZIP to the path the host picks.
 */
export function HostFilesCard({ onOpenHandover }: { onOpenHandover: () => void }) {
  const [runbookReason, setRunbookReason] = useState<string | null>("Checking what is ready…");
  const [loadFailed, setLoadFailed] = useState(false);
  const [readinessAttempt, setReadinessAttempt] = useState(0);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    loadExportReadiness()
      .then((next) => {
        if (live) {
          setRunbookReason(next.runbook ?? null);
        }
      })
      .catch((error: unknown) => {
        if (live) {
          setRunbookReason(describeHostError(error).message);
          setLoadFailed(true);
        }
      });
    return () => {
      live = false;
    };
  }, [readinessAttempt]);

  async function downloadRunbook() {
    setBusy(true);
    setNote(null);
    setProblem(null);
    try {
      const fallback = "monsquaz-runbook.zip";
      const path = isDemoMode()
        ? fallback
        : await save({ defaultPath: fallback, filters: [{ name: "ZIP", extensions: ["zip"] }] });
      if (!path) {
        return;
      }
      await exportRunbook(path);
      setNote(`Runbook saved as ${path.split(/[\\/]/).pop() ?? path}.`);
    } catch (error) {
      setProblem(describeHostError(error).message);
    } finally {
      setBusy(false);
    }
  }

  return (
    <section className="card" aria-labelledby="host-files-title">
      <div className="card__header">
        <h2 id="host-files-title">Host files</h2>
      </div>
      <div className="export-row">
        <div className="export-row__item">
          <Button
            variant="secondary"
            icon="download"
            readOnlyAllowed
            describedBy="handover-purpose"
            onClick={onOpenHandover}
          >
            Handover sheet
          </Button>
          <p className="field-help" id="handover-purpose">
            Use the handover sheet when a co-host or a second computer takes over.
          </p>
        </div>
        <div className="export-row__item">
          <Button
            variant="secondary"
            icon="download"
            readOnlyAllowed
            onClick={() => void downloadRunbook()}
            disabled={busy || runbookReason !== null}
            describedBy={runbookReason ? "runbook-purpose runbook-reason" : "runbook-purpose"}
          >
            {busy ? "Saving the runbook…" : "Download runbook"}
          </Button>
          <p className="field-help" id="runbook-purpose">
            Use the runbook when you plan or run the event offline: settings, steps, and fixes.
          </p>
          {runbookReason ? (
            <p className="field-help" id="runbook-reason">
              {runbookReason}{" "}
              {loadFailed ? (
                <Button
                  variant="quiet"
                  onClick={() => {
                    setRunbookReason("Checking what is ready…");
                    setLoadFailed(false);
                    setReadinessAttempt((attempt) => attempt + 1);
                  }}
                >
                  Retry
                </Button>
              ) : null}
            </p>
          ) : null}
        </div>
      </div>
      {note ? (
        <p className="field-help" role="status">
          {note}
        </p>
      ) : null}
      {problem ? (
        <p className="field-help field-help--danger" role="alert">
          <Icon name="alert" size={14} /> {problem}
        </p>
      ) : null}
    </section>
  );
}
