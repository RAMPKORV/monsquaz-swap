import { useEffect, useRef, useState } from "react";
import type {
  BackupItem,
  BackupStatus,
  HostProblem,
  LossEntry,
  LossReport,
  RestoreCheck,
  RestoreDone,
  RestorePreview,
  RestoreSource,
  TrackDelta,
  WriterStatus,
} from "../types";
import { capital, maskNames, trackOf, useTrackNames, type TrackNames } from "../trackNames";
import { Button, Dialog, Field, Skeleton, StatusPill } from "../components";
import type { BotState } from "../botState";
import { Icon } from "../icons";
import {
  backupNow,
  chooseBackupFolder,
  chooseRestoreFolder,
  deleteIncompleteBackup,
  describeHostError,
  isDemoMode,
  loadBackupStatus,
  loadRestoreSource,
  openRecoveryFolder,
  previewRestore,
  purgeBackups,
  chooseRestoreVersion,
  restoreBackup,
  revealBackupFolder,
  sendToOthers,
  takeOverWriter,
} from "../data/client";
import { formatInstant, formatStamp, nowSecs } from "../format";
import packageInfo from "../../package.json";

const kindLabel: Record<string, string> = {
  transition: "Before a stage change",
  daily: "Daily",
  manual: "Manual",
};

const kindSentence: Record<string, string> = {
  transition: "a backup from before a stage change",
  daily: "the daily backup",
  manual: "the manual backup",
};

function kindSentenceFor(kind: string | undefined): string {
  return kindSentence[kind ?? ""] ?? `the ${kind ?? "backup"} backup`;
}

const stateLabel: Record<string, string> = {
  draft: "Draft",
  signup: "Signup",
  schedule_review: "Schedule review",
  active: "Active",
  paused: "Paused",
  reveal: "Reveal",
  archived: "Archived",
};

const lastFailureFix =
  "Check that the drive is connected and has free space, and that the folder is writable. Then choose Back up now.";
const fullDriveFix = "The backup drive is full. Free disk space, then choose Back up now.";
// One source: scripts/version.mjs bumps package.json.
const APP_VERSION = packageInfo.version;

function versionParts(value: string): number[] {
  return value.split(".").map((part) => Number(part) || 0);
}

function isNewerVersion(value: string, current: string): boolean {
  const left = versionParts(value);
  const right = versionParts(current);
  for (let index = 0; index < Math.max(left.length, right.length); index += 1) {
    const a = left[index] ?? 0;
    const b = right[index] ?? 0;
    if (a !== b) {
      return a > b;
    }
  }
  return false;
}

function lastFailureFixFor(failure: { message: string; detail: string | null }) {
  const text = `${failure.message} ${failure.detail ?? ""}`.toLowerCase();
  return text.includes("full") || text.includes("no space") ? fullDriveFix : lastFailureFix;
}
const restoreFolderError =
  "The app could not read the restore folder. The app did not change your event data. Choose Retry to read the same folder, or choose another folder.";
const statusLoadError =
  "The app could not read the backups or check where the bot runs. The app did not change your event data. Choose Retry.";

function eventsText(item: { events: { name: string; state: string }[] }) {
  if (item.events.length === 0) {
    return "No events";
  }
  return item.events
    .map((event) => `${event.name} (${stateLabel[event.state] ?? event.state})`)
    .join(", ");
}

function backupCount(count: number): string {
  return `${count} ${count === 1 ? "backup" : "backups"}`;
}

function eventCount(count: number): string {
  return `${count} ${count === 1 ? "event" : "events"}`;
}

function fileCount(count: number): string {
  return `${count} ${count === 1 ? "file" : "files"}`;
}

const lossKindLabel: Record<string, string> = {
  extension: "Extensions",
  skip: "Skips",
  reassignment: "Turn plans",
  title: "Track titles",
  seed: "Seeds",
  leave: "People who left",
  quarantine: "Track versions",
  turn: "Turns",
  delivery: "Messages",
  other: "Other changes",
};

/** The short list first; "Show all" opens the rest (MSW-272). */
const LOSS_CAP = 5;

/**
 * A restore line names the seed owner when the current event knows it. A
 * backup can hold another event, and D-113 keeps the code for restore
 * recovery, so an unknown owner falls back to the code: two rows never read
 * the same.
 */
function restoreTrack(names: TrackNames, code: string, codes: string[]): string {
  if (names.hidden) {
    // R2 I3: on a shared screen a code is a stable id, so number the tracks.
    const order = [...new Set([...codes, code])].sort();
    return `A track ${order.indexOf(code) + 1}`;
  }
  const owner = names.owners[code];
  return owner ? capital(trackOf(owner)) : `Track ${code}`;
}

/** One line per lost change: the track, the person, and the time. */
function lossLine(entry: LossEntry, timezone: string, names: TrackNames, codes: string[]): string {
  const person = entry.participantName ?? null;
  const parts = [
    // D-113: a track reads as its seed owner, never as its code.
    entry.trackCode ? restoreTrack(names, entry.trackCode, codes) : null,
    // D-124: Hide names covers the person on a lost change too.
    person
      ? names.hidden
        ? maskNames(names, person)
        : person
      : entry.participantId
        ? "a person"
        : null,
    // An unrecorded change has no time.
    entry.at > 0 ? formatStamp(entry.at, timezone) : null,
  ].filter(Boolean);
  return parts.join(" · ");
}

function groupLoss(entries: LossEntry[]): [string, LossEntry[]][] {
  const groups = new Map<string, LossEntry[]>();
  for (const entry of entries) {
    const group = groups.get(entry.kind) ?? [];
    group.push(entry);
    groups.set(entry.kind, group);
  }
  return [...groups.entries()];
}

/** Every change that the restore removes, grouped by kind (MSW-272). */
function LossList({ loss, timezone }: { loss: LossReport; timezone: string }) {
  const [all, setAll] = useState(false);
  const baseNames = useTrackNames();
  // A backup can name people that the live event snapshot does not, so the
  // restore report carries its own people. Hide names masks each one.
  const names: TrackNames = baseNames.hidden
    ? {
        ...baseNames,
        people: [
          ...new Set([
            ...(baseNames.people ?? []),
            ...loss.people.map((person) => person.displayName),
            ...loss.entries.flatMap((entry) =>
              entry.participantName ? [entry.participantName] : [],
            ),
          ]),
        ].filter(Boolean),
      }
    : baseNames;
  if (loss.entries.length === 0) {
    return null;
  }
  const counts = new Map(groupLoss(loss.entries).map(([kind, entries]) => [kind, entries.length]));
  const visible = all ? loss.entries : loss.entries.slice(0, LOSS_CAP);
  return (
    <div id="restore-loss">
      {groupLoss(visible).map(([kind, entries]) => (
        <div key={kind}>
          <h4>
            {lossKindLabel[kind] ?? lossKindLabel.other} ({counts.get(kind)})
          </h4>
          <ul className="restore-events">
            {entries.map((entry, index) => (
              <li key={`${entry.action}-${entry.at}-${entry.trackCode}-${index}`}>
                {lossLine(
                  entry,
                  timezone,
                  names,
                  loss.entries.flatMap((row) => (row.trackCode ? [row.trackCode] : [])),
                )}
              </li>
            ))}
          </ul>
        </div>
      ))}
      {loss.entries.length > LOSS_CAP ? (
        <button type="button" className="link-button" onClick={() => setAll(!all)}>
          {all ? "Show fewer changes" : `Show all ${loss.entries.length} changes`}
        </button>
      ) : null}
    </div>
  );
}

/** Keep both ends of a long folder name on one line. */
function middleEllipsis(value: string, max = 38): string {
  if (value.length <= max) {
    return value;
  }
  const head = Math.ceil((max - 1) / 2);
  const tail = max - 1 - head;
  return `${value.slice(0, head)}…${value.slice(-tail)}`;
}

function FolderName({ name, max }: { name: string; max?: number }) {
  return (
    <span className="folder-name" title={name}>
      {middleEllipsis(name, max)}
    </span>
  );
}

function previewLive(preview: RestorePreview): string {
  if (isNewerVersion(preview.appVersion, APP_VERSION)) {
    return "The backup cannot be restored by this app.";
  }
  return `Check passed. ${stalenessSentence(preview)}`;
}

function doneLive(done: RestoreDone, preview: RestorePreview | null): string {
  return `Restore complete. ${eventCount(done.events.length)} restored from ${kindSentenceFor(preview?.kind)}. The bot is stopped.`;
}

/** Keep Enter in a dialog field from submitting the settings form. */
function stopEnter(event: React.KeyboardEvent<HTMLInputElement>) {
  if (event.key === "Enter") {
    event.preventDefault();
  }
}

function ProblemView({
  problem,
  tone = "error",
  id,
}: {
  problem: HostProblem;
  tone?: "error" | "warning";
  id?: string;
}) {
  if (tone === "warning") {
    return (
      <div className="warning warning--warn" role="status" id={id} tabIndex={id ? -1 : undefined}>
        <Icon name="alert" size={18} />
        <div>
          <p>{problem.message}</p>
          <p className="problem-detail">
            Error code <code>{problem.code}</code>
          </p>
          {problem.detail ? (
            <p className="problem-detail">Details for support: {problem.detail}</p>
          ) : null}
        </div>
      </div>
    );
  }
  return (
    <div className="field-error" role="alert" id={id} tabIndex={id ? -1 : undefined}>
      <p>{problem.message}</p>
      <p className="error-code">
        Error code <code>{problem.code}</code>
      </p>
      {problem.detail ? (
        <p className="problem-detail">Details for support: {problem.detail}</p>
      ) : null}
    </div>
  );
}

