import { useEffect, useState } from "react";
import type {
  BackupItem,
  BackupStatus,
  HostProblem,
  RestoreDone,
  RestorePreview,
  RestoreSource,
  WriterStatus,
} from "../types";
import { Button, Dialog, Field, Skeleton, StatusPill } from "../components";
import { Icon } from "../icons";
import {
  backupNow,
  chooseBackupFolder,
  chooseRestoreFolder,
  describeHostError,
  isDemoMode,
  loadBackupStatus,
  loadRestoreSource,
  openRecoveryFolder,
  previewRestore,
  purgeBackups,
  restoreBackup,
  revealBackupFolder,
  takeOverWriter,
} from "../data/client";
import { formatDateTime } from "../i18n";

const kindLabel: Record<string, string> = {
  transition: "Before a stage change",
  daily: "Daily",
  manual: "Manual",
};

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
const restoreFolderError =
  "The app could not read the restore folder. The event data on this computer did not change. Choose another folder, then try again.";
const statusLoadError =
  "The app could not read the backup and bot lock status. Your event data is safe. Choose Retry.";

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
  return `Check passed. ${stalenessText[preview.staleness]}`;
}

function doneLive(done: RestoreDone, preview: RestorePreview | null): string {
  const kind = preview ? (kindLabel[preview.kind] ?? preview.kind) : "backup";
  return `Restore complete. ${eventCount(done.events.length)} restored from the ${kind} backup. The bot is stopped.`;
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
      <div
        className="warning warning--warn"
        role="status"
        id={id}
        tabIndex={id ? -1 : undefined}
      >
        <Icon name="alert" size={18} />
        <div>
          <p>{problem.message}</p>
          <p className="problem-detail">
            Error code <code>{problem.code}</code>
          </p>
          {problem.detail ? (
            <p className="problem-detail">
              Details for support: {problem.detail}
            </p>
          ) : null}
        </div>
      </div>
    );
  }
  return (
    <div
      className="field-error"
      role="alert"
      id={id}
      tabIndex={id ? -1 : undefined}
    >
      <p>{problem.message}</p>
      <p className="error-code">
        Error code <code>{problem.code}</code>
      </p>
      {problem.detail ? (
        <p className="problem-detail">
          Details for support: {problem.detail}
        </p>
      ) : null}
    </div>
  );
}

