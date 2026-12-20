import { useEffect, useState } from "react";
import { save } from "@tauri-apps/plugin-dialog";
import type { ExportReadiness, KeepsakeFolder } from "../types";
import {
  describeHostError,
  exportKeepsakes,
  exportRevealZip,
  isDemoMode,
  loadExportReadiness,
} from "../data/client";
import { Button } from "../components";
import { Icon } from "../icons";
import { useTrackName } from "../trackNames";

/**
 * MSW-125/126: the album exports in one place.
 *
 * Each button names its blocker while it cannot run, so a host never presses
 * a control that only fails later. The ZIP command is the reveal download, and
 * it sits here so both album downloads read as one group. D-123: the runbook
 * sits beside the handover sheet on Mission control.
 */
export function ExportsCard() {
  const track = useTrackName();
  const [readiness, setReadiness] = useState<ExportReadiness | null>(null);
  const [readError, setReadError] = useState<string | null>(null);
  const [busy, setBusy] = useState<"zip" | "keepsakes" | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [folders, setFolders] = useState<KeepsakeFolder[] | null>(null);

  useEffect(() => {
    let live = true;
    loadExportReadiness()
      .then((next) => {
        if (live) {
          setReadiness(next);
        }
      })
      .catch((error: unknown) => {
        if (live) {
          setReadError(describeHostError(error).message);
        }
      });
    return () => {
      live = false;
    };
  }, []);

  async function choose(defaultPath: string): Promise<string | null> {
    if (isDemoMode()) {
      return defaultPath;
    }
    const path = await save({
      defaultPath,
      filters: [{ name: "ZIP", extensions: ["zip"] }],
    });
    return path ?? null;
  }

  function fileName(path: string): string {
    return path.split(/[\\/]/).pop() ?? path;
  }

  async function run(kind: "zip" | "keepsakes") {
    setBusy(kind);
    setProblem(null);
    setNote(null);
    setFolders(null);
    try {
      const name = kind === "zip" ? "monsquaz-reveal.zip" : "monsquaz-keepsakes.zip";
      const path = await choose(name);
      if (!path) {
        return;
      }
      if (kind === "zip") {
        const saved = await exportRevealZip(path);
        setNote(`Reveal ZIP saved as ${fileName(saved)}.`);
      } else {
        const map = await exportKeepsakes(path);
        setNote(`Keepsakes saved as ${fileName(path)}.`);
        setFolders(map);
      }
    } catch (error) {
      setProblem(describeHostError(error).message);
    } finally {
      setBusy(null);
    }
  }

  // A download that has no readiness answer yet stays off with a reason.
  const checking = readiness === null && readError === null;
  const blocked = (reason: string | null | undefined) =>
    checking ? "Checking what is ready…" : (reason ?? readError ?? null);

  const zipReason = blocked(readiness?.revealZip);
  const keepsakesReason = blocked(readiness?.keepsakes);

  return (
    <section className="card" aria-labelledby="exports-title">
      <div className="card__header">
        <div>
          <h2 id="exports-title">Album exports</h2>
          <p className="card__subtitle">
            One file for the reveal, and one folder for each person who submitted a turn.
          </p>
        </div>
      </div>
      <div className="export-row">
        <div className="export-row__item">
          <Button
            variant="secondary"
            icon="download"
            readOnlyAllowed
            onClick={() => void run("zip")}
            disabled={busy !== null || zipReason !== null}
            describedBy={zipReason ? "export-zip-reason" : undefined}
          >
            {busy === "zip" ? "Saving the reveal ZIP…" : "Download reveal ZIP"}
          </Button>
          {zipReason ? (
            <p className="field-help" id="export-zip-reason">
              {track.mask(zipReason)}
            </p>
          ) : null}
        </div>
        <div className="export-row__item">
          <Button
            variant="secondary"
            icon="download"
            readOnlyAllowed
            onClick={() => void run("keepsakes")}
            disabled={busy !== null || keepsakesReason !== null}
            describedBy={keepsakesReason ? "export-keepsakes-reason" : undefined}
          >
            {busy === "keepsakes" ? "Saving the keepsakes…" : "Download keepsakes"}
          </Button>
          {keepsakesReason ? (
            <p className="field-help" id="export-keepsakes-reason">
              {track.mask(keepsakesReason)}
            </p>
          ) : null}
        </div>
      </div>
      <p className="field-help">
        The keepsakes are host files. They stay on this computer until you send them. The ZIP holds
        one folder per person. Send each person only their own folder.
      </p>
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
      {folders && folders.length > 0 && !track.names.hidden ? (
        <details className="advanced-settings">
          <summary>
            Folder map for {folders.length} {folders.length === 1 ? "person" : "people"}
          </summary>
          <ul className="dialog-list">
            {folders.map((folder) => (
              <li key={folder.folder}>
                {track.names.hidden ? (
                  "a person"
                ) : (
                  <>
                    <code>{folder.folder}</code> — {folder.displayName}
                  </>
                )}
              </li>
            ))}
          </ul>
        </details>
      ) : null}
    </section>
  );
}