export function BackupCard({
  timezone,
  tokenConfigured,
  bot,
  onEnterToken,
  onReconnectBot,
  onRestored,
  onBotStopped,
  onBotLock,
  onOpenDecisions,
  onOpenPeople,
  onDialogChange,
  refreshToken = 0,
}: {
  timezone: string;
  tokenConfigured: boolean;
  /** The one bot state that the shell, Settings, and this card share. */
  bot: BotState;
  /** `replace` opens the bot dialog on its token field (MSW-233). */
  onEnterToken: (intent?: "replace") => void;
  /** A saved key starts the bot here; the dialog cannot. */
  onReconnectBot?: () => void;
  onRestored: () => void;
  onBotStopped: () => void;
  onBotLock: (writer: WriterStatus | "unknown") => void;
  onOpenDecisions?: () => void;
  /** The copy names People; the words are a link that goes there. */
  onOpenPeople?: () => void;
  onDialogChange?: (open: boolean) => void;
  refreshToken?: number;
}) {
  const trackNames = useTrackNames();
  const [status, setStatusState] = useState<BackupStatus | null>(null);
  // Report the writer in the same step that stores the status, not in a later
  // effect, so the shell never lags behind the card (MSW-172).
  function setStatus(next: BackupStatus) {
    setStatusState(next);
    onBotLock(next.writer);
  }
  const [loading, setLoading] = useState(true);
  const [reload, setReload] = useState(0);
  const [restored, setRestored] = useState(false);
  const [problem, setProblem] = useState<HostProblem | null>(null);
  const [notice, setNotice] = useState<string | null>(() =>
    isDemoMode() && new URLSearchParams(window.location.search).get("notice") === "folder-changed"
      ? "Backup folder changed. The backups in the old folder stay there. The app does not move them."
      : null,
  );
  const [live, setLive] = useState("");
  const [liveRevision, setLiveRevision] = useState(0);
  const [busy, setBusy] = useState(false);
  const [focusTarget, setFocusTarget] = useState<string | null>(null);
  const [dialog, setDialog] = useState<
    "restore" | "purge" | "takeover" | "send-to-others" | "delete" | null
  >(() => {
    const value = new URLSearchParams(window.location.search).get("dialog");
    return value === "restore" ||
      value === "purge" ||
      value === "takeover" ||
      value === "send-to-others"
      ? value
      : null;
  });
  const [deleteTarget, setDeleteTarget] = useState<BackupItem | null>(null);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    loadBackupStatus()
      .then((next) => {
        if (!cancelled) {
          setStatus(next);
          setProblem(null);
        }
      })
      .catch((reason: unknown) => {
        if (!cancelled) {
          const next = describeHostError(reason);
          if (!status) {
            onBotLock("unknown");
          }
          setProblem(
            status
              ? next
              : {
                  ...next,
                  message: statusLoadError,
                },
          );
          setLive(statusLoadError);
        }
      })
      .finally(() => {
        if (!cancelled) {
          setLoading(false);
        }
      });
    return () => {
      cancelled = true;
    };
  }, [reload, refreshToken]);

  useEffect(() => {
    onDialogChange?.(dialog !== null);
  }, [dialog, onDialogChange]);

  useEffect(() => {
    if (isDemoMode()) {
      return;
    }
    const timer = window.setInterval(() => {
      loadBackupStatus()
        .then(setStatus)
        .catch(() => undefined);
    }, 15_000);
    return () => window.clearInterval(timer);
  }, []);

  useEffect(() => {
    if (new URLSearchParams(window.location.search).get("scroll") !== "backups") {
      return;
    }
    // Scroll after the fonts settle, and again when the status arrives, so
    // the final offset is stable. A status that never arrives (loading)
    // still scrolls once.
    let frame = 0;
    let cancelled = false;
    void (document.fonts?.ready ?? Promise.resolve()).then(() => {
      if (cancelled) {
        return;
      }
      frame = window.requestAnimationFrame(() => {
        const target = document.getElementById("backups-title");
        const content = document.getElementById("main");
        if (!target || !content) {
          return;
        }
        const top =
          target.getBoundingClientRect().top -
          content.getBoundingClientRect().top +
          content.scrollTop -
          16;
        if (typeof content.scrollTo === "function") {
          content.scrollTo({ top, behavior: "instant" });
        } else {
          content.scrollTop = top;
        }
      });
    });
    return () => {
      cancelled = true;
      window.cancelAnimationFrame(frame);
    };
  }, [loading]);

  useEffect(() => {
    if (!focusTarget || busy || loading) {
      return;
    }
    const frame = window.requestAnimationFrame(() => {
      const target =
        document.getElementById(focusTarget) ?? document.getElementById("backups-title");
      target?.focus();
      setFocusTarget(null);
    });
    return () => window.cancelAnimationFrame(frame);
  }, [focusTarget, busy, loading]);

  // A new revision remounts the live text, so a repeated message is a fresh
  // live-region change without a timer (MSW-172).
  function announce(message: string) {
    setLive(message);
    setLiveRevision((value) => value + 1);
  }

  async function apply(action: () => Promise<BackupStatus>): Promise<BackupStatus> {
    setBusy(true);
    setProblem(null);
    setNotice(null);
    try {
      const next = await action();
      setStatus(next);
      return next;
    } catch (reason) {
      const next = describeHostError(reason);
      setProblem(next);
      setLive(next.message);
      loadBackupStatus()
        .then(setStatus)
        .catch(() => undefined);
      throw next;
    } finally {
      setBusy(false);
    }
  }

  async function run(action: () => Promise<BackupStatus>) {
    try {
      return await apply(action);
    } catch {
      return null;
    }
  }

  async function handleChooseFolder() {
    if (writeBlocked) {
      return;
    }
    const previous = status?.folderName ?? null;
    setFocusTarget("backup-folder-button");
    const next = await run(chooseBackupFolder);
    if (!next) {
      return;
    }
    if (next.folderName !== previous) {
      const message = previous
        ? `Backup folder changed to ${next.folderName ?? "the new folder"}. The backups in ${previous} stay there. The app does not move them.`
        : "Backup folder changed. The backups in the old folder stay there. The app does not move them.";
      setNotice(message);
      announce(message);
    } else {
      announce("The backup folder did not change.");
    }
  }

  async function handleBackupNow() {
    if (writeBlocked) {
      return;
    }
    setFocusTarget("backup-now-button");
    if (!(await run(backupNow))) {
      setFocusTarget("backup-problem");
      return;
    }
    setNotice("Backup written.");
    announce("Backup written.");
  }

  async function handleCheckLock() {
    setFocusTarget("check-bot-lock");
    const next = await run(loadBackupStatus);
    if (!next) {
      return;
    }
    setNotice("Checked again.");
    announce(
      next.writer.state === "foreign"
        ? "Checked again. Another computer runs the bot."
        : next.writer.state === "own"
          ? "Checked again. This computer runs the bot."
          : "Checked again. No computer runs the bot.",
    );
  }

  async function handleCheckAgain() {
    setFocusTarget("restore-check-again");
    const next = await run(loadBackupStatus);
    if (next) {
      setNotice("Checked again.");
      announce("Checked again.");
    }
  }

  /** The host picks the version that stays current for one rebuilt track. */
  async function handleChooseVersion(trackCode: string, choice: "rebuilt" | "backup") {
    setFocusTarget(`reconcile-${trackCode}`);
    const next = await run(() => chooseRestoreVersion(trackCode, choice));
    if (next) {
      const codes = (next.restoreCheck?.reconciliation ?? []).map((row) => row.trackCode);
      announce(`${restoreTrack(trackNames, trackCode, codes)}: you kept the ${choice} version.`);
    }
  }

  async function handleRevealFolder() {
    setProblem(null);
    try {
      await revealBackupFolder();
    } catch (reason) {
      const next = describeHostError(reason);
      setProblem(next);
      setLive(next.message);
    }
  }

  const backups = status?.backups ?? [];
  const complete = backups.filter((item) => item.complete);
  const incomplete = backups.length - complete.length;
  const folderError = status?.folderError ?? null;
  const lastFailure = status?.lastFailure ?? null;
  const writer = status?.writer;
  const writerState = writer?.state ?? null;
  const lostLockAt = writer?.lostLockAt ?? null;
  const foreign = writerState === "foreign";
  const writerLabel = loading
    ? "Loading"
    : !writer
      ? "Unknown"
      : foreign
        ? "Another computer"
        : writerState === "own"
          ? "This computer"
          : "No computer";
  const writerTone = loading
    ? ("muted" as const)
    : foreign
      ? ("danger" as const)
      : lostLockAt
        ? ("warn" as const)
        : !writer
          ? ("warn" as const)
          : ("muted" as const);
  const writerHelp = loading
    ? "The app checks which computer runs the bot."
    : !writer
      ? "The app could not check where the bot runs. Choose Check again."
      : foreign
        ? `Another computer checked in at ${formatInstant(writer.heartbeatAt ?? 0, timezone)}. The bot stays off on this computer while the other computer checks in. If you stopped the other bot, wait 5 minutes, then choose Check again. Take over only if you cannot wait.`
        : lostLockAt
          ? `Another computer took over the bot at ${formatInstant(lostLockAt, timezone)} and the bot stopped on this computer. Choose Check again to clear the takeover, then ${tokenConfigured ? "Reconnect bot" : "add the bot key"} to start the bot.`
          : writerState === "own"
            ? tokenConfigured
              ? bot.kind === "online"
                ? `This computer runs the bot. Checked ${formatInstant(status?.checkedAt ?? 0, timezone)}.`
                : `This computer can run the bot, but it is not online. Choose Reconnect bot to start it. Checked ${formatInstant(status?.checkedAt ?? 0, timezone)}.`
              : "This computer can run the bot. Add the bot key to start the bot."
            : tokenConfigured
              ? `No computer runs the bot. Choose Reconnect bot to start it. Checked at ${formatInstant(status?.checkedAt ?? 0, timezone)}.`
              : "No computer runs the bot. Add the bot key to start the bot.";
  const writeBlocked = foreign || Boolean(lostLockAt);
  // The Bot runs on row explains the lock; this note only says why the
  // buttons above are off.
  const writeBlockReason = foreign
    ? "Backups and restore wait while another computer runs the bot."
    : lostLockAt
      ? "Backups and restore wait until you choose Check again."
      : null;
  const statusTone = loading
    ? ("muted" as const)
    : folderError
      ? ("danger" as const)
      : problem && !status
        ? ("danger" as const)
        : lastFailure || lostLockAt || foreign
          ? ("warn" as const)
          : status?.folderName
            ? ("ok" as const)
            : ("warn" as const);
  const statusLabel = loading
    ? "Loading"
    : folderError
      ? "Backup folder error"
      : problem && !status
        ? "Backup status unavailable"
        : lastFailure
          ? "Backups need attention"
          : foreign
            ? "Backups on another computer"
            : lostLockAt
              ? "Backups need attention"
              : status?.folderName
                ? "Backups on"
                : "No backup folder";

  function closeRestore() {
    const changed = restored;
    setDialog(null);
    if (changed) {
      setRestored(false);
      setReload((value) => value + 1);
      onRestored();
    }
  }

  function finishRestoreWithToken() {
    const changed = restored;
    setDialog(null);
    if (changed) {
      setRestored(false);
      setReload((value) => value + 1);
      onRestored();
    }
    if (changed && tokenConfigured && onReconnectBot) {
      onReconnectBot();
    } else {
      onEnterToken();
    }
  }

  return (
    <section
      className="card backup-card"
      aria-labelledby="backups-title"
      aria-busy={loading || busy}
      data-bot-state={bot.kind}
    >
      <div className="card__header">
        <div>
          <h2 id="backups-title" tabIndex={-1}>
            Backups and restore
          </h2>
          <p className="card__subtitle">
            Each backup holds participant data, stored track files, and the audit log. The app backs
            up before the event moves to a new stage and once a day while the app runs. Backups
            never hold the bot key.
          </p>
        </div>
        <StatusPill tone={statusTone}>{statusLabel}</StatusPill>
      </div>

      <p
        className="visually-hidden"
        role="status"
        aria-live="polite"
        aria-atomic="true"
        data-testid="backup-live"
        data-live-revision={liveRevision}
      >
        <span key={liveRevision}>{live}</span>
      </p>

      {notice ? (
        <p className="save-state">
          <Icon name="check" size={16} />
          {notice}
        </p>
      ) : null}

      {folderError ? <ProblemView problem={folderError} id="backup-problem" /> : null}
      {problem && !folderError ? <ProblemView problem={problem} id="backup-problem" /> : null}
      {lastFailure && !folderError && !problem ? (
        <ProblemView
          problem={{
            code: lastFailure.code,
            message: `The last backup failed at ${formatStamp(lastFailure.at, timezone)}. The app did not change your event data. ${lastFailureFixFor(lastFailure)}`,
            detail: lastFailure.detail,
          }}
          tone="warning"
        />
      ) : null}
      {status?.restoreCheck ? (
        <RestoreCheckPanel
          check={status.restoreCheck}
          timezone={timezone}
          bot={bot}
          busy={busy}
          onReconnect={tokenConfigured && onReconnectBot ? onReconnectBot : onEnterToken}
          onReplaceToken={() => onEnterToken("replace")}
          onCheckAgain={handleCheckAgain}
          onSendToOthers={() => setDialog("send-to-others")}
          onChooseVersion={handleChooseVersion}
          onOpenDecisions={onOpenDecisions}
          onOpenPeople={onOpenPeople}
        />
      ) : null}

      <div className="channel-map">
        <div className="channel-map__row">
          <div>
            <span className="field-label">Backup folder</span>
            <span className="field-help">
              {loading
                ? "The app reads the backup folder."
                : folderError
                  ? "The app cannot read the chosen folder."
                  : problem && !status
                    ? "The app cannot read the backup folder until the status loads. Choose Retry."
                    : status?.folderName
                      ? writeBlocked
                        ? foreign
                          ? "The app does not write here while another computer runs the bot."
                          : "The app does not write here until you choose Check again."
                        : "Keep this folder off this computer's disk and out of a cloud-synced folder."
                      : "Choose a folder on another disk or a USB drive, not a cloud-synced folder. Automatic backups are off until you choose a folder."}
            </span>
          </div>
          <span className="channel-map__value channel-map__value--path">
            {loading ? (
              <Skeleton width="128px" height={14} />
            ) : folderError ? (
              "Unavailable"
            ) : problem && !status ? (
              "Unknown"
            ) : status?.folderName ? (
              <FolderName name={status.folderName} />
            ) : (
              "No folder chosen"
            )}
          </span>
        </div>
        <div className="channel-map__row">
          <div>
            <span className="field-label">Bot runs on</span>
            <span className="field-help">{writerHelp}</span>
          </div>
          <div className="bot-lock">
            <StatusPill tone={writerTone} icon="lock">
              {writerLabel}
            </StatusPill>
            {!loading ? (
              <div className="bot-lock__actions">
                <Button
                  id="check-bot-lock"
                  variant="secondary"
                  icon="refresh"
                  readOnlyAllowed
                  disabled={busy}
                  onClick={handleCheckLock}
                >
                  Check again
                </Button>
                {foreign ? (
                  <button
                    id="takeover-open"
                    type="button"
                    data-read-only-allowed="true"
                    className="link-button link-button--danger"
                    disabled={busy}
                    onClick={() => setDialog("takeover")}
                  >
                    Take over
                  </button>
                ) : null}
              </div>
            ) : null}
          </div>
        </div>
      </div>

      <div className="settings-header-actions backup-card__actions">
        <Button
          id="backup-folder-button"
          variant={
            !status?.folderName && !folderError && !(problem && !status) ? "primary" : "secondary"
          }
          icon="folder"
          disabled={busy || loading || writeBlocked}
          describedBy={writeBlocked ? "backup-write-block" : undefined}
          onClick={handleChooseFolder}
        >
          {status?.folderName ? "Change folder" : "Choose folder"}
        </Button>
        <Button
          id="backup-now-button"
          variant={
            status?.folderName && !folderError && !status?.restoreCheck ? "primary" : "secondary"
          }
          icon="download"
          disabled={busy || loading || writeBlocked || !status?.folderName || Boolean(folderError)}
          describedBy={writeBlocked ? "backup-write-block" : undefined}
          onClick={handleBackupNow}
        >
          Back up now
        </Button>
        {!folderError && status?.folderName ? (
          <Button
            variant="secondary"
            icon="folder"
            readOnlyAllowed
            disabled={busy || loading}
            onClick={handleRevealFolder}
          >
            Open backup folder
          </Button>
        ) : null}
        <Button
          id="restore-open-button"
          variant="secondary"
          icon="refresh"
          disabled={busy || loading || writeBlocked}
          describedBy={writeBlocked ? "backup-write-block" : undefined}
          onClick={() => setDialog("restore")}
        >
          {status?.folderName ? "Restore from a backup" : "Restore from another computer's backup"}
        </Button>
        {folderError || (problem && !status) ? (
          <Button
            id="backup-retry-button"
            variant="primary"
            icon="refresh"
            readOnlyAllowed
            disabled={busy || loading}
            onClick={() => {
              setFocusTarget("backup-retry-button");
              setReload((value) => value + 1);
            }}
          >
            Retry
          </Button>
        ) : null}
      </div>

      {writeBlockReason ? (
        <p className="field-help backup-write-block" id="backup-write-block">
          <Icon name="lock" size={14} />
          {writeBlockReason}
        </p>
      ) : null}

      <div>
        <div className="backup-history__head">
          <h3 id="backup-history-title">Backup history</h3>
          {loading ? (
            <Skeleton width="72px" height={12} />
          ) : status && !folderError ? (
            <span>
              {incomplete > 0
                ? `${complete.length} complete, ${incomplete} incomplete`
                : backupCount(backups.length)}
            </span>
          ) : null}
        </div>
        {loading ? (
          <div className="backup-history__list" aria-hidden="true">
            {[0, 1, 2].map((row) => (
              <div className="backup-history__row" key={row}>
                <div className="backup-history__copy">
                  <Skeleton width="34%" height={12} />
                  <Skeleton width="52%" height={12} />
                </div>
                <Skeleton width="112px" height={12} />
              </div>
            ))}
          </div>
        ) : folderError ? (
          <p className="backup-history__empty">
            The app cannot show the backups until it reads the folder.
          </p>
        ) : problem && !status ? (
          <p className="backup-history__empty">
            The app cannot show the backups until it reads the status.
          </p>
        ) : !status?.folderName ? (
          <p className="backup-history__empty">
            No backups yet. Choose a folder, then choose Back up now. To start on a new computer,
            choose Restore from another computer's backup.
          </p>
        ) : backups.length === 0 ? (
          <p className="backup-history__empty">
            No backups in this folder. Choose Back up now to write the first backup.
          </p>
        ) : (
          <>
            {incomplete > 0 ? (
              <p className="backup-history__note">
                The last backup did not finish. The app cannot restore it. Choose Delete to remove
                it from the folder.
              </p>
            ) : null}
            <ul className="backup-history__list" role="list" aria-labelledby="backup-history-title">
              {backups.map((item) => (
                <li className="backup-history__row" key={item.id}>
                  <div className="backup-history__copy">
                    <span className="field-label">
                      {kindLabel[item.kind] ?? item.kind}
                      {item.complete ? "" : " · Incomplete"}
                    </span>
                    <span className="field-help">{eventsText(item)}</span>
                  </div>
                  <div className="backup-history__end">
                    <span className="backup-history__time">
                      {item.complete ? formatStamp(item.createdAt, timezone) : "Not written"}
                    </span>
                    {item.complete ? null : (
                      <Button
                        variant="quiet"
                        icon="trash"
                        ariaLabel="Delete the incomplete backup"
                        disabled={busy || loading}
                        onClick={() => {
                          setDeleteTarget(item);
                          setDialog("delete");
                        }}
                      >
                        Delete
                      </Button>
                    )}
                  </div>
                </li>
              ))}
            </ul>
          </>
        )}
      </div>

      {/* The destructive action stands alone, after the history. */}
      {backups.length > 0 && !writeBlocked && !folderError ? (
        <div className="bot-remove">
          <div>
            <span className="field-label">Delete all backups</span>
            <span className="field-help">
              Deletes every backup in this folder. The event data on this computer stays.
            </span>
          </div>
          <Button
            variant="danger"
            icon="trash"
            disabled={busy || loading}
            onClick={() => setDialog("purge")}
          >
            Delete all backups
          </Button>
        </div>
      ) : null}

      {dialog === "restore" ? (
        <RestoreWizard
          timezone={timezone}
          tokenConfigured={tokenConfigured}
          bot={bot}
          returnFocusId={restored ? "backups-title" : "restore-open-button"}
          onApplied={() => setRestored(true)}
          onBotStopped={onBotStopped}
          onClose={closeRestore}
          onEnterToken={finishRestoreWithToken}
        />
      ) : null}
      {dialog === "purge" ? (
        <TypedConfirm
          title="Delete all backups?"
          word="DELETE"
          action="Delete all backups"
          busyText="The app deletes every backup. Wait."
          returnFocusId="backups-title"
          onClose={() => setDialog(null)}
          onSuccess={() => {
            setNotice("All backups deleted.");
            announce("All backups deleted.");
          }}
          onConfirm={async (word) => {
            await apply(() => purgeBackups(word));
          }}
        >
          <p>
            This deletes {backupCount(backups.length)} in{" "}
            {status?.folderName ?? "the backup folder"} for every event, including backups for other
            events. The current event data stays. You cannot undo this.
          </p>
        </TypedConfirm>
      ) : null}
      {dialog === "delete" && deleteTarget ? (
        <DeleteBackupDialog
          folderName={status?.folderName ?? null}
          onClose={() => {
            setDialog(null);
            setDeleteTarget(null);
          }}
          onSuccess={() => {
            const message = "The incomplete backup is deleted.";
            setNotice(message);
            announce(message);
          }}
          onConfirm={async () => {
            await apply(() => deleteIncompleteBackup(deleteTarget.id));
          }}
        />
      ) : null}
      {dialog === "send-to-others" ? (
        <SendToOthersDialog
          waiting={
            status?.restoreCheck?.state === "waiting"
              ? null
              : (status?.restoreCheck?.unreadParticipants ?? 0)
          }
          onOpenPeople={
            onOpenPeople
              ? () => {
                  setDialog(null);
                  onOpenPeople();
                }
              : undefined
          }
          onClose={() => setDialog(null)}
          onConfirm={async () => {
            await apply(sendToOthers);
            setNotice(sendToOthersDone);
            announce(sendToOthersDone);
          }}
        />
      ) : null}
      {dialog === "takeover" ? (
        <TypedConfirm
          title="Run the bot on this computer?"
          word="TAKE OVER"
          action="Take over"
          busyText="The app moves the bot to this computer. Wait."
          returnFocusId="backups-title"
          allowedWhileReadOnly
          onClose={() => setDialog(null)}
          onSuccess={() => {
            setNotice("This computer now runs the bot.");
            announce("This computer now runs the bot.");
            onBotStopped();
          }}
          onConfirm={async (word) => {
            await apply(() => takeOverWriter(word));
          }}
        >
          <p>
            Stop the bot on the other computer first. Two bots for the same event send duplicate
            messages. The app records the takeover for every event on this computer. If you stopped
            the other bot, wait 5 minutes, then choose Check again. Take over only if you cannot
            wait. Then choose {tokenConfigured ? "Reconnect bot" : "Add bot key"} to start the bot.
          </p>
        </TypedConfirm>
      ) : null}
    </section>
  );
}