export function BackupCard({
  timezone,
  tokenConfigured,
  onEnterToken,
  onRestored,
  onBotStopped,
  onBotLock,
  onDialogChange,
  onDeleteAvailable,
}: {
  timezone: string;
  tokenConfigured: boolean;
  onEnterToken: () => void;
  onRestored: () => void;
  onBotStopped: () => void;
  onBotLock: (writer: WriterStatus) => void;
  onDialogChange?: (open: boolean) => void;
  onDeleteAvailable?: (available: boolean) => void;
}) {
  const [status, setStatus] = useState<BackupStatus | null>(null);
  const [loading, setLoading] = useState(true);
  const [reload, setReload] = useState(0);
  const [restored, setRestored] = useState(false);
  const [problem, setProblem] = useState<HostProblem | null>(null);
  const [notice, setNotice] = useState<string | null>(() =>
    isDemoMode() &&
    new URLSearchParams(window.location.search).get("notice") ===
      "folder-changed"
      ? "Backup folder changed. The backups in the old folder stay there. The app does not move them."
      : null,
  );
  const [live, setLive] = useState("");
  const [busy, setBusy] = useState(false);
  const [focusTarget, setFocusTarget] = useState<string | null>(null);
  const [dialog, setDialog] = useState<"restore" | "purge" | "takeover" | null>(
    () => {
      const value = new URLSearchParams(window.location.search).get("dialog");
      return value === "restore" || value === "purge" || value === "takeover"
        ? value
        : null;
    },
  );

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
  }, [reload]);

  useEffect(() => {
    if (status) {
      onBotLock(status.writer);
    }
  }, [status, onBotLock]);

  useEffect(() => {
    onDialogChange?.(dialog !== null);
  }, [dialog, onDialogChange]);

  useEffect(() => {
    if (new URLSearchParams(window.location.search).get("scroll") !== "backups") {
      return;
    }
    const frame = window.requestAnimationFrame(() => {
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
    return () => window.cancelAnimationFrame(frame);
  }, []);

  useEffect(() => {
    if (!focusTarget || busy || loading) {
      return;
    }
    const frame = window.requestAnimationFrame(() => {
      const target =
        document.getElementById(focusTarget) ??
        document.getElementById("backups-title");
      target?.focus();
      setFocusTarget(null);
    });
    return () => window.cancelAnimationFrame(frame);
  }, [focusTarget, busy, loading]);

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
      loadBackupStatus().then(setStatus).catch(() => undefined);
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
      setLive(message);
    } else {
      setLive("The backup folder did not change.");
    }
  }

  async function handleBackupNow() {
    if (writeBlocked) {
      return;
    }
    setFocusTarget("backup-now-button");
    if (!(await run(backupNow))) {
      return;
    }
    setNotice("Backup written.");
    setLive("Backup written.");
  }

  async function handleCheckLock() {
    setFocusTarget("check-bot-lock");
    const next = await run(loadBackupStatus);
    if (!next) {
      return;
    }
    setNotice("Bot lock checked.");
    setLive(
      next.writer.state === "foreign"
        ? "Bot lock checked. Another computer holds the bot lock."
        : next.writer.state === "own"
          ? "Bot lock checked. This computer holds the bot lock."
          : "Bot lock checked. No computer holds the bot lock.",
    );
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
    ? "The app checks which computer holds the bot lock."
    : !writer
      ? "The app could not read the bot lock. Choose Check bot lock."
      : foreign
        ? `Another computer checked in at ${formatDateTime(writer.heartbeatAt ?? 0, timezone)}. The bot stays off on this computer while the other computer checks in. The lock clears 5 minutes after the last check. You can wait 5 minutes, then choose Check bot lock. Take over only if you stopped the bot on that computer.`
        : writerState === "own"
          ? `This computer can run the bot. This does not mean the bot is online. Checked at ${formatDateTime(status?.checkedAt ?? 0, timezone)}.`
          : `No computer holds the bot lock. The bot can start on this computer. The lock clears 5 minutes after the last check. Checked at ${formatDateTime(status?.checkedAt ?? 0, timezone)}.`;
  const writeBlocked = foreign || Boolean(lostLockAt);
  const writeBlockReason = foreign
    ? "Another computer holds the bot lock and writes the backups. Choose Take over or Check bot lock before you change the folder or write a backup."
    : lostLockAt
      ? "Another computer took over. Choose Check bot lock, then Reconnect bot before you change the folder or write a backup."
      : null;
  const statusTone = loading
    ? ("muted" as const)
    : folderError
      ? ("danger" as const)
      : problem && !status
        ? ("danger" as const)
        : lastFailure || lostLockAt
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
        : lastFailure || lostLockAt
          ? "Backups need attention"
          : status?.folderName
            ? "Backups on"
            : "No backup folder";

  const deleteAvailable =
    backups.length > 0 && !foreign && !folderError;

  useEffect(() => {
    onDeleteAvailable?.(deleteAvailable);
  }, [deleteAvailable, onDeleteAvailable]);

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
    onEnterToken();
  }

  return (
    <section
      className="card backup-card"
      aria-labelledby="backups-title"
      aria-busy={loading || busy}
    >
      <div className="card__header">
        <div>
          <h2 id="backups-title" tabIndex={-1}>
            Backups and restore
          </h2>
          <p className="card__subtitle">
            Each backup holds participant data, stored track files, and the
            audit log. The app backs up before the event moves to a new stage
            and once a day while the app runs. Backups never hold the bot token.
            Do not use a cloud-synced folder. The cloud service can change files
            while the app writes them. Times show in {timezone}.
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
      >
        {live}
      </p>

      {notice ? (
        <p className="save-state">
          <Icon name="check" size={16} />
          {notice}
        </p>
      ) : null}

      {folderError ? <ProblemView problem={folderError} /> : null}
      {problem && !folderError ? <ProblemView problem={problem} /> : null}
      {lastFailure && !folderError && !problem ? (
        <ProblemView
          problem={{
            code: lastFailure.code,
            message: `The last backup failed at ${formatDateTime(lastFailure.at, timezone)}. The event data on this computer did not change. ${lastFailureFix}`,
            detail: lastFailure.detail,
          }}
          tone="warning"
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
                      ? "The app writes to the chosen folder. Backups in an earlier folder stay there. Keep one copy off this computer. A cloud-synced folder can change files during a backup."
                      : "Choose a folder on another disk or a USB drive. Automatic backups are off until you choose a folder."}{" "}
              The app keeps the newest {status?.keepTransition ?? 20} backups
              from stage changes and manual backups, and the newest{" "}
              {status?.keepDaily ?? 14} daily backups.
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
            <span className="field-label">Bot lock</span>
            <span className="field-help">{writerHelp}</span>
            {lostLockAt ? (
              <p className="bot-lock__history">
                <Icon name="alert" size={14} />
                <span>
                  Last lock: another computer took over at{" "}
                  {formatDateTime(lostLockAt, timezone)}. The bot stopped on
                  this computer.{" "}
                  {foreign
                    ? "The other computer still checks in. Wait 5 minutes or take over only if you stopped its bot."
                    : "The lock is free now. Choose Check bot lock, then Reconnect bot to start the bot on this computer."}
                </span>
              </p>
            ) : null}
          </div>
          <div className="bot-lock">
            <StatusPill tone={writerTone} icon="lock">
              {writerLabel}
            </StatusPill>
            {!loading ? (
              <div className="bot-lock__actions">
                <button
                  id="check-bot-lock"
                  type="button"
                  className="link-button"
                  disabled={busy}
                  onClick={handleCheckLock}
                >
                  Check bot lock
                </button>
                {foreign ? (
                  <Button
                    id="takeover-open"
                    variant="danger"
                    icon="lock"
                    disabled={busy}
                    onClick={() => setDialog("takeover")}
                  >
                    Take over
                  </Button>
                ) : writer ? (
                  <button
                    id="reconnect-bot"
                    type="button"
                    className="link-button"
                    disabled={busy}
                    onClick={onEnterToken}
                  >
                    Reconnect bot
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
            !status?.folderName && !folderError && !(problem && !status)
              ? "primary"
              : "secondary"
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
          variant={status?.folderName && !folderError ? "primary" : "secondary"}
          icon="download"
          disabled={
            busy ||
            loading ||
            writeBlocked ||
            !status?.folderName ||
            Boolean(folderError)
          }
          describedBy={writeBlocked ? "backup-write-block" : undefined}
          onClick={handleBackupNow}
        >
          Back up now
        </Button>
        {!folderError && status?.folderName ? (
          <Button
            variant="secondary"
            icon="folder"
            disabled={busy || loading}
            onClick={handleRevealFolder}
          >
            Reveal backup folder
          </Button>
        ) : null}
        <Button
          id="restore-open-button"
          variant="secondary"
          icon="refresh"
          disabled={busy || loading}
          onClick={() => setDialog("restore")}
        >
          {status?.folderName
            ? "Restore from a backup"
            : "Restore from another computer's backup"}
        </Button>
        {folderError || (problem && !status) ? (
          <Button
            id="backup-retry-button"
            variant="primary"
            icon="refresh"
            disabled={busy || loading}
            onClick={() => {
              setFocusTarget("backup-retry-button");
              setReload((value) => value + 1);
            }}
          >
            Retry
          </Button>
        ) : null}
        {backups.length > 0 && !foreign && !folderError ? (
          <Button
            variant="quiet"
            icon="trash"
            disabled={busy || loading}
            onClick={() => setDialog("purge")}
          >
            Delete all backups
          </Button>
        ) : null}
      </div>

      {writeBlockReason ? (
        <p className="field-help backup-write-block" id="backup-write-block">
          <Icon name="lock" size={14} />
          {writeBlockReason}
        </p>
      ) : null}

      <div className="backup-history">
        <div className="backup-history__head">
          <h3 id="backup-history-title">Backup history</h3>
          {!loading && status && !folderError ? (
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
            No backups yet. Choose a folder, then choose Back up now. To start
            on a new computer, choose Restore from another computer's backup.
          </p>
        ) : backups.length === 0 ? (
          <p className="backup-history__empty">
            No backups in this folder. Choose Back up now to write the first
            backup.
          </p>
        ) : (
          <>
            {incomplete > 0 ? (
              <p className="backup-history__note">
                The app did not finish an incomplete backup. It cannot restore
                it. The next backup replaces it.
              </p>
            ) : null}
            <ul
              className="backup-history__list"
              role="list"
              aria-labelledby="backup-history-title"
            >
              {backups.map((item) => (
                <li className="backup-history__row" key={item.id}>
                  <div className="backup-history__copy">
                    <span className="field-label">
                      {kindLabel[item.kind] ?? item.kind}
                      {item.complete ? "" : " · Incomplete"}
                    </span>
                    <span className="field-help">{eventsText(item)}</span>
                  </div>
                  <span className="backup-history__time">
                    {item.complete
                      ? formatDateTime(item.createdAt, timezone)
                      : "Not written"}
                  </span>
                </li>
              ))}
            </ul>
          </>
        )}
      </div>

      {dialog === "restore" ? (
        <RestoreWizard
          timezone={timezone}
          tokenConfigured={tokenConfigured}
          returnFocusId={
            restored ? "backups-title" : "restore-open-button"
          }
          onApplied={() => setRestored(true)}
          onBotStopped={onBotStopped}
          onClose={closeRestore}
          onEnterToken={finishRestoreWithToken}
        />
      ) : null}
      {dialog === "purge" ? (
        <TypedConfirm
          title="Delete all backups?"
          word="PURGE"
          action="Delete all backups"
          busyText="The app deletes every backup. Wait."
          returnFocusId="backups-title"
          onClose={() => setDialog(null)}
          onSuccess={() => {
            setNotice("All backups deleted.");
            setLive("All backups deleted.");
          }}
          onConfirm={async (word) => {
            await apply(() => purgeBackups(word));
          }}
        >
          <p>
            This deletes {backupCount(backups.length)} in{" "}
            {status?.folderName ?? "the backup folder"} for every event,
            including backups for other events. The current event data stays.
            You cannot undo this.
          </p>
        </TypedConfirm>
      ) : null}
      {dialog === "takeover" ? (
        <TypedConfirm
          title="Take over the bot lock?"
          word="TAKE OVER"
          action="Take over"
          busyText="The app takes over the bot lock. Wait."
          returnFocusId="backups-title"
          onClose={() => setDialog(null)}
          onSuccess={() => {
            setNotice("This computer now holds the bot lock.");
            setLive("This computer now holds the bot lock.");
            onBotStopped();
          }}
          onConfirm={async (word) => {
            await apply(() => takeOverWriter(word));
          }}
        >
          <p>
            Stop the bot on the other computer first. Two bots for the same
            event send duplicate messages. The app records the takeover for
            every event on this computer. The lock clears 5 minutes after the
            other computer's last check. You can wait 5 minutes instead. Then
            choose Reconnect bot to start the bot.
          </p>
        </TypedConfirm>
      ) : null}
    </section>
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
}) {
  const [typed, setTyped] = useState(
    isDemoMode() &&
      new URLSearchParams(window.location.search).get("busy") === "1"
      ? word
      : "",
  );
  const [busy, setBusy] = useState(
    isDemoMode() &&
      new URLSearchParams(window.location.search).get("busy") === "1",
  );
  const [problem, setProblem] = useState<HostProblem | null>(null);
  const matches = typed.trim() === word;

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
      onSuccess();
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
      initialFocusId="typed-confirm-title"
      onClose={requestClose}
      closeDisabled={busy}
      returnFocusId={returnFocusId}
      busy={busy}
      footer={
        <>
          <Button variant="secondary" disabled={busy} onClick={requestClose}>
            Cancel
          </Button>
          <Button
            variant="danger"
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
        role="status"
        aria-live="polite"
        aria-atomic="true"
      >
        {busy ? busyText : ""}
      </p>
      {problem ? <ProblemView problem={problem} /> : null}
      <p className="dialog__warning" id="typed-confirm-instructions">
        Type <code>{word}</code> in capital letters to continue.
      </p>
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
            "typed-confirm-instructions",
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

const stalenessText: Record<RestorePreview["staleness"], string> = {
  none: "This computer has no event data. The app installs the backup. The bot stops. There is no current data to replace, so the app makes no recovery folder.",
  same: "The backup matches the event data on this computer.",
  older:
    "This backup is older than the event data on this computer. The restore removes claims and submissions after the backup. A participant can receive a track that they already had. Restore only if you must.",
  newer: "This backup has changes that this computer does not have.",
  diverged:
    "This backup comes from a different history. The record of who had which track can be wrong. A participant can receive a track that they already had. Restore only if you must.",
};

function RestoreWizard({
  timezone,
  tokenConfigured,
  returnFocusId,
  onClose,
  onApplied,
  onBotStopped,
  onEnterToken,
}: {
  timezone: string;
  tokenConfigured: boolean;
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
  const [typed, setTyped] = useState("");
  const [busy, setBusy] = useState<"folder" | "preview" | "restore" | null>(
    null,
  );
  const [problem, setProblem] = useState<HostProblem | null>(null);
  const [recoveryProblem, setRecoveryProblem] = useState<HostProblem | null>(
    null,
  );
  const [restoreFailed, setRestoreFailed] = useState(false);
  const [restoreApplied, setRestoreApplied] = useState(false);
  const [sourceFailed, setSourceFailed] = useState(false);
  const [damaged, setDamaged] = useState<string | null>(null);
  const [live, setLive] = useState("");
  const [focusTarget, setFocusTarget] = useState<string | null>(null);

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
        if (first) {
          setSelected(first.id);
        }
        const step = isDemoMode()
          ? new URLSearchParams(window.location.search).get("restore")
          : null;
        if (
          !first ||
          (step !== "preview" &&
            step !== "done" &&
            step !== "error" &&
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
          checked = await previewRestore(first.id);
          if (!cancelled) {
            setPreview(checked);
            setLive(previewLive(checked));
          }
        } catch (reason) {
          if (!cancelled) {
            const nextProblem = describeHostError(reason);
            setProblem(nextProblem);
            setLive(`Check failed. ${nextProblem.message}`);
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
            const result = await restoreBackup(first.id, "RESTORE");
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
              setRestoreApplied(nextProblem.code === "MSW-BACKUP-006");
              setLive(`Restore failed. ${nextProblem.message}`);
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
        } else if (
          step === "failed" ||
          step === "applied" ||
          step === "busy"
        ) {
          onBotStopped();
          setBusy("restore");
          setLive("The app restores the backup. Do not close the app.");
          try {
            await restoreBackup(first.id, "RESTORE");
          } catch (reason) {
            if (!cancelled) {
              const nextProblem = describeHostError(reason);
              setProblem(nextProblem);
              setRestoreFailed(true);
              setRestoreApplied(nextProblem.code === "MSW-BACKUP-006");
              setLive(`Restore failed. ${nextProblem.message}`);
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

  const complete: BackupItem[] =
    source?.backups.filter((item) => item.complete) ?? [];
  const previewWarning =
    preview &&
    (preview.staleness === "older" || preview.staleness === "diverged");

  useEffect(() => {
    if (!focusTarget || busy) {
      return;
    }
    const frame = window.requestAnimationFrame(() => {
      const target =
        document.getElementById(focusTarget) ??
        document.getElementById("restore-title");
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
    if (problem && busy === null) {
      const frame = window.requestAnimationFrame(() => {
        document.getElementById("restore-problem")?.focus();
      });
      return () => window.cancelAnimationFrame(frame);
    }
  }, [problem, busy]);

  function requestClose() {
    if (!busy) {
      onClose();
    }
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
        setRestoreApplied(next.code === "MSW-BACKUP-006");
        setLive(`Restore failed. ${next.message}`);
        onBotStopped();
        if (next.code === "MSW-BACKUP-006") {
          onApplied();
        }
      } else {
        setProblem(next);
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
      setTyped("");
      setFocusTarget(
        first ? "restore-check-button" : "restore-choose-folder",
      );
      setLive(
        next.folderName
          ? `Restore folder changed to ${next.folderName}. The backup folder does not change.`
          : "No restore folder is selected.",
      );
    });
  }

  function backToChoice() {
    setPreview(null);
    setProblem(null);
    setRestoreFailed(false);
    setRestoreApplied(false);
    setTyped("");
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
    if (!preview || typed.trim() !== "RESTORE") {
      return;
    }
    onBotStopped();
    await step(
      "restore",
      () => restoreBackup(preview.id, typed.trim()),
      (result) => {
        setDone(result);
        setLive(doneLive(result, preview));
        onApplied();
        onBotStopped();
      },
    );
  }

  const footer = done ? (
    <>
      <Button variant="secondary" onClick={onClose}>
        Close
      </Button>
      <Button
        id="restore-add-token"
        variant="primary"
        icon="bot"
        onClick={onEnterToken}
      >
        {tokenConfigured ? "Reconnect bot" : "Add bot token"}
      </Button>
    </>
  ) : restoreFailed ? (
    <>
      <Button variant="secondary" disabled={busy !== null} onClick={backToChoice}>
        Choose another backup
      </Button>
      <Button
        id="restore-reconnect"
        variant="primary"
        icon="bot"
        disabled={busy !== null}
        onClick={onEnterToken}
      >
        {tokenConfigured ? "Reconnect bot" : "Add bot token"}
      </Button>
    </>
  ) : preview ? (
    <>
      <Button variant="secondary" disabled={busy !== null} onClick={backToChoice}>
        Back
      </Button>
      <Button
        variant="danger"
        disabled={busy !== null || typed.trim() !== "RESTORE"}
        onClick={submitRestore}
      >
        Restore
      </Button>
    </>
  ) : (
    <>
      <Button variant="secondary" disabled={busy !== null} onClick={requestClose}>
        Cancel
      </Button>
      {source && complete.length > 0 ? (
        <Button
          id="restore-check-button"
          variant="primary"
          disabled={busy !== null || loading || !selected}
          describedBy={!selected ? "restore-check-help" : undefined}
          onClick={() =>
            selected
              ? step("preview", () => previewRestore(selected), (checked) => {
                  setPreview(checked);
                  setLive(previewLive(checked));
                })
              : undefined
          }
        >
          Check backup
        </Button>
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

  const doneKind = preview ? (kindLabel[preview.kind] ?? preview.kind) : null;
  const describedBy = preview
    ? [
        "restore-preview-summary",
        "restore-preview-events",
        "restore-preview-warning",
        "restore-consequence",
        typed.length > 0 && typed.trim() !== "RESTORE"
          ? "restore-confirm-hint"
          : null,
      ]
        .filter(Boolean)
        .join(" ")
    : undefined;
  const dense = complete.length > 4 && !preview && !done;

  return (
    <Dialog
      title={done ? "Backup restored" : "Restore from a backup"}
      labelledBy="restore-title"
      describedBy="restore-instructions"
      initialFocusId="restore-title"
      bodyClassName={dense ? "dialog__body--scroll-cue" : ""}
      onClose={requestClose}
      closeDisabled={busy !== null}
      returnFocusId={returnFocusId}
      busy={busy !== null}
      footer={footer}
    >
      <p
        className="visually-hidden"
        role="status"
        aria-live="polite"
        aria-atomic="true"
        data-testid="restore-live"
      >
        {live}
      </p>
      {problem ? (
        <ProblemView problem={problem} id="restore-problem" />
      ) : null}
      {restoreApplied && problem ? (
        <p>
          The backup is now on this computer. The audit entry is the only part
          that failed.
        </p>
      ) : null}
      {done ? (
        <p id="restore-instructions">
          The app restored the backup. The bot is off.
        </p>
      ) : loading ? (
        <p id="restore-instructions">The app reads the backup folder.</p>
      ) : (
        <p id="restore-instructions">
          The app checks the backup before it changes anything. The bot stops
          during the restore. Times show in {timezone}.
        </p>
      )}
      {busy === "folder" ? <p>The app reads the folder.</p> : null}
      {busy === "preview" ? (
        <p>The app checks the backup. This can take a minute.</p>
      ) : null}
      {busy === "restore" ? (
        <p>The app restores the backup. Do not close the app.</p>
      ) : null}

      {done ? (
        <>
          <p>
            {eventCount(done.events.length)} restored from the {doneKind} backup
            at {formatDateTime(preview?.createdAt ?? 0, timezone)} ({timezone})
            {source?.folderName ? (
              <>
                {" "}
                in <FolderName name={source.folderName} max={44} />
              </>
            ) : null}
            . The bot is off.
          </p>
          {done.events.length === 1 ? (
            <p>
              {done.events[0].name} (
              {stateLabel[done.events[0].state] ?? done.events[0].state})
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
            <p>
              The app installed the backup. There was no current event data to
              replace, so the app made no recovery folder.
            </p>
          ) : null}
          {tokenConfigured ? (
            <>
              <p>
                The app stopped the bot. Choose Reconnect bot to start the bot.
                The bot token stays in the operating system keychain.
              </p>
              <p>
                If the bot does not start, find Bot lock in this card. Stop the
                bot on the other computer, then choose Take over.
              </p>
            </>
          ) : (
            <p>
              This computer has no bot token. Add the token to connect the bot.
              The app can start the bot after the token is added.
            </p>
          )}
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
      ) : preview ? (
        <>
          <h3
            className="dialog__step-title"
            id="restore-preview-heading"
            tabIndex={-1}
          >
            Check result
          </h3>
          <p id="restore-preview-summary">
            {kindLabel[preview.kind] ?? preview.kind} backup from{" "}
            {formatDateTime(preview.createdAt, timezone)} ({timezone})
            {source?.folderName ? (
              <>
                {" "}
                in <FolderName name={source.folderName} max={44} />
              </>
            ) : null}
            . The check passed for the event data and {preview.files}{" "}
            {preview.files === 1 ? "file" : "files"}. The app version was{" "}
            {preview.appVersion}.
          </p>
          <p id="restore-preview-events">Events: {eventsText(preview)}.</p>
          <div id="restore-preview-warning">
            {previewWarning ? (
              <div
                className={`warning warning--${
                  preview.staleness === "diverged" ? "danger" : "warn"
                }`}
              >
                <Icon name="alert" size={18} />
                <div>
                  <p>
                    {stalenessText[preview.staleness]}
                    {preview.staleness === "older"
                      ? ` The current event data has ${preview.newerEntries} newer audit ${preview.newerEntries === 1 ? "entry" : "entries"}.`
                      : ""}
                  </p>
                </div>
              </div>
            ) : (
              <p className="field-help">{stalenessText[preview.staleness]}</p>
            )}
          </div>
          {!restoreFailed ? (
            <>
              <p className="dialog__warning" id="restore-consequence">
                {preview.staleness === "none" ? (
                  <>
                    The app stops the bot and installs the backup. This computer
                    has no event data, so there is no recovery folder. Type{" "}
                    <code>RESTORE</code> in capital letters to continue.
                  </>
                ) : (
                  <>
                    The app stops the bot and replaces the event data. The app
                    keeps the replaced event data in a recovery folder. Type{" "}
                    <code>RESTORE</code> in capital letters to continue.
                  </>
                )}
              </p>
              <Field label="Confirmation" htmlFor="restore-confirm">
                <input
                  id="restore-confirm"
                  className="input"
                  value={typed}
                  autoComplete="off"
                  disabled={busy !== null}
                  aria-invalid={typed.length > 0 && typed.trim() !== "RESTORE"}
                  aria-describedby={describedBy}
                  onKeyDown={(event) => {
                    stopEnter(event);
                    if (event.key === "Enter" && typed.trim() === "RESTORE") {
                      void submitRestore();
                    }
                  }}
                  onChange={(event) => setTyped(event.target.value)}
                />
              </Field>
              {typed.length > 0 && typed.trim() !== "RESTORE" ? (
                <p
                  className="field-error"
                  id="restore-confirm-hint"
                  role="alert"
                >
                  Type RESTORE in capital letters.
                </p>
              ) : null}
            </>
          ) : null}
        </>
      ) : (
        <>
          {source?.folderName ? (
            <>
              <p>
                Folder: <FolderName name={source.folderName} max={52} />.{" "}
                {complete.length > 0 ? (
                  <button
                    type="button"
                    className="link-button"
                    disabled={busy !== null}
                    onClick={chooseFolder}
                  >
                    Choose another folder
                  </button>
                ) : null}
              </p>
              <p className="field-help">
                Choose a different restore folder. The backup folder does not
                change.
              </p>
            </>
          ) : null}
          {complete.length === 0 ? (
            <p>
              {sourceFailed
                ? "Choose another folder. If the folder is on another computer, copy it to this computer first. The app lists only backups it can check."
                : source?.folderName
                  ? "This folder has no complete backup. Choose another folder. If the backup is on another computer, copy the folder to this computer first. The app lists only backups it can check."
                  : "No backup folder is selected. On a new computer, choose the backup folder from your other computer. Choose folder."}
            </p>
          ) : (
            <>
              <p className="field-help" id="restore-check-help">
                Choose a backup to check.
                {selected ? " The newest complete backup is selected." : ""}
                {damaged
                  ? " A damaged backup is marked. Choose another backup."
                  : ""}
                {dense
                  ? ` ${complete.length} backups in this folder. Scroll for more.`
                  : ""}
              </p>
              <fieldset className="restore-options">
                <legend className="field-label">Backup</legend>
                {complete.map((item) => {
                  const isDamaged = damaged === item.id;
                  const isSelected = selected === item.id;
                  return (
                    <label
                      key={item.id}
                      className={`restore-option${
                        isSelected ? " restore-option--selected" : ""
                      }${isDamaged ? " restore-option--damaged" : ""}`}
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
                          setLive("");
                        }}
                      />
                      <span>
                        {formatDateTime(item.createdAt, timezone)} ·{" "}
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