/** A finished check stays visible for 7 days. */
const RESTORE_SUMMARY_SECS = 7 * 86_400;

const sendToOthersDone = "The bot sends again to every participant whose DMs it read.";

function people(count: number): string {
  return count === 1 ? "1 participant" : `${count} participants`;
}

/** Why the check stopped, and what the host does next. */
function restoreBlockText(check: RestoreCheck): string {
  const who = people(check.unreadParticipants);
  switch (check.blockedReason) {
    case "other_bot":
      return "The bot that is connected now is not the bot that was connected when the backup was made, so it cannot read those DMs. Connect the same bot account as the backup. Backups never hold the bot key. Choose Paste a new key.";
    case "offline":
      return "The bot could not reach Discord, so it could not read its DMs. Choose Reconnect bot, or send to the others.";
    case "no_access":
      return `Discord did not let the bot read the DMs of ${who}. Choose Reconnect bot, or send to the others.`;
    case "partial":
      return `The bot could not read the DMs of ${who} back to the backup time. Choose Reconnect bot, or send to the others.`;
    default:
      return `The bot could not read the DMs of ${who}. Choose Reconnect bot, or send to the others.`;
  }
}

function decisionText(count: number): string {
  return count === 1 ? "1 turn needs a host decision" : `${count} turns need a host decision`;
}

/** The summary sentence names the decision; the row below carries the control. */
function withoutDecisionSentence(text: string): string {
  return text.replace(/ \d+ turns? needs? a host decision\./, "");
}

/** One track whose rebuilt version differs; the host picks (MSW-272). */
function ReconcileRow({
  delta,
  codes,
  busy,
  onChoose,
}: {
  delta: TrackDelta;
  /** Every rebuilt track on the screen, so hidden names number them. */
  codes: string[];
  busy: boolean;
  onChoose: (trackCode: string, choice: "rebuilt" | "backup") => void;
}) {
  const names = useTrackNames();
  const label = restoreTrack(names, delta.trackCode, codes);
  // D-124: a rebuilt-file reason can name the editor. Hide names masks it.
  const reason = names.hidden ? maskNames(names, delta.reason) : delta.reason;
  const direction =
    delta.direction === "ahead"
      ? `ahead of the backup (version ${delta.rebuiltVersion}, the backup has ${delta.backupVersion})`
      : "behind the backup";
  if (delta.choice) {
    return (
      <p className="restore-check__actions" id={`reconcile-${delta.trackCode}`}>
        <span className="field-label">
          {label}: you kept the {delta.choice} version.
        </span>
      </p>
    );
  }
  return (
    <div className="restore-check__actions" id={`reconcile-${delta.trackCode}`}>
      <p className="field-label">
        {label}: the rebuilt copy is {direction}. {reason} Choose the version that stays current.
      </p>
      <div className="chip-row">
        <Button
          variant="secondary"
          disabled={busy}
          onClick={() => onChoose(delta.trackCode, "rebuilt")}
        >
          Keep the rebuilt version
        </Button>
        <Button
          variant="secondary"
          disabled={busy}
          onClick={() => onChoose(delta.trackCode, "backup")}
        >
          Keep the backup version
        </Button>
      </div>
    </div>
  );
}

function RestoreCheckPanel({
  check,
  timezone,
  bot,
  busy,
  onReconnect,
  onReplaceToken,
  onCheckAgain,
  onSendToOthers,
  onChooseVersion,
  onOpenDecisions,
  onOpenPeople,
}: {
  check: RestoreCheck;
  timezone: string;
  bot: BotState;
  busy: boolean;
  onReconnect: () => void;
  onReplaceToken: () => void;
  onCheckAgain: () => void;
  onSendToOthers: () => void;
  onChooseVersion: (trackCode: string, choice: "rebuilt" | "backup") => void;
  onOpenDecisions?: () => void;
  onOpenPeople?: () => void;
}) {
  if (check.state === "finished") {
    const summary = check.summary;
    if (!summary || nowSecs() - summary.at > RESTORE_SUMMARY_SECS || !check.summaryText) {
      return null;
    }
    return (
      <div id="restore-check">
        <p className="save-state" role="status">
          <Icon name="check" size={16} />
          {withoutDecisionSentence(check.summaryText)} Checked at{" "}
          {formatStamp(summary.at, timezone)}.
        </p>
        {summary.decisions > 0 ? (
          <div className="restore-check__row">
            <span className="field-label">{decisionText(summary.decisions)}</span>
            <Button variant="primary" icon="caret-right" disabled={busy} onClick={onOpenDecisions}>
              Review in Mission control
            </Button>
          </div>
        ) : null}
        {check.reconciliation.length > 0 ? (
          <div id="restore-reconcile">
            {check.reconciliation.map((delta) => (
              <ReconcileRow
                key={`${delta.eventId}-${delta.trackCode}`}
                delta={delta}
                codes={check.reconciliation.map((row) => row.trackCode)}
                busy={busy}
                onChoose={onChooseVersion}
              />
            ))}
          </div>
        ) : null}
      </div>
    );
  }
  const backup = check.backupAt
    ? ` The backup is from ${formatStamp(check.backupAt, timezone)}.`
    : "";
  const noToken = bot.kind === "restored-no-token" || bot.kind === "not-configured";
  const reconnectLabel = noToken ? "Add bot key" : "Reconnect bot";
  if (check.state === "blocked") {
    return (
      <div id="restore-check">
        <ProblemView
          problem={{
            code: "MSW-BACKUP-008",
            message: `Restore check stopped. The bot sends nothing until it reads its own DMs.${backup} ${restoreBlockText(check)}`,
            detail: null,
          }}
        />
        <div className="settings-header-actions restore-check__actions">
          {check.blockedReason === "other_bot" ? (
            <Button
              id="restore-check-token"
              variant="primary"
              icon="bot"
              disabled={busy}
              onClick={onReplaceToken}
            >
              Paste a new key
            </Button>
          ) : (
            <Button
              id="restore-check-reconnect"
              variant="primary"
              icon="bot"
              disabled={busy}
              onClick={onReconnect}
            >
              {reconnectLabel}
            </Button>
          )}
          <Button
            id="send-to-others-open"
            variant="secondary"
            disabled={busy}
            onClick={onSendToOthers}
          >
            Send to the others
          </Button>
        </div>
      </div>
    );
  }
  if (check.state === "others") {
    return (
      <div className="warning warning--warn" role="status" id="restore-check">
        <Icon name="alert" size={18} />
        <p>
          The bot sends again to every participant whose DMs it read.{" "}
          {people(check.unreadParticipants)} still{" "}
          {check.unreadParticipants === 1 ? "waits" : "wait"}: the bot sends them no offer, no file,
          and no DM until it can read their DMs. To stop the wait, remove the participant in{" "}
          {onOpenPeople ? (
            <button
              type="button"
              className="link-button"
              aria-label="Open People"
              onClick={onOpenPeople}
            >
              People
            </button>
          ) : (
            "People"
          )}
          .
        </p>
      </div>
    );
  }
  const running = bot.kind === "online" || bot.kind === "connecting" || bot.kind === "reconnecting";
  return (
    <div className="warning warning--warn restore-check" role="status" id="restore-check">
      <Icon name="alert" size={18} />
      <div className="restore-check__body">
        <p className="restore-check__title">
          {running ? "Checking the bot's messages" : "The check waits for the bot"}
        </p>
        <p>
          {running
            ? `The bot reads its own DMs to find each track that it sent after the backup. It sends nothing until the check ends.${backup}`
            : `${bot.detail}${backup}`}
        </p>
        {running ? (
          <div
            className="restore-check__progress"
            role="progressbar"
            aria-label="Checking the bot's messages"
            aria-valuetext="The bot is checking its messages."
          >
            <span className="restore-check__bar" />
          </div>
        ) : null}
        <div className="settings-header-actions restore-check__actions">
          {running ||
          noToken ||
          bot.kind === "restored" ||
          bot.kind === "stopped" ||
          bot.kind === "offline" ? (
            <Button
              id="restore-check-reconnect"
              variant={running ? "secondary" : "primary"}
              icon="bot"
              disabled={busy}
              onClick={onReconnect}
            >
              {reconnectLabel}
            </Button>
          ) : null}
          <Button
            id="restore-check-again"
            variant="secondary"
            icon="refresh"
            readOnlyAllowed
            disabled={busy}
            onClick={onCheckAgain}
          >
            Check again
          </Button>
          <Button
            id="send-to-others-open"
            variant="secondary"
            disabled={busy}
            onClick={onSendToOthers}
          >
            Send to the others
          </Button>
        </div>
      </div>
    </div>
  );
}

function DeleteBackupDialog({
  folderName,
  onClose,
  onSuccess,
  onConfirm,
}: {
  folderName: string | null;
  onClose: () => void;
  onSuccess: () => void;
  onConfirm: () => Promise<void>;
}) {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<HostProblem | null>(null);

  async function confirm() {
    setBusy(true);
    setProblem(null);
    try {
      await onConfirm();
      onClose();
      window.setTimeout(onSuccess, 0);
    } catch (reason) {
      setProblem(describeHostError(reason));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      title="Delete this backup?"
      labelledBy="delete-backup-title"
      onClose={() => {
        if (!busy) {
          onClose();
        }
      }}
      closeDisabled={busy}
      initialFocusId="delete-backup-cancel"
      returnFocusId="backups-title"
      busy={busy}
      footer={
        <>
          <Button id="delete-backup-cancel" variant="secondary" disabled={busy} onClick={onClose}>
            Cancel
          </Button>
          <Button variant="danger" disabled={busy} onClick={confirm}>
            Delete
          </Button>
        </>
      }
    >
      <p>
        The app cannot restore this backup. It removes{" "}
        {folderName ? `the backup in ${folderName}` : "the backup"} from the folder. You cannot undo
        this.
      </p>
      {problem ? <ProblemView problem={problem} /> : null}
    </Dialog>
  );
}

function SendToOthersDialog({
  waiting,
  onClose,
  onOpenPeople,
  onConfirm,
}: {
  waiting: number | null;
  onClose: () => void;
  onOpenPeople?: () => void;
  onConfirm: () => Promise<void>;
}) {
  const [busy, setBusy] = useState(false);
  const [problem, setProblem] = useState<HostProblem | null>(null);
  const peopleLink = onOpenPeople ? (
    <button type="button" className="link-button" aria-label="Open People" onClick={onOpenPeople}>
      People
    </button>
  ) : (
    "People"
  );

  async function confirm() {
    setBusy(true);
    setProblem(null);
    try {
      await onConfirm();
      onClose();
    } catch (reason) {
      setProblem(describeHostError(reason));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      title="Send to the others?"
      labelledBy="send-to-others-title"
      onClose={() => {
        if (!busy) {
          onClose();
        }
      }}
      closeDisabled={busy}
      returnFocusId="backups-title"
      busy={busy}
      footer={
        <>
          <Button variant="secondary" disabled={busy} onClick={onClose}>
            Cancel
          </Button>
          <Button variant="primary" disabled={busy} onClick={confirm}>
            Send to the others
          </Button>
        </>
      }
    >
      <p>
        The bot sends again to every participant whose DMs it read.{" "}
        {waiting === null ? (
          <>
            If the bot has not read a person's DMs yet, they wait: the bot sends them no offer, no
            file, and no DM until it can read their DMs, or until you remove them in {peopleLink}.
          </>
        ) : (
          <>
            {people(waiting)} still {waiting === 1 ? "waits" : "wait"}: the bot sends them no offer,
            no file, and no DM until it can read their DMs, or until you remove them in {peopleLink}
            .
          </>
        )}{" "}
        The audit log records your choice.
      </p>
      {problem ? <ProblemView problem={problem} /> : null}
    </Dialog>
  );
}

function TypedConfirm({
  title,
  word,
  action,
  busyText,
  children,
  returnFocusId,
  onClose,
  onSuccess,
  onConfirm,
  allowedWhileReadOnly = false,
}: {
  title: string;
  word: string;
  action: string;
  busyText: string;
  children: React.ReactNode;
  returnFocusId: string;
  onClose: () => void;
  onSuccess: () => void;
  onConfirm: (word: string) => Promise<void>;
  /** The takeover itself is how a read-only host changes anything. */
  allowedWhileReadOnly?: boolean;
}) {
  const [typed, setTyped] = useState(
    isDemoMode() &&
      (new URLSearchParams(window.location.search).get("busy") === "1" ||
        new URLSearchParams(window.location.search).get("armed") === "1")
      ? word
      : "",
  );
  const [busy, setBusy] = useState(
    isDemoMode() && new URLSearchParams(window.location.search).get("busy") === "1",
  );
  const [problem, setProblem] = useState<HostProblem | null>(null);
  const matches = typed.trim() === word;

  useEffect(() => {
    if (busy) {
      document.getElementById("typed-confirm-title")?.focus();
    }
  }, [busy]);

  function requestClose() {
    if (!busy) {
      onClose();
    }
  }

  async function submit() {
    if (!matches || busy) {
      return;
    }
    setBusy(true);
    setProblem(null);
    try {
      await onConfirm(typed.trim());
      onClose();
      window.setTimeout(onSuccess, 0);
    } catch (reason) {
      setProblem(describeHostError(reason));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      title={title}
      labelledBy="typed-confirm-title"
      describedBy="typed-confirm-scope typed-confirm-instructions"
      onClose={requestClose}
      closeDisabled={busy}
      returnFocusId={returnFocusId}
      busy={busy}
      footer={
        <>
          <Button variant="secondary" readOnlyAllowed disabled={busy} onClick={requestClose}>
            Cancel
          </Button>
          <Button
            variant="danger"
            readOnlyAllowed={allowedWhileReadOnly}
            disabled={busy || !matches}
            onClick={submit}
          >
            {action}
          </Button>
        </>
      }
    >
      <div id="typed-confirm-scope">{children}</div>
      <p
        className="field-help"
        id="typed-confirm-busy"
        tabIndex={-1}
        role="status"
        aria-live="polite"
        aria-atomic="true"
      >
        {busy ? busyText : ""}
      </p>
      {problem ? <ProblemView problem={problem} /> : null}
      {!busy ? (
        <p className="dialog__warning" id="typed-confirm-instructions">
          Type <code>{word}</code> in capital letters to continue.
        </p>
      ) : null}
      <Field label="Confirmation" htmlFor="typed-confirm">
        <input
          id="typed-confirm"
          className="input"
          value={typed}
          autoComplete="off"
          disabled={busy}
          aria-invalid={typed.length > 0 && !matches}
          aria-describedby={[
            "typed-confirm-scope",
            !busy ? "typed-confirm-instructions" : null,
            typed.length > 0 && !matches ? "typed-confirm-hint" : null,
          ]
            .filter(Boolean)
            .join(" ")}
          onKeyDown={(event) => {
            stopEnter(event);
            if (event.key === "Enter" && matches) {
              void submit();
            }
          }}
          onChange={(event) => setTyped(event.target.value)}
        />
      </Field>
      {typed.length > 0 && !matches ? (
        <p className="field-error" id="typed-confirm-hint" role="alert">
          Type {word} in capital letters.
        </p>
      ) : null}
    </Dialog>
  );
}

const stalenessText: Record<Exclude<RestorePreview["staleness"], "older">, string> = {
  none: "This computer has no event data. The app installs the backup. The bot stops. There is no current data to replace, so the app makes no recovery folder.",
  same: "The backup matches the event data on this computer.",
  newer: "This backup has changes that this computer does not have.",
  diverged:
    "This backup comes from a different history. Before the bot sends again, it reads its own DMs and finds each track that each person already had. Restore only if you must.",
};

/** An old backup names the loss that the preview measured (MSW-272). */
function stalenessSentence(preview: RestorePreview): string {
  if (preview.staleness !== "older") {
    return stalenessText[preview.staleness];
  }
  const count = preview.loss.entries.length;
  const named =
    count === 0
      ? "The restore removes the changes after the backup."
      : count === 1
        ? "The restore removes 1 change."
        : `The restore removes ${count} changes.`;
  return `This backup is older than the event data on this computer. ${named} Before the bot sends again, it reads its own DMs and finds each track that it sent after the backup. Restore only if you must.`;
}

function RestoreWizard({
  timezone,
  tokenConfigured,
  bot,
  returnFocusId,
  onClose,
  onApplied,
  onBotStopped,
  onEnterToken,
}: {
  timezone: string;
  tokenConfigured: boolean;
  bot: BotState;
  returnFocusId?: string;
  onClose: () => void;
  onApplied: () => void;
  onBotStopped: () => void;
  onEnterToken: () => void;
}) {
  const [source, setSource] = useState<RestoreSource | null>(null);
  const [loading, setLoading] = useState(true);
  const [selected, setSelected] = useState<string | null>(null);
  const [preview, setPreview] = useState<RestorePreview | null>(null);
  const [done, setDone] = useState<RestoreDone | null>(null);
  const [busy, setBusy] = useState<"folder" | "preview" | "restore" | null>(null);
  const [problem, setProblem] = useState<HostProblem | null>(null);
  const [recoveryProblem, setRecoveryProblem] = useState<HostProblem | null>(null);
  const [restoreFailed, setRestoreFailed] = useState(false);
  const [restoreApplied, setRestoreApplied] = useState(false);
  const [sourceFailed, setSourceFailed] = useState(false);
  const [damaged, setDamaged] = useState<string | null>(null);
  const [live, setLive] = useState("");
  const [focusTarget, setFocusTarget] = useState<string | null>(null);
  const [overflowing, setOverflowing] = useState(false);
  const bodyRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    let cancelled = false;
    async function start() {
      try {
        const next = await loadRestoreSource();
        if (cancelled) {
          return;
        }
        setSource(next);
        setLoading(false);
        const first = next.backups.find((item) => item.complete);
        const pick = isDemoMode() ? new URLSearchParams(window.location.search).get("pick") : null;
        const chosen =
          pick === "transition"
            ? (next.backups.find((item) => item.complete && item.kind === "transition") ?? first)
            : first;
        if (chosen) {
          setSelected(chosen.id);
        }
        const step = isDemoMode()
          ? new URLSearchParams(window.location.search).get("restore")
          : null;
        if (
          !chosen ||
          (step !== "preview" &&
            step !== "done" &&
            step !== "error" &&
            step !== "damaged" &&
            step !== "failed" &&
            step !== "applied" &&
            step !== "busy" &&
            step !== "none")
        ) {
          return;
        }
        let checked: RestorePreview | null = null;
        setBusy("preview");
        setLive("The app checks the backup. This can take a minute.");
        try {
          checked = await previewRestore(chosen.id);
          if (!cancelled) {
            setPreview(checked);
            setLive(previewLive(checked));
          }
        } catch (reason) {
          if (!cancelled) {
            const nextProblem = describeHostError(reason);
            setProblem(nextProblem);
            setLive(`Check failed. ${nextProblem.message}`);
            if (nextProblem.code === "MSW-BACKUP-002") {
              setDamaged(chosen.id);
              setSelected(null);
            }
          }
        } finally {
          if (!cancelled) {
            setBusy(null);
          }
        }
        if (cancelled || !checked) {
          return;
        }
        if (step === "done") {
          onBotStopped();
          setBusy("restore");
          setLive("The app restores the backup. Do not close the app.");
          try {
            const result = await restoreBackup(chosen.id, "RESTORE");
            if (!cancelled) {
              setDone(result);
              setLive(doneLive(result, checked));
              onApplied();
              onBotStopped();
            }
          } catch (reason) {
            if (!cancelled) {
              const nextProblem = describeHostError(reason);
              setProblem(nextProblem);
              setRestoreFailed(true);
              const applied = nextProblem.code === "MSW-BACKUP-006";
              setRestoreApplied(applied);
              setLive(
                applied
                  ? "Backup restored with a warning. The backup is on this computer. The audit log is missing this restore."
                  : `Restore failed. ${nextProblem.message}`,
              );
              onBotStopped();
              if (nextProblem.code === "MSW-BACKUP-006") {
                onApplied();
              }
            }
          } finally {
            if (!cancelled) {
              setBusy(null);
            }
          }
        } else if (step === "failed" || step === "applied" || step === "busy") {
          onBotStopped();
          setBusy("restore");
          setLive("The app restores the backup. Do not close the app.");
          try {
            await restoreBackup(chosen.id, "RESTORE");
          } catch (reason) {
            if (!cancelled) {
              const nextProblem = describeHostError(reason);
              setProblem(nextProblem);
              setRestoreFailed(true);
              const applied = nextProblem.code === "MSW-BACKUP-006";
              setRestoreApplied(applied);
              setLive(
                applied
                  ? "Backup restored with a warning. The backup is on this computer. The audit log is missing this restore."
                  : `Restore failed. ${nextProblem.message}`,
              );
              onBotStopped();
              if (nextProblem.code === "MSW-BACKUP-006") {
                onApplied();
              }
            }
          } finally {
            if (!cancelled) {
              setBusy(null);
            }
          }
        }
      } catch (reason) {
        if (!cancelled) {
          const next = describeHostError(reason);
          setProblem({ ...next, message: restoreFolderError });
          setSourceFailed(true);
          setLoading(false);
          setBusy(null);
          setLive(`The app could not read the restore folder. ${next.message}`);
        }
      }
    }
    void start();
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    const body = bodyRef.current;
    if (!body) {
      return;
    }
    const check = () => {
      setOverflowing(body.scrollHeight > body.clientHeight + 1);
    };
    check();
    const frame = window.requestAnimationFrame(check);
    return () => window.cancelAnimationFrame(frame);
  }, [loading, source, preview, done, restoreApplied, problem, damaged]);

  const complete: BackupItem[] = source?.backups.filter((item) => item.complete) ?? [];
  const incomplete = (source?.backups.length ?? 0) - complete.length;
  const previewWarning =
    preview && (preview.staleness === "older" || preview.staleness === "diverged");
  const blockedNewer = preview ? isNewerVersion(preview.appVersion, APP_VERSION) : false;

  useEffect(() => {
    if (!focusTarget || busy) {
      return;
    }
    const frame = window.requestAnimationFrame(() => {
      const target =
        document.getElementById(focusTarget) ?? document.getElementById("restore-title");
      target?.focus();
      setFocusTarget(null);
    });
    return () => window.cancelAnimationFrame(frame);
  }, [focusTarget, busy]);

  useEffect(() => {
    if (!loading && source && complete.length === 0 && !done && !preview) {
      setFocusTarget("restore-choose-folder");
    }
  }, [loading, source, complete.length, done, preview]);

  useEffect(() => {
    if (!loading && source && complete.length > 0 && !preview && !done && !restoreApplied) {
      document.getElementById(`restore-backup-${selected}`)?.focus();
    }
  }, [loading, source, complete.length, selected, preview, done, restoreApplied]);

  useEffect(() => {
    if (preview && !done && !problem && busy === null) {
      document.getElementById("restore-preview-heading")?.focus();
    }
  }, [preview, done, problem, busy]);

  useEffect(() => {
    if (done) {
      document.getElementById("restore-title")?.focus();
    }
  }, [done]);

  useEffect(() => {
    if (problem && busy === null && !restoreApplied) {
      const frame = window.requestAnimationFrame(() => {
        document.getElementById("restore-problem")?.focus();
      });
      return () => window.cancelAnimationFrame(frame);
    }
  }, [problem, busy, restoreApplied]);

  useEffect(() => {
    if (restoreApplied) {
      document.getElementById("restore-title")?.focus();
    }
  }, [restoreApplied]);

  useEffect(() => {
    if (busy) {
      document.getElementById("restore-title")?.focus();
    }
  }, [busy]);

  function requestClose() {
    if (!busy) {
      onClose();
    }
  }

  /** Close onto the Backups card, where the copy says the result appears. */
  function goToCard() {
    onClose();
    window.setTimeout(() => {
      const heading = document.getElementById("backups-title");
      heading?.scrollIntoView?.({ block: "start" });
      heading?.focus();
    }, 0);
  }

  /** Close onto Check again, where the copy says the control is. */
  function goToCheckAgain() {
    onClose();
    window.setTimeout(() => {
      const button = document.getElementById("check-bot-lock");
      button?.scrollIntoView?.({ block: "center" });
      button?.focus();
    }, 0);
  }

  async function step<T>(
    phase: "folder" | "preview" | "restore",
    action: () => Promise<T>,
    apply: (value: T) => void,
  ) {
    setBusy(phase);
    setProblem(null);
    setRestoreFailed(false);
    setRestoreApplied(false);
    setLive(
      phase === "folder"
        ? "The app reads the restore folder."
        : phase === "preview"
          ? "The app checks the backup. This can take a minute."
          : "The app restores the backup. Do not close the app.",
    );
    try {
      apply(await action());
    } catch (reason) {
      const next = describeHostError(reason);
      if (phase === "folder") {
        setProblem({ ...next, message: restoreFolderError });
        setSourceFailed(true);
        setLive(`The app could not read the restore folder. ${next.message}`);
      } else if (phase === "restore") {
        setProblem(next);
        setRestoreFailed(true);
        const applied = next.code === "MSW-BACKUP-006";
        setRestoreApplied(applied);
        setLive(
          applied
            ? "Backup restored with a warning. The backup is on this computer. The audit log is missing this restore."
            : `Restore failed. ${next.message}`,
        );
        onBotStopped();
        if (next.code === "MSW-BACKUP-006") {
          onApplied();
        }
      } else {
        setProblem(next);
        // A backup that failed the check must not keep the danger Restore
        // button that its preview enabled.
        setPreview(null);
        setLive(`Check failed. ${next.message}`);
        if (next.code === "MSW-BACKUP-002") {
          setDamaged(selected);
          setSelected(null);
        }
      }
    } finally {
      setBusy(null);
    }
  }

  async function chooseFolder() {
    await step("folder", chooseRestoreFolder, (next) => {
      setSource(next);
      setSourceFailed(false);
      setDamaged(null);
      const first = next.backups.find((item) => item.complete);
      setSelected(first?.id ?? null);
      setPreview(null);
      setFocusTarget(first ? "restore-check-button" : "restore-choose-folder");
      setLive(
        next.folderName
          ? `Restore folder changed to ${next.folderName}. The backup folder does not change.`
          : "No restore folder is selected.",
      );
    });
  }

  async function retrySource() {
    setLoading(true);
    setProblem(null);
    setSourceFailed(false);
    setLive("The app reads the restore folder.");
    try {
      const next = await loadRestoreSource();
      setSource(next);
      setDamaged(null);
      const first = next.backups.find((item) => item.complete);
      setSelected(first?.id ?? null);
      setLoading(false);
      setLive(next.folderName ? "The restore folder is loaded." : "No restore folder is selected.");
    } catch (reason) {
      const next = describeHostError(reason);
      setProblem({ ...next, message: restoreFolderError });
      setSourceFailed(true);
      setLoading(false);
      setLive(`The app could not read the restore folder. ${next.message}`);
    }
  }

  function backToChoice() {
    setPreview(null);
    setProblem(null);
    setRestoreFailed(false);
    setRestoreApplied(false);
    setLive("");
    const next = complete.find((item) => item.id !== damaged);
    setFocusTarget(
      selected
        ? `restore-backup-${selected}`
        : next
          ? `restore-backup-${next.id}`
          : "restore-choose-folder",
    );
  }

  async function submitRestore() {
    if (!preview) {
      return;
    }
    onBotStopped();
    await step(
      "restore",
      () => restoreBackup(preview.id, "RESTORE"),
      (result) => {
        setDone(result);
        setLive(doneLive(result, preview));
        onApplied();
        onBotStopped();
      },
    );
  }

  /** A failed restore names Check backup; this is that action. */
  async function recheckPreview() {
    if (!preview) {
      return;
    }
    const id = preview.id;
    await step(
      "preview",
      () => previewRestore(id),
      (checked) => {
        setPreview(checked);
        setLive(previewLive(checked));
      },
    );
  }

  const applied = restoreFailed && restoreApplied;
  const footer =
    busy === "restore" ? (
      <p className="dialog__busy" role="status">
        <Icon name="refresh" size={16} className="dialog__busy-icon" />
        <span>Restoring… Do not close the app. A restore cannot be cancelled once it starts.</span>
      </p>
    ) : done || applied ? (
      <>
        <Button variant="secondary" onClick={onClose}>
          Close
        </Button>
        <Button id="restore-add-token" variant="primary" icon="bot" onClick={() => onEnterToken()}>
          {tokenConfigured ? "Reconnect bot" : "Add bot key"}
        </Button>
      </>
    ) : restoreFailed ? (
      <>
        <Button variant="secondary" disabled={busy !== null} onClick={() => onEnterToken()}>
          {tokenConfigured ? "Reconnect bot" : "Add bot key"}
        </Button>
        <Button
          id="restore-check-button"
          variant="primary"
          disabled={busy !== null}
          onClick={recheckPreview}
        >
          Check backup
        </Button>
      </>
    ) : preview ? (
      <>
        <Button variant="secondary" disabled={busy !== null} onClick={backToChoice}>
          Back
        </Button>
        {blockedNewer ? null : (
          <Button variant="danger" disabled={busy !== null} onClick={submitRestore}>
            Restore
          </Button>
        )}
      </>
    ) : (
      <>
        <Button variant="secondary" disabled={busy !== null} onClick={requestClose}>
          Cancel
        </Button>
        {sourceFailed ? (
          <>
            <Button variant="secondary" disabled={busy !== null || loading} onClick={chooseFolder}>
              Choose another folder
            </Button>
            <Button
              id="restore-retry-source"
              variant="primary"
              icon="refresh"
              disabled={busy !== null || loading}
              onClick={retrySource}
            >
              Retry
            </Button>
          </>
        ) : source && complete.length > 0 ? (
          <>
            <Button variant="secondary" disabled={busy !== null || loading} onClick={chooseFolder}>
              Choose another folder
            </Button>
            <Button
              id="restore-check-button"
              variant="primary"
              disabled={busy !== null || loading || !selected}
              describedBy={!selected ? "restore-check-help" : undefined}
              onClick={() =>
                selected
                  ? step(
                      "preview",
                      () => previewRestore(selected),
                      (checked) => {
                        setPreview(checked);
                        setLive(previewLive(checked));
                      },
                    )
                  : undefined
              }
            >
              Check backup
            </Button>
          </>
        ) : (
          <Button
            id="restore-choose-folder"
            variant="primary"
            icon="folder"
            disabled={busy !== null || loading}
            onClick={chooseFolder}
          >
            {source?.folderName ? "Choose another folder" : "Choose folder"}
          </Button>
        )}
      </>
    );

  const doneKind = preview?.kind ?? null;
  const dense = overflowing && !preview && !done && !restoreApplied;

  return (
    <Dialog
      title={done || applied ? "Backup restored" : "Restore from a backup"}
      labelledBy="restore-title"
      describedBy="restore-instructions"
      onClose={requestClose}
      closeDisabled={busy !== null}
      returnFocusId={returnFocusId}
      busy={busy !== null}
      bodyRef={bodyRef}
      footer={footer}
    >
      {problem ? null : (
        <p
          className="visually-hidden"
          role="status"
          aria-live="polite"
          aria-atomic="true"
          data-testid="restore-live"
        >
          {live}
        </p>
      )}
      {!applied && problem ? <ProblemView problem={problem} id="restore-problem" /> : null}
      {applied ? (
        <p id="restore-instructions">The backup is on this computer.</p>
      ) : done ? (
        <p id="restore-instructions">The app restored the backup.</p>
      ) : loading ? (
        <p id="restore-instructions">The app reads the backup folder.</p>
      ) : problem ? (
        <p className="visually-hidden" id="restore-instructions">
          The app reports a problem with the restore.
        </p>
      ) : (
        <p id="restore-instructions">
          The app checks the backup before it changes anything. The bot stops during the restore.
          Times show in {timezone}.
        </p>
      )}
      {busy === "folder" ? <p>The app reads the folder.</p> : null}
      {busy === "preview" ? <p>The app checks the backup. This can take a minute.</p> : null}

      {applied ? (
        <>
          <div className="warning warning--warn" role="status">
            <Icon name="alert" size={18} />
            <div>
              <p>The app could not write the audit entry. The audit log is missing this restore.</p>
              <p className="problem-detail">
                Error code <code>MSW-BACKUP-006</code>
              </p>
              {problem?.detail ? (
                <p className="problem-detail">Details for support: {problem.detail}</p>
              ) : null}
            </div>
          </div>
          <p>
            {eventCount(preview?.events.length ?? 0)} restored from {kindSentenceFor(preview?.kind)}{" "}
            at {formatStamp(preview?.createdAt ?? 0, timezone)} ({timezone})
            {source?.folderName ? (
              <>
                {" "}
                in{" "}
                <span className="folder-name-sentence">
                  <FolderName name={source.folderName} max={44} />.
                </span>
              </>
            ) : (
              "."
            )}
          </p>
          {preview && preview.events.length === 1 ? (
            <p>
              {preview.events[0].name} (
              {stateLabel[preview.events[0].state] ?? preview.events[0].state})
            </p>
          ) : preview && preview.events.length > 1 ? (
            <ul className="restore-events">
              {preview.events.map((event) => (
                <li key={`${event.name}-${event.state}`}>
                  {event.name} ({stateLabel[event.state] ?? event.state})
                </li>
              ))}
            </ul>
          ) : null}
          <p>
            {bot.detail}
            {tokenConfigured ? " The bot key stays in the operating system keychain." : ""}
          </p>
          {preview?.staleness !== "none" ? (
            <p>
              The app kept the replaced event data in a recovery folder.{" "}
              <button
                type="button"
                className="link-button"
                onClick={async () => {
                  setRecoveryProblem(null);
                  try {
                    await openRecoveryFolder();
                  } catch (reason) {
                    setRecoveryProblem(describeHostError(reason));
                  }
                }}
              >
                Open recovery folder
              </button>
            </p>
          ) : null}
          {recoveryProblem ? <ProblemView problem={recoveryProblem} /> : null}
        </>
      ) : done ? (
        <>
          <p>
            {eventCount(done.events.length)} restored from {kindSentenceFor(doneKind ?? undefined)}{" "}
            at {formatStamp(preview?.createdAt ?? 0, timezone)} ({timezone})
            {source?.folderName ? (
              <>
                {" "}
                in{" "}
                <span className="folder-name-sentence">
                  <FolderName name={source.folderName} max={44} />.
                </span>
              </>
            ) : (
              "."
            )}
          </p>
          {done.events.length === 1 ? (
            <p>
              {done.events[0].name} ({stateLabel[done.events[0].state] ?? done.events[0].state})
            </p>
          ) : done.events.length > 1 ? (
            <ul className="restore-events">
              {done.events.map((event) => (
                <li key={`${event.name}-${event.state}`}>
                  {event.name} ({stateLabel[event.state] ?? event.state})
                </li>
              ))}
            </ul>
          ) : null}
          {preview?.staleness === "none" ? (
            <>
              <p>
                The app installed the backup. There was no current event data to replace, so the app
                made no recovery folder.
              </p>
              <p>
                This does not set the backup folder. After the restore, choose a backup folder to
                turn on automatic backups.
              </p>
            </>
          ) : null}
          {done.checkPending ? (
            <p id="restore-check-note">
              The bot sends nothing until it reads its own DMs. It finds each track that it sent
              after the backup, so nobody gets a track again. The check starts when the bot starts.
              The{" "}
              <button type="button" className="link-button" onClick={goToCard}>
                Backups card
              </button>{" "}
              shows the result.
            </p>
          ) : null}
          <p>{bot.detail}</p>
          {tokenConfigured ? (
            <p>
              If it does not start,{" "}
              <button type="button" className="link-button" onClick={goToCheckAgain}>
                Check again
              </button>{" "}
              and Take over are on the Bot runs on row.
            </p>
          ) : null}
          {done.keptPrevious && preview?.staleness !== "none" ? (
            <p>
              The app kept the replaced event data in a recovery folder.{" "}
              <button
                type="button"
                className="link-button"
                onClick={async () => {
                  setRecoveryProblem(null);
                  try {
                    await openRecoveryFolder();
                  } catch (reason) {
                    setRecoveryProblem(describeHostError(reason));
                  }
                }}
              >
                Open recovery folder
              </button>
            </p>
          ) : null}
          {recoveryProblem ? <ProblemView problem={recoveryProblem} /> : null}
        </>
      ) : preview && !restoreFailed ? (
        <>
          <h3 className="dialog__step-title" id="restore-preview-heading" tabIndex={-1}>
            Check result
          </h3>
          {/* The outcome first, then which backup it was. A blocked backup
              does not claim a pass. */}
          <p id="restore-preview-summary">
            {blockedNewer ? (
              <>
                The backup holds the event data and {fileCount(preview.files)}. It is{" "}
                {kindSentenceFor(preview.kind)} from {formatStamp(preview.createdAt, timezone)} (
                {timezone})
              </>
            ) : (
              <>
                The check passed. The event data and {fileCount(preview.files)} match{" "}
                {kindSentenceFor(preview.kind)} from {formatStamp(preview.createdAt, timezone)} (
                {timezone})
              </>
            )}
            {source?.folderName ? (
              <>
                , in{" "}
                <span className="folder-name-sentence">
                  <FolderName name={source.folderName} max={44} />.
                </span>
              </>
            ) : (
              "."
            )}
            {!blockedNewer && preview.appVersion !== APP_VERSION
              ? ` This backup was made by app version ${preview.appVersion}. The app is version ${APP_VERSION}.`
              : ""}
          </p>
          <p id="restore-preview-events">Events: {eventsText(preview)}.</p>
          {blockedNewer ? (
            <p className="dialog__warning" id="restore-version-warning">
              This app cannot restore this backup. This backup was made by app version{" "}
              {preview.appVersion}. This app is version {APP_VERSION}. Update Monsquaz Swap and
              restart it. Then open Restore from a backup and choose Check backup.
            </p>
          ) : null}
          {blockedNewer ? null : (
            <div id="restore-preview-warning">
              {previewWarning ? (
                <div
                  className={`warning warning--${
                    preview.staleness === "diverged" ? "danger" : "warn"
                  }`}
                >
                  <Icon name="alert" size={18} />
                  <div>
                    <p>{stalenessSentence(preview)}</p>
                    {preview.staleness === "older" ? (
                      <LossList loss={preview.loss} timezone={timezone} />
                    ) : null}
                  </div>
                </div>
              ) : (
                <p className="field-help">{stalenessSentence(preview)}</p>
              )}
            </div>
          )}
          {/* One plain confirm: the replaced data is kept, so the host does
              not type a word (D-077). */}
          {!blockedNewer && busy !== "restore" ? (
            <p id="restore-consequence">
              {preview.staleness === "none" ? (
                <>
                  The app stops the bot and installs the backup for {eventsText(preview)}. This
                  computer has no event data, so the app makes no recovery folder.
                </>
              ) : (
                <>
                  The app stops the bot and replaces the event data for {eventsText(preview)} with
                  the backup's event data. The app keeps the current event data as a recovery copy
                  in the app's recovery folder on this computer. Changes made after this backup are
                  not in the backup. They are in the recovery copy.
                </>
              )}
            </p>
          ) : null}
        </>
      ) : (
        <>
          {source?.folderName ? (
            <>
              <p>
                Restore folder:{" "}
                <span className="folder-name-sentence">
                  <FolderName name={source.folderName} max={52} />.
                </span>
              </p>
              <p className="field-help">
                Choose a different restore folder. The backup folder does not change.
              </p>
            </>
          ) : null}
          {complete.length === 0 ? (
            <p>
              {sourceFailed
                ? "If the folder is on another computer, copy it to this computer first. The app lists only backups it can check."
                : source?.folderName
                  ? "This folder has no complete backup. Choose another folder. If the backup is on another computer, copy the folder to this computer first. The app lists only backups it can check."
                  : "No restore folder is selected. On a new computer, choose the folder with the backups. This does not set the backup folder. After the restore, choose a backup folder to turn on automatic backups."}
            </p>
          ) : (
            <>
              <p className="field-help" id="restore-check-help">
                Choose a backup to check.
                {damaged ? " A damaged backup is marked. Choose another backup." : ""}
                {dense
                  ? ` ${complete.length} complete ${
                      complete.length === 1 ? "backup" : "backups"
                    } in this folder.${
                      incomplete > 0
                        ? ` The app does not list ${incomplete} ${
                            incomplete === 1 ? "incomplete backup" : "incomplete backups"
                          }.`
                        : ""
                    }`
                  : ""}
              </p>
              <fieldset className="restore-options">
                <legend className="field-label">Backup</legend>
                {complete.map((item, index) => {
                  const isDamaged = damaged === item.id;
                  const isSelected = selected === item.id;
                  const isHover =
                    isDemoMode() &&
                    new URLSearchParams(window.location.search).get("hover") === "1" &&
                    index === 1;
                  return (
                    <label
                      key={item.id}
                      className={`restore-option${
                        isSelected ? " restore-option--selected" : ""
                      }${isDamaged ? " restore-option--damaged" : ""}${
                        isHover ? " restore-option--hover" : ""
                      }`}
                    >
                      <input
                        type="radio"
                        id={`restore-backup-${item.id}`}
                        name="restore-backup"
                        value={item.id}
                        checked={selected === item.id}
                        disabled={isDamaged}
                        onChange={() => {
                          setSelected(item.id);
                          setProblem(null);
                          setRestoreFailed(false);
                          setRestoreApplied(false);
                          // The old check belongs to the old backup: never
                          // let Restore act on a preview the host did not pick.
                          setPreview(null);
                          setLive("");
                        }}
                      />
                      <span>
                        {formatStamp(item.createdAt, timezone)} ·{" "}
                        {kindLabel[item.kind] ?? item.kind} · {eventsText(item)}
                        {isDamaged ? (
                          <span className="restore-option__damaged">
                            <Icon name="alert" size={13} />
                            Damaged
                          </span>
                        ) : null}
                      </span>
                    </label>
                  );
                })}
              </fieldset>
            </>
          )}
        </>
      )}
    </Dialog>
  );
}
