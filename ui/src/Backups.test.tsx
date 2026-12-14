import { readFileSync } from "node:fs";
import packageInfo from "../package.json";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { BackupCard } from "./views/Backups";
import { TrackNamesContext } from "./trackNames";
import { botState, type BotState } from "./botState";
import {
  backupNow,
  chooseBackupFolder,
  chooseRestoreVersion,
  deleteIncompleteBackup,
  loadBackupStatus,
  loadRestoreSource,
  openRecoveryFolder,
  previewRestore,
  purgeBackups,
  restoreBackup,
  sendToOthers,
  takeOverWriter,
} from "./data/client";
import type { BackupStatus, RestorePreview } from "./types";

vi.mock("./data/client", () => ({
  isDemoMode: () => true,
  describeHostError: (error: unknown, fallback = "MSW-UI-001") => {
    if (error && typeof error === "object" && "code" in error && "message" in error) {
      const value = error as {
        code: string;
        message: string;
        detail?: string | null;
      };
      return {
        code: value.code,
        message: value.message,
        detail: value.detail ?? null,
      };
    }
    if (error instanceof Error) {
      return { code: fallback, message: error.message, detail: null };
    }
    return { code: fallback, message: String(error), detail: null };
  },
  backupNow: vi.fn(),
  chooseBackupFolder: vi.fn(),
  chooseRestoreVersion: vi.fn(),
  chooseRestoreFolder: vi.fn(),
  deleteIncompleteBackup: vi.fn(),
  loadBackupStatus: vi.fn(),
  loadRestoreSource: vi.fn(),
  openRecoveryFolder: vi.fn().mockResolvedValue(undefined),
  previewRestore: vi.fn(),
  purgeBackups: vi.fn(),
  restoreBackup: vi.fn(),
  revealBackupFolder: vi.fn().mockResolvedValue(undefined),
  sendToOthers: vi.fn(),
  takeOverWriter: vi.fn(),
}));

const T0 = 1_800_000_000;

const onlineBot: BotState = botState({
  configured: true,
  restored: false,
  writer: { state: "own", heartbeatAt: T0, lostLockAt: null },
  gateway: {
    state: "online",
    attempt: 0,
    lastError: null,
    connectedAt: T0,
    handlerErrors: 0,
  },
});

function status(overrides: Partial<BackupStatus> = {}): BackupStatus {
  return {
    folderName: "Swap backups",
    folderError: null,
    lastFailure: null,
    checkedAt: T0 - 15,
    keepTransition: 20,
    keepDaily: 14,
    backups: [
      {
        id: "backup-daily",
        kind: "daily",
        createdAt: T0,
        complete: true,
        events: [{ name: "Night Shift Vol. 2", state: "active" }],
      },
      {
        id: "backup-transition",
        kind: "transition",
        createdAt: T0 - 86_400,
        complete: true,
        events: [{ name: "Night Shift Vol. 2", state: "signup" }],
      },
    ],
    writer: {
      state: "own",
      heartbeatAt: T0 - 120,
      lostLockAt: null,
    },
    restoreCheck: null,
    ...overrides,
  };
}

const preview: RestorePreview = {
  id: "backup-daily",
  kind: "daily",
  createdAt: T0,
  appVersion: packageInfo.version,
  files: 31,
  events: [{ name: "Night Shift Vol. 2", state: "active" }],
  staleness: "older",
  loss: {
    entries: [
      {
        eventId: "evt-1",
        kind: "extension",
        action: "Extension approved",
        at: T0 - 3 * 3600,
        trackCode: "S7F3A",
        participantId: "user-0",
        participantName: "User 0",
        subject: "Extension",
      },
      {
        eventId: "evt-1",
        kind: "skip",
        action: "Participant skipped",
        at: T0 - 2 * 3600,
        trackCode: "SZH9NU",
        participantId: "user-1",
        participantName: "User 1",
        subject: "SZH9NU",
      },
      {
        eventId: "evt-1",
        kind: "title",
        action: "Track title set",
        at: T0 - 90 * 60,
        trackCode: "S7QJLL",
        participantId: "user-2",
        participantName: "User 2",
        subject: "S7QJLL",
      },
      {
        eventId: "evt-1",
        kind: "reassignment",
        action: "Schedule edited",
        at: T0 - 30 * 60,
        trackCode: "S4WMPA",
        participantId: "user-3",
        participantName: "User 3",
        subject: "Schedule",
      },
    ],
    tracks: ["S7F3A", "SZH9NU", "S7QJLL", "S4WMPA"],
    people: [
      { userId: "user-0", displayName: "User 0" },
      { userId: "user-1", displayName: "User 1" },
      { userId: "user-2", displayName: "User 2" },
      { userId: "user-3", displayName: "User 3" },
    ],
  },
};

function renderCard({
  onRestored = vi.fn(),
  onEnterToken = vi.fn(),
  onBotStopped = vi.fn(),
  onBotLock = vi.fn(),
  onOpenDecisions = vi.fn(),
  onOpenPeople = vi.fn(),
  tokenConfigured = true,
  hiddenNames = false,
  bot = botState({
    configured: tokenConfigured,
    restored: false,
    writer: status().writer,
    gateway: {
      state: "online",
      attempt: 0,
      lastError: null,
      connectedAt: T0,
      handlerErrors: 0,
    },
  }),
}: {
  onRestored?: () => void;
  onEnterToken?: (intent?: "replace") => void;
  onBotStopped?: () => void;
  onBotLock?: (writer: BackupStatus["writer"] | "unknown") => void;
  onOpenDecisions?: () => void;
  onOpenPeople?: () => void;
  tokenConfigured?: boolean;
  hiddenNames?: boolean;
  bot?: BotState;
} = {}) {
  return render(
    <TrackNamesContext.Provider value={{ owners: {}, hidden: hiddenNames }}>
      <BackupCard
        timezone="Europe/Stockholm"
        tokenConfigured={tokenConfigured}
        bot={bot}
        onRestored={onRestored}
        onEnterToken={onEnterToken}
        onBotStopped={onBotStopped}
        onBotLock={onBotLock}
        onOpenDecisions={onOpenDecisions}
        onOpenPeople={onOpenPeople}
      />
    </TrackNamesContext.Provider>,
  );
}

async function openRestore(name = "Restore from a backup") {
  await screen.findByText("Swap backups");
  fireEvent.click(screen.getByRole("button", { name }));
  return screen.findByRole("dialog", { name: "Restore from a backup" });
}

async function openRestoreList(name = "Restore from a backup") {
  const dialog = await openRestore(name);
  await within(dialog).findByRole("button", { name: "Check backup" });
  return dialog;
}

beforeEach(() => {
  window.history.replaceState({}, "", "/");
  vi.mocked(loadBackupStatus).mockReset().mockResolvedValue(status());
  vi.mocked(loadRestoreSource).mockReset().mockResolvedValue({
    folderName: "Swap backups",
    backups: status().backups,
  });
  vi.mocked(previewRestore).mockReset().mockResolvedValue(preview);
  vi.mocked(restoreBackup).mockReset().mockResolvedValue({
    events: preview.events,
    keptPrevious: true,
    checkPending: true,
  });
  vi.mocked(backupNow).mockReset().mockResolvedValue(status());
  vi.mocked(chooseBackupFolder).mockReset().mockResolvedValue(status());
  vi.mocked(purgeBackups)
    .mockReset()
    .mockResolvedValue({
      ...status(),
      backups: [],
    });
  vi.mocked(takeOverWriter).mockReset().mockResolvedValue(status());
});

describe("BackupCard", () => {
  // scenario: The host makes a backup on request
  // scenario: The app shows the backup history
  it("writes a backup, announces it, and restores focus", async () => {
    renderCard();
    expect(await screen.findByText("Swap backups")).toBeInTheDocument();
    expect(screen.getByText("2 backups")).toBeInTheDocument();
    expect(screen.getAllByText("Before a stage change")[0]).toBeInTheDocument();

    const created = status();
    created.backups = [
      {
        id: "backup-manual",
        kind: "manual",
        createdAt: T0 + 60,
        complete: true,
        events: [{ name: "Night Shift Vol. 2", state: "active" }],
      },
      ...created.backups,
    ];
    vi.mocked(backupNow).mockResolvedValue(created);
    fireEvent.click(screen.getByRole("button", { name: "Back up now" }));

    expect(await screen.findByText("3 backups")).toBeInTheDocument();
    expect(screen.getAllByText("Backup written.").length).toBeGreaterThan(0);
    // The live region updates a tick after the notice (load-dependent).
    await waitFor(() =>
      expect(screen.getByTestId("backup-live")).toHaveTextContent("Backup written."),
    );
    await waitFor(() => expect(screen.getByRole("button", { name: "Back up now" })).toHaveFocus());
  });

  it("shows the empty first-run state and points to a backup from another computer", async () => {
    vi.mocked(loadBackupStatus).mockResolvedValue(status({ folderName: null, backups: [] }));
    renderCard();

    expect(await screen.findByText("No folder chosen")).toBeInTheDocument();
    expect(screen.getByText(/Choose a folder on another disk/i)).toBeInTheDocument();
    expect(
      screen.getByText(/Automatic backups are off until you choose a folder/i),
    ).toBeInTheDocument();
    expect(screen.getAllByText(/Restore from another computer's backup/i).length).toBeGreaterThan(
      0,
    );
    expect(screen.getByRole("button", { name: "Choose folder" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Back up now" })).toBeDisabled();
    expect(screen.queryByRole("button", { name: "Delete all backups" })).not.toBeInTheDocument();
    expect(screen.getByText("No backup folder")).toBeInTheDocument();
  });

  it("keeps the bot lock and restore visible on a folder error", async () => {
    vi.mocked(loadBackupStatus).mockResolvedValue(
      status({
        folderError: {
          code: "MSW-BACKUP-001",
          message:
            "The app cannot read the backup folder. Connect the drive, then choose Retry. If the folder moved, choose Change folder. The app did not change your event data while the backup fails.",
          detail: "The folder is not readable.",
        },
      }),
    );
    renderCard();

    expect(await screen.findByText("Backup folder error")).toBeInTheDocument();
    expect(
      screen.getByText(/did not change your event data while the backup fails/i),
    ).toBeInTheDocument();
    expect(screen.getByText("Unavailable")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Retry" })).toBeEnabled();
    expect(screen.getByRole("button", { name: "Back up now" })).toBeDisabled();
    expect(screen.getByText("Bot runs on")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Restore from a backup" })).toBeEnabled();
    expect(screen.queryByRole("button", { name: "Delete all backups" })).not.toBeInTheDocument();
  });

  it("shows a status-load error and refocuses the heading after Retry", async () => {
    vi.mocked(loadBackupStatus)
      .mockRejectedValueOnce({
        code: "MSW-UI-001",
        message: "The app did not answer.",
        detail: null,
      })
      .mockResolvedValue(status());
    renderCard();

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("could not read the backups or check where the bot runs");
    expect(screen.getByText("Backup status unavailable")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByText("Swap backups")).toBeInTheDocument();
    await waitFor(() =>
      expect(screen.getByRole("heading", { name: "Backups and restore" })).toHaveFocus(),
    );
  });

  it("keeps focus on Retry when the status still fails", async () => {
    const failure = {
      code: "MSW-UI-001",
      message: "The app did not answer.",
      detail: null,
    };
    vi.mocked(loadBackupStatus).mockRejectedValueOnce(failure).mockRejectedValueOnce(failure);
    renderCard();
    await screen.findByRole("alert");
    const retry = screen.getByRole("button", { name: "Retry" });
    fireEvent.click(retry);
    await waitFor(() => expect(retry).toHaveFocus());
  });

  // scenario: The app shows the last backup failure
  it("names a full drive in the last-failure fix", async () => {
    vi.mocked(loadBackupStatus).mockResolvedValue(
      status({
        lastFailure: {
          at: T0 - 1_200,
          code: "MSW-BACKUP-003",
          message:
            "The app could not write the backup. The app did not change your event data. The backup drive is full. Free disk space, then choose Back up now.",
          detail: "No space left on the drive.",
        },
      }),
    );
    renderCard();

    expect(await screen.findByText("Backups need attention")).toBeInTheDocument();
    expect(screen.getByText(/The backup drive is full\. Free disk space/i)).toBeInTheDocument();
    expect(screen.queryByText(/folder is writable/i)).not.toBeInTheDocument();
    expect(screen.getByText("MSW-BACKUP-003")).toBeInTheDocument();
    expect(screen.getByText(/Details for support/i)).toBeInTheDocument();
  });

  it("uses the folder check when the last failure is not a full drive", async () => {
    vi.mocked(loadBackupStatus).mockResolvedValue(
      status({
        lastFailure: {
          at: T0 - 1_200,
          code: "MSW-BACKUP-003",
          message:
            "The app could not write the backup. The app did not change your event data. The folder is read-only. Then choose Back up now.",
          detail: "The folder is read-only.",
        },
      }),
    );
    renderCard();
    expect(await screen.findByText(/folder is writable/i)).toBeInTheDocument();
  });

  // scenario: The restore wizard checks the backup
  // scenario: The restore wizard warns about an old backup
  it("preselects the newest backup and walks the wizard from choice to done", async () => {
    const onRestored = vi.fn();
    const onEnterToken = vi.fn();
    const onBotStopped = vi.fn();
    renderCard({ onRestored, onEnterToken, onBotStopped });
    const dialog = await openRestore();
    const radios = within(dialog).getAllByRole("radio");
    expect(radios).toHaveLength(2);
    await waitFor(() => expect(radios[0]).toBeChecked());
    await waitFor(() => expect(radios[0]).toHaveFocus());
    expect(radios[1]).not.toBeChecked();
    expect(radios[0].closest("label")).toHaveClass("restore-option--selected");

    const check = within(dialog).getByRole("button", { name: "Check backup" });
    await waitFor(() => expect(check).toBeEnabled());
    fireEvent.click(check);

    const previewHeading = await within(dialog).findByRole("heading", {
      name: "Check result",
    });
    await waitFor(() => expect(previewHeading).toHaveFocus());
    const summary = document.getElementById("restore-preview-summary");
    expect(summary).toHaveTextContent(
      /^The check passed\. The event data and 31 files match the daily backup from .+ \(Europe\/Stockholm\), in Swap backups\.$/i,
    );
    const warning = document.getElementById("restore-preview-warning");
    expect(warning).toHaveTextContent(/This backup is older than the event data/i);
    expect(warning).toHaveTextContent(
      /Before the bot sends again, it reads its own DMs and finds each track that it sent after the backup/i,
    );
    expect(warning).not.toHaveTextContent(/can receive a track/i);
    // The stated loss is the measured loss: the list has four lines.
    expect(warning).toHaveTextContent(/The restore removes 4 changes\./);
    const loss = document.getElementById("restore-loss");
    expect(loss).not.toBeNull();
    expect(within(loss as HTMLElement).getAllByRole("listitem")).toHaveLength(4);
    for (const kind of ["Extensions (1)", "Skips (1)", "Track titles (1)", "Turn plans (1)"]) {
      expect(within(loss as HTMLElement).getByText(kind)).toBeInTheDocument();
    }
    // A backup can hold another event, so an unknown owner keeps the code.
    expect(within(loss as HTMLElement).getByText(/Track S7F3A/)).toBeInTheDocument();
    expect(within(loss as HTMLElement).getByText(/User 0/)).toBeInTheDocument();
    expect(warning).not.toHaveTextContent(/claims and submissions/i);
    expect(warning).not.toHaveTextContent(/newer audit/i);
    // MSW-185: one plain confirm, no typed word.
    expect(within(dialog).queryByLabelText("Confirmation")).not.toBeInTheDocument();
    expect(within(dialog).queryByText(/Type RESTORE/i)).not.toBeInTheDocument();

    fireEvent.click(within(dialog).getByRole("button", { name: "Back" }));
    await waitFor(() => expect(within(dialog).getByRole("radio", { name: /Daily/ })).toHaveFocus());
    fireEvent.click(within(dialog).getByRole("button", { name: "Check backup" }));

    const restore = await within(dialog).findByRole("button", {
      name: "Restore",
    });
    expect(restore).toBeEnabled();
    fireEvent.click(restore);

    expect(
      (await within(dialog).findAllByText(/1 event restored from the Daily backup/i)).length,
    ).toBeGreaterThan(0);
    expect(screen.getByTestId("restore-live")).toHaveTextContent("Restore complete.");
    expect(within(dialog).getByText(/Night Shift Vol\. 2 \(Active\)/)).toBeInTheDocument();
    expect(
      within(dialog).getByText(
        /The bot sends nothing until it reads its own DMs\. It finds each track that it sent after the backup/,
      ),
    ).toBeInTheDocument();
    expect(onBotStopped).toHaveBeenCalled();
    expect(onRestored).not.toHaveBeenCalled();
    expect(within(dialog).getByRole("button", { name: "Reconnect bot" })).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "Open recovery folder" }));
    await waitFor(() => expect(openRecoveryFolder).toHaveBeenCalledTimes(1));

    fireEvent.click(within(dialog).getByRole("button", { name: "Close" }));
    expect(onRestored).toHaveBeenCalledTimes(1);
    await waitFor(() =>
      expect(screen.getByRole("heading", { name: "Backups and restore" })).toHaveFocus(),
    );
    expect(onEnterToken).not.toHaveBeenCalled();
  });

  // scenario: The restore preview names no person while names are hidden
  it("masks the people in the restore preview while names are hidden", async () => {
    renderCard({ hiddenNames: true });
    const dialog = await openRestore();
    fireEvent.click(within(dialog).getByRole("button", { name: "Check backup" }));
    const loss = await within(dialog).findByRole("heading", { name: "Check result" });
    expect(loss).toBeInTheDocument();
    const list = document.getElementById("restore-loss") as HTMLElement;
    for (const name of ["Alex", "Bea", "Cai", "Dana"]) {
      expect(list.textContent ?? "").not.toMatch(new RegExp(`\\b${name}\\b`));
    }
    expect(list.textContent ?? "").toContain("A person");
    // The tracks keep distinct labels, never "A track" twice.
    expect(list.textContent ?? "").toMatch(/A track 1/);
    expect(list.textContent ?? "").toMatch(/A track 2/);
  });

  // A failed restore shows the list again: a new pick must clear the old
  // preview, or Restore acts on the backup the host did not pick.
  it("clears the old check when the host picks another backup", async () => {
    vi.mocked(restoreBackup).mockRejectedValueOnce(new Error("The drive is gone"));
    renderCard();
    const dialog = await openRestoreList();
    fireEvent.click(within(dialog).getByRole("button", { name: "Check backup" }));
    fireEvent.click(await within(dialog).findByRole("button", { name: "Restore" }));
    const radios = await within(dialog).findAllByRole("radio");
    fireEvent.click(radios[1]!);
    expect(within(dialog).queryByRole("button", { name: "Restore" })).toBeNull();
    expect(within(dialog).getByRole("button", { name: "Check backup" })).toBeInTheDocument();
  });

  // MSW-185: the restore is reversible, so it takes one plain confirm.
  it("confirms the restore with one button and no text input", async () => {
    renderCard();
    const dialog = await openRestoreList();
    fireEvent.click(within(dialog).getByRole("button", { name: "Check backup" }));

    const restore = await within(dialog).findByRole("button", {
      name: "Restore",
    });
    expect(restore).toBeEnabled();
    expect(within(dialog).queryByLabelText("Confirmation")).not.toBeInTheDocument();
    expect(within(dialog).queryByRole("textbox")).not.toBeInTheDocument();
    expect(within(dialog).queryByText(/Type .* in capital letters/i)).not.toBeInTheDocument();
  });

  it("names the recovery copy and the later changes in the confirm", async () => {
    renderCard();
    const dialog = await openRestoreList();
    fireEvent.click(within(dialog).getByRole("button", { name: "Check backup" }));

    const consequence = await within(dialog).findByText(
      /replaces the event data for Night Shift Vol\. 2 \(Active\)/i,
    );
    expect(consequence).toHaveAttribute("id", "restore-consequence");
    expect(consequence).toHaveTextContent(
      /keeps the current event data as a recovery copy in the app's recovery folder on this computer/i,
    );
    // The backup holds no change made after it was written.
    expect(consequence).toHaveTextContent(
      /Changes made after this backup are not in the backup\. They are in the recovery copy\./i,
    );
  });

  it("refuses a restore while another computer runs the bot", async () => {
    vi.mocked(loadBackupStatus).mockResolvedValue(
      status({
        writer: {
          state: "foreign",
          heartbeatAt: T0 - 42,
          lostLockAt: null,
        },
      }),
    );
    renderCard();
    expect(await screen.findByText("Another computer")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Restore from a backup" })).toBeDisabled();
    expect(
      screen.getByText("Backups and restore wait while another computer runs the bot."),
    ).toBeInTheDocument();
  });

  it("changes nothing when the host cancels the confirm", async () => {
    renderCard();
    const dialog = await openRestoreList();
    fireEvent.click(within(dialog).getByRole("button", { name: "Check backup" }));
    await within(dialog).findByRole("button", { name: "Restore" });

    fireEvent.click(within(dialog).getByRole("button", { name: "Back" }));
    expect(restoreBackup).not.toHaveBeenCalled();
    expect(within(dialog).getByRole("radio", { name: /Daily/ })).toBeChecked();

    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(restoreBackup).not.toHaveBeenCalled();
    expect(await screen.findByRole("button", { name: "Restore from a backup" })).toBeEnabled();
  });

  it("caps a long loss list and shows all changes on request", async () => {
    const entries = Array.from({ length: 8 }, (_, index) => ({
      eventId: "evt-1",
      kind: "skip" as const,
      action: "Participant skipped",
      at: T0 - index * 60,
      trackCode: `S${index}AAAA`,
      participantId: `user-${index}`,
      participantName: `User ${index}`,
      subject: `S${index}AAAA`,
    }));
    vi.mocked(previewRestore).mockResolvedValue({
      ...preview,
      loss: { entries, tracks: [], people: [] },
    });
    renderCard();
    const dialog = await openRestoreList();
    fireEvent.click(within(dialog).getByRole("button", { name: "Check backup" }));
    const loss = await waitFor(() => {
      const found = document.getElementById("restore-loss");
      expect(found).not.toBeNull();
      return found as HTMLElement;
    });
    expect(within(loss).getAllByRole("listitem")).toHaveLength(5);
    fireEvent.click(within(loss).getByRole("button", { name: "Show all 8 changes" }));
    expect(within(loss).getAllByRole("listitem")).toHaveLength(8);
    expect(within(loss).getByRole("button", { name: "Show fewer changes" })).toBeInTheDocument();
  });

  it("states the loss that the backup measured", async () => {
    vi.mocked(previewRestore).mockResolvedValue({
      ...preview,
      loss: { entries: [], tracks: [], people: [] },
    });
    renderCard();
    const dialog = await openRestoreList();
    fireEvent.click(within(dialog).getByRole("button", { name: "Check backup" }));
    await waitFor(() => expect(document.getElementById("restore-preview-warning")).not.toBeNull());
    const warning = document.getElementById("restore-preview-warning");
    expect(warning).toHaveTextContent(/The restore removes the changes after the backup\./);
    expect(document.getElementById("restore-loss")).toBeNull();
    expect(warning).not.toHaveTextContent(/0 changes/);
    expect(warning).not.toHaveTextContent(/claims and submissions/i);
  });

  // R2 I3: with Hide names on, a restore row shows no track code.
  // scenario: The restore view numbers the tracks when names are hidden
  it("numbers the rebuilt tracks instead of showing codes when names are hidden", async () => {
    vi.mocked(chooseRestoreVersion).mockResolvedValue(status());
    vi.mocked(loadBackupStatus).mockResolvedValue(
      status({
        restoreCheck: {
          state: "finished",
          backupAt: T0 - 3_600,
          blockedReason: null,
          unreadParticipants: 0,
          summary: {
            turns: 1,
            files: 0,
            decisions: 0,
            left: 0,
            at: Math.floor(Date.now() / 1000) - 60,
          },
          summaryText:
            "Restore check finished. 1 turn after the backup is back in the app. 2 tracks have a version that differs from the backup. The host decides. The bot sends again now.",
          reconciliation: [
            {
              eventId: "evt-1",
              trackCode: "S7F3A",
              direction: "ahead",
              backupVersion: 3,
              rebuiltVersion: 4,
              reason: "A file that the bot read again is the latest version.",
              choice: null,
            },
            {
              eventId: "evt-1",
              trackCode: "SZH9NU",
              direction: "behind",
              backupVersion: 2,
              rebuiltVersion: 2,
              reason: "A skip after the backup left this turn open.",
              choice: null,
            },
          ],
        },
      }),
    );
    renderCard({ hiddenNames: true });
    expect(await screen.findByText(/A track 1: the rebuilt copy is ahead/)).toBeInTheDocument();
    expect(screen.getByText(/A track 2: the rebuilt copy is behind/)).toBeInTheDocument();
    expect(document.getElementById("restore-reconcile")).not.toHaveTextContent(/S7F3A|SZH9NU/);
  });

  it("marks a rebuilt track ahead or behind and the host keeps one version", async () => {
    vi.mocked(chooseRestoreVersion).mockResolvedValue(status());
    vi.mocked(loadBackupStatus).mockResolvedValue(
      status({
        restoreCheck: {
          state: "finished",
          backupAt: T0 - 3_600,
          blockedReason: null,
          unreadParticipants: 0,
          summary: {
            turns: 1,
            files: 0,
            decisions: 0,
            left: 0,
            at: Math.floor(Date.now() / 1000) - 60,
          },
          summaryText:
            "Restore check finished. 1 turn after the backup is back in the app. 2 tracks have a version that differs from the backup. The host decides. The bot sends again now.",
          reconciliation: [
            {
              eventId: "evt-1",
              trackCode: "S7F3A",
              direction: "ahead",
              backupVersion: 3,
              rebuiltVersion: 4,
              reason: "A file that the bot read again is the latest version.",
              choice: null,
            },
            {
              eventId: "evt-1",
              trackCode: "SZH9NU",
              direction: "behind",
              backupVersion: 2,
              rebuiltVersion: 2,
              reason: "A skip after the backup left this turn open.",
              choice: null,
            },
          ],
        },
      }),
    );
    renderCard();
    const ahead = await screen.findByText(/Track S7F3A: the rebuilt copy is ahead/);
    expect(ahead).toHaveTextContent(/version 4/);
    expect(ahead).toHaveTextContent(/the backup has 3/);
    expect(ahead).toHaveTextContent(/Choose the version that stays current/);
    const behind = screen.getByText(/Track SZH9NU: the rebuilt copy is behind/);
    expect(behind).toHaveTextContent(/A skip after the backup left this turn open/);
    expect(behind).toHaveTextContent(/the version that stays current/i);

    const row = document.getElementById("reconcile-SZH9NU") as HTMLElement;
    fireEvent.click(within(row).getByRole("button", { name: "Keep the rebuilt version" }));
    await waitFor(() => expect(chooseRestoreVersion).toHaveBeenCalledWith("SZH9NU", "rebuilt"));
  });

  it("keeps Shift+Tab inside the dialog from the title", async () => {
    renderCard();
    const dialog = await openRestoreList();
    const title = within(dialog).getByRole("heading", {
      name: "Restore from a backup",
    });
    title.focus();
    fireEvent.keyDown(document, { key: "Tab", shiftKey: true });
    expect(within(dialog).getByRole("button", { name: "Check backup" })).toHaveFocus();
  });

  it("moves focus to the title when a typed confirm is busy", async () => {
    let finish: (value: BackupStatus) => void = () => undefined;
    vi.mocked(purgeBackups).mockReturnValue(
      new Promise((resolve) => {
        finish = resolve;
      }),
    );
    renderCard();
    await screen.findByText("Swap backups");
    fireEvent.click(screen.getByRole("button", { name: "Delete all backups" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Delete all backups?",
    });
    const input = within(dialog).getByLabelText("Confirmation");
    expect(input).toHaveFocus();
    fireEvent.change(input, { target: { value: "DELETE" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Delete all backups" }));
    const title = within(dialog).getByRole("heading", {
      name: "Delete all backups?",
    });
    await waitFor(() => expect(title).toHaveFocus());
    expect(within(dialog).queryByText(/Type DELETE in capital letters/i)).not.toBeInTheDocument();
    finish({ ...status(), backups: [] });
  });

  it("focuses the error when Back up now fails", async () => {
    vi.mocked(backupNow).mockRejectedValue({
      code: "MSW-BACKUP-003",
      message:
        "The app could not write the backup. The app did not change your event data. The backup drive is full. Free disk space, then choose Back up now.",
      detail: "No space left on the drive.",
    });
    renderCard();
    await screen.findByText("Swap backups");
    fireEvent.click(screen.getByRole("button", { name: "Back up now" }));
    const alert = await screen.findByRole("alert");
    await waitFor(() => expect(alert).toHaveFocus());
  });

  it("announces a repeated backup result with a fresh live mutation", async () => {
    renderCard();
    await screen.findByText("Swap backups");
    const live = screen.getByTestId("backup-live");
    fireEvent.click(screen.getByRole("button", { name: "Back up now" }));
    await waitFor(() => expect(live).toHaveTextContent("Backup written."));
    const first = Number(live.getAttribute("data-live-revision"));
    await waitFor(() => expect(screen.getByRole("button", { name: "Back up now" })).toBeEnabled());
    fireEvent.click(screen.getByRole("button", { name: "Back up now" }));
    await waitFor(() =>
      expect(Number(live.getAttribute("data-live-revision"))).toBeGreaterThan(first),
    );
    // announce() remounts the text node for each revision.
    await waitFor(() => expect(live).toHaveTextContent("Backup written."));
  });

  it("does not reload the status on a plain cancel and returns focus to the trigger", async () => {
    renderCard();
    const dialog = await openRestore();
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));

    expect(loadBackupStatus).toHaveBeenCalledTimes(1);
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Restore from a backup" })).toHaveFocus(),
    );

    const second = await openRestore();
    fireEvent.click(within(second).getByRole("button", { name: "Close dialog" }));
    expect(loadBackupStatus).toHaveBeenCalledTimes(1);
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Restore from a backup" })).toHaveFocus(),
    );

    await openRestore();
    fireEvent.keyDown(document, { key: "Escape" });
    expect(loadBackupStatus).toHaveBeenCalledTimes(1);
    await waitFor(() =>
      expect(screen.getByRole("button", { name: "Restore from a backup" })).toHaveFocus(),
    );
  });

  it("disables the close control while the restore runs", async () => {
    let finish: (value: {
      events: typeof preview.events;
      keptPrevious: boolean;
      checkPending: boolean;
    }) => void = () => undefined;
    vi.mocked(restoreBackup).mockReturnValue(
      new Promise((resolve) => {
        finish = resolve;
      }),
    );
    renderCard();
    const dialog = await openRestoreList();
    fireEvent.click(within(dialog).getByRole("button", { name: "Check backup" }));
    fireEvent.click(await within(dialog).findByRole("button", { name: "Restore" }));
    const close = within(dialog).getByRole("button", {
      name: "Close is unavailable while the action runs",
    });
    expect(close).toBeDisabled();
    // A busy restore disables every action, including navigation and the X.
    expect(within(dialog).queryByRole("button", { name: "Back" })).not.toBeInTheDocument();
    expect(within(dialog).queryByRole("button", { name: "Restore" })).not.toBeInTheDocument();
    expect(within(dialog).queryByLabelText("Confirmation")).not.toBeInTheDocument();
    expect(within(dialog).getByText(/Restoring…/i)).toBeInTheDocument();
    expect(
      within(dialog).getByText(/A restore cannot be cancelled once it starts\./i),
    ).toBeInTheDocument();
    expect(dialog.querySelector(".dialog__busy")).not.toBeNull();
    expect(dialog).toHaveAttribute("aria-busy", "true");
    await waitFor(() =>
      expect(
        within(dialog).getByRole("heading", {
          name: "Restore from a backup",
        }),
      ).toHaveFocus(),
    );
    expect(within(dialog).getAllByText(/The app restores the backup/i).length).toBeGreaterThan(0);
    finish({ events: preview.events, keptPrevious: true, checkPending: true });
    expect(
      (await within(dialog).findAllByText(/1 event restored from the Daily backup/i)).length,
    ).toBeGreaterThan(0);
  });

  it("scrolls a focused control inside the dialog body into view", async () => {
    const scroll = vi.fn();
    const original = Element.prototype.scrollIntoView;
    Element.prototype.scrollIntoView = scroll;
    try {
      renderCard();
      const dialog = await openRestoreList();
      const radio = within(dialog).getAllByRole("radio")[1];
      radio.focus();
      expect(scroll).toHaveBeenCalled();
      expect(scroll.mock.instances[scroll.mock.instances.length - 1]).toBe(radio);
    } finally {
      Element.prototype.scrollIntoView = original;
    }
  });

  // scenario: A restore keeps the bot token
  it("offers Add bot key when no token exists", async () => {
    renderCard({
      tokenConfigured: false,
      bot: botState({
        configured: false,
        restored: true,
        writer: status().writer,
        gateway: undefined,
      }),
    });
    const dialog = await openRestoreList();
    fireEvent.click(within(dialog).getByRole("button", { name: "Check backup" }));
    fireEvent.click(await within(dialog).findByRole("button", { name: "Restore" }));
    expect(await within(dialog).findByText(/This computer has no bot key/i)).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Add bot key" })).toBeInTheDocument();
    expect(
      within(dialog).queryByText(/Take over are in the Bot runs on row/i),
    ).not.toBeInTheDocument();
    expect(
      within(dialog).getByText(/Add the bot key to start it and check its messages/i),
    ).toBeInTheDocument();
  });

  // scenario: The restore wizard refuses a damaged backup
  it("keeps the wizard open, focuses the alert, and hides the file name", async () => {
    vi.mocked(previewRestore).mockRejectedValue({
      code: "MSW-BACKUP-002",
      message:
        "The app cannot use this backup. One file is damaged. The app did not change your event data. Choose another backup, then choose Check backup.",
      detail: "The backup has a file or record that the app cannot read.",
    });
    renderCard();
    const dialog = await openRestoreList();
    fireEvent.click(within(dialog).getByRole("button", { name: "Check backup" }));

    const alert = await within(dialog).findByRole("alert");
    expect(alert).toHaveTextContent("The app cannot use this backup");
    expect(alert).toHaveTextContent("MSW-BACKUP-002");
    expect(alert).not.toHaveTextContent("S7F3A.it");
    await waitFor(() => expect(alert).toHaveFocus());
    const damaged = within(dialog).getByRole("radio", { name: /Daily/ });
    expect(damaged).not.toBeChecked();
    expect(damaged).toBeDisabled();
    expect(within(dialog).getByText("Damaged")).toBeInTheDocument();
    expect(restoreBackup).not.toHaveBeenCalled();

    expect(within(dialog).getByRole("button", { name: "Check backup" })).toBeDisabled();
    fireEvent.click(within(dialog).getByRole("radio", { name: /Before a stage change/ }));
    expect(within(dialog).queryByRole("alert")).not.toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Check backup" })).toBeEnabled();
  });

  it("clears a failed check when the choice changes", async () => {
    vi.mocked(previewRestore).mockRejectedValue({
      code: "MSW-BACKUP-002",
      message: "The app cannot use this backup.",
      detail: null,
    });
    renderCard();
    const dialog = await openRestoreList();
    fireEvent.click(within(dialog).getByRole("button", { name: "Check backup" }));
    await within(dialog).findByRole("alert");
    fireEvent.click(within(dialog).getByRole("radio", { name: /Before a stage change/ }));
    expect(within(dialog).queryByRole("alert")).not.toBeInTheDocument();
  });
  // scenario: A failed restore offers its fix

  it("keeps the restore dialog open after a failed restore and gives the fix its action", async () => {
    vi.mocked(previewRestore).mockResolvedValue(preview);
    vi.mocked(restoreBackup).mockRejectedValue({
      code: "MSW-BACKUP-003",
      message:
        "The app could not restore the backup. The bot is off. The app did not change your event data. Check that the drive is connected and has free space, and that the folder is writable. Then choose Check backup.",
      detail: "No space left on the drive.",
    });
    const onBotStopped = vi.fn();
    renderCard({ onBotStopped });
    const dialog = await openRestoreList();
    fireEvent.click(within(dialog).getByRole("button", { name: "Check backup" }));
    fireEvent.click(await within(dialog).findByRole("button", { name: "Restore" }));

    const alert = await within(dialog).findByRole("alert");
    expect(alert).toHaveTextContent("did not change");
    expect(alert).toHaveTextContent("Then choose Check backup.");
    expect(onBotStopped).toHaveBeenCalled();
    // The stale preview warning is gone.
    expect(within(dialog).queryByText(/older than the event data/i)).toBeNull();
    expect(
      within(dialog).queryByRole("button", { name: "Choose another backup" }),
    ).not.toBeInTheDocument();
    const check = within(dialog).getByRole("button", { name: "Check backup" });
    expect(within(dialog).getByRole("button", { name: "Reconnect bot" })).toBeInTheDocument();
    fireEvent.click(check);
    await waitFor(() => expect(previewRestore).toHaveBeenCalledTimes(2));
    expect(
      within(dialog).queryByText(/The app could not restore the backup/i),
    ).not.toBeInTheDocument();
    expect(
      within(dialog).queryByText(/The backup is now on this computer/i),
    ).not.toBeInTheDocument();
    expect(within(dialog).getByRole("heading", { name: "Check result" })).toBeInTheDocument();
  });

  it("distinguishes a restore that applied before the audit failed", async () => {
    vi.mocked(restoreBackup).mockRejectedValue({
      code: "MSW-BACKUP-006",
      message:
        "The restore applied the backup, but the app could not write the audit entry. The event data now matches the backup. The bot is off. Choose Reconnect bot.",
      detail: "The audit log is not writable.",
    });
    const onBotStopped = vi.fn();
    renderCard({ onBotStopped });
    const dialog = await openRestoreList();
    fireEvent.click(within(dialog).getByRole("button", { name: "Check backup" }));
    fireEvent.click(await within(dialog).findByRole("button", { name: "Restore" }));

    expect(
      await within(dialog).findByRole("heading", { name: "Backup restored" }),
    ).toBeInTheDocument();
    expect(
      within(dialog).getByText(
        /The app could not write the audit entry\. The audit log is missing this restore\./i,
      ),
    ).toBeInTheDocument();
    expect(within(dialog).getByText(/MSW-BACKUP-006/)).toBeInTheDocument();
    expect(within(dialog).queryByRole("alert")).not.toBeInTheDocument();
    expect(within(dialog).queryByText("Check result")).not.toBeInTheDocument();
    expect(
      within(dialog).queryByRole("button", { name: "Choose another backup" }),
    ).not.toBeInTheDocument();
    expect(onBotStopped).toHaveBeenCalled();
    expect(within(dialog).getByRole("button", { name: "Reconnect bot" })).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Close" })).toBeInTheDocument();
    expect(
      within(dialog).getAllByText(/1 event restored from the daily backup/i).length,
    ).toBeGreaterThan(0);
    expect(
      within(dialog).getByRole("button", { name: "Open recovery folder" }),
    ).toBeInTheDocument();
  });
  // scenario: The restore wizard refuses a backup from a newer app

  it("blocks a backup made by a newer app version and offers no restore", async () => {
    vi.mocked(previewRestore).mockResolvedValue({
      ...preview,
      appVersion: "99.0.0",
    });
    renderCard();
    const dialog = await openRestoreList();
    fireEvent.click(within(dialog).getByRole("button", { name: "Check backup" }));
    expect(await within(dialog).findByText(/cannot restore this backup/i)).toBeInTheDocument();
    expect(within(dialog).getByText(/choose Check backup/i)).toBeInTheDocument();
    expect(within(dialog).queryByText(/Check passed/i)).toBeNull();
    expect(within(dialog).queryByText(/older than the event data/i)).toBeNull();
    // A blocked restore offers no action that cannot work.
    expect(within(dialog).queryByRole("button", { name: "Restore" })).not.toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Back" })).toBeInTheDocument();
  });

  it("restores a backup made by this app version", async () => {
    vi.mocked(previewRestore).mockResolvedValue({
      ...preview,
      appVersion: packageInfo.version,
    });
    renderCard();
    const dialog = await openRestoreList();
    fireEvent.click(within(dialog).getByRole("button", { name: "Check backup" }));
    await waitFor(() =>
      expect(document.getElementById("restore-preview-summary")).toHaveTextContent(
        /^The check passed\./i,
      ),
    );
    expect(within(dialog).queryByText(/cannot restore this backup/i)).toBeNull();
    expect(within(dialog).getByRole("button", { name: "Restore" })).toBeInTheDocument();
  });

  it("says when a new machine adds data without replacing it", async () => {
    vi.mocked(previewRestore).mockResolvedValue({
      ...preview,
      staleness: "none",
    });
    renderCard();
    const dialog = await openRestoreList();
    fireEvent.click(within(dialog).getByRole("button", { name: "Check backup" }));

    expect(
      await within(dialog).findByText(/This computer has no event data/i, {
        selector: "#restore-preview-warning p",
      }),
    ).toBeInTheDocument();
    const warning = document.getElementById("restore-preview-warning");
    expect(warning).toHaveTextContent(
      /There is no current data to replace, so the app makes no recovery folder/i,
    );
    const consequence = document.getElementById("restore-consequence");
    expect(consequence).toHaveTextContent(
      /This computer has no event data, so the app makes no recovery folder/i,
    );
    expect(consequence).not.toHaveTextContent(/recovery copy in the app/i);

    vi.mocked(restoreBackup).mockResolvedValue({
      events: preview.events,
      keptPrevious: false,
      checkPending: false,
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Restore" }));
    expect(
      await within(dialog).findByText(
        /The app installed the backup. There was no current event data to replace, so the app made no recovery folder./i,
      ),
    ).toBeInTheDocument();
    expect(
      within(dialog).queryByRole("button", { name: "Open recovery folder" }),
    ).not.toBeInTheDocument();
  });

  it("shows a recoverable command error and names the support detail", async () => {
    vi.mocked(loadBackupStatus)
      .mockRejectedValueOnce({
        code: "MSW-BACKUP-003",
        message:
          "The app could not write the backup. The app did not change your event data. Check that the drive is connected and has free space, and that the folder is writable. Then choose Back up now.",
        detail: "The app data folder is not writable.",
      })
      .mockResolvedValue(status());
    renderCard();

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("MSW-BACKUP-003");
    expect(alert).toHaveTextContent("Details for support");
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByText("Swap backups")).toBeInTheDocument();
  });

  it("reports the current writer to the shell", async () => {
    const onBotLock = vi.fn();
    renderCard({ onBotLock });
    await screen.findByText("Swap backups");
    await waitFor(() => expect(onBotLock).toHaveBeenCalledWith(status().writer));
  });

  // scenario: A restore check that cannot read Discord keeps sending paused
  // scenario: The host sends to the others during a restore check
  it("shows why the restore check stopped and sends to the others after a confirmation", async () => {
    vi.mocked(loadBackupStatus).mockResolvedValue(
      status({
        restoreCheck: {
          state: "blocked",
          backupAt: T0 - 3_600,
          blockedReason: "no_access",
          unreadParticipants: 1,
          summary: null,
          summaryText: null,
          reconciliation: [],
        },
      }),
    );
    vi.mocked(sendToOthers)
      .mockReset()
      .mockResolvedValue(
        status({
          restoreCheck: {
            state: "others",
            backupAt: T0 - 3_600,
            blockedReason: "no_access",
            unreadParticipants: 1,
            summary: null,
            summaryText: null,
            reconciliation: [],
          },
        }),
      );
    renderCard();
    expect(
      await screen.findByText(/Restore check stopped. The bot sends nothing/i),
    ).toBeInTheDocument();
    expect(
      screen.getByText(
        /did not let the bot read the DMs of 1 participant\. Choose Reconnect bot, or send to the others\./,
      ),
    ).toBeInTheDocument();
    expect(screen.queryByText(/every 30 seconds/i)).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Send to the others" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Send to the others?",
    });
    expect(within(dialog).getByText(/The audit log records your choice/i)).toBeInTheDocument();
    expect(within(dialog).queryByLabelText("Confirmation")).toBeNull();
    fireEvent.click(within(dialog).getByRole("button", { name: "Send to the others" }));
    await waitFor(() => expect(sendToOthers).toHaveBeenCalledTimes(1));
    expect((await screen.findAllByText(/1 participant still waits/i)).length).toBeGreaterThan(0);
  });

  // scenario: A restore check that reads only part of a DM keeps sending paused
  it("says when the bot could not read a DM back to the backup time", async () => {
    vi.mocked(loadBackupStatus).mockResolvedValue(
      status({
        restoreCheck: {
          state: "blocked",
          backupAt: T0 - 3_600,
          blockedReason: "partial",
          unreadParticipants: 2,
          summary: null,
          summaryText: null,
          reconciliation: [],
        },
      }),
    );
    renderCard();
    expect(
      await screen.findByText(
        /The bot sends nothing until it reads its own DMs\..*could not read the DMs of 2 participants back to the backup time/,
      ),
    ).toBeInTheDocument();
  });

  // scenario: A restore check with a different bot account does not end
  it("names the same bot account and gives the key action in the card", async () => {
    const onEnterToken = vi.fn();
    vi.mocked(loadBackupStatus).mockResolvedValue(
      status({
        restoreCheck: {
          state: "blocked",
          backupAt: T0 - 3_600,
          blockedReason: "other_bot",
          unreadParticipants: 4,
          summary: null,
          summaryText: null,
          reconciliation: [],
        },
      }),
    );
    renderCard({ onEnterToken });
    expect(await screen.findByText(/same bot account as the backup/i)).toBeInTheDocument();
    expect(screen.getByText(/Choose Paste a new key/i)).toBeInTheDocument();
    expect(screen.queryByText(/token from the backup/i)).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Reconnect bot" })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Paste a new key" }));
    expect(onEnterToken).toHaveBeenCalledWith("replace");
    expect(screen.getByRole("button", { name: "Send to the others" })).toBeInTheDocument();
  });

  it("shows a running check with progress, a retry, and the way out", async () => {
    vi.mocked(loadBackupStatus).mockResolvedValue(
      status({
        restoreCheck: {
          state: "waiting",
          backupAt: T0 - 3_600,
          blockedReason: null,
          unreadParticipants: 0,
          summary: null,
          summaryText: null,
          reconciliation: [],
        },
      }),
    );
    renderCard();
    expect(await screen.findByText(/Checking the bot's messages/i)).toBeInTheDocument();
    expect(
      screen.getByRole("progressbar", { name: /Checking the bot's messages/i }),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Reconnect bot" })).toBeInTheDocument();
    fireEvent.click(document.getElementById("restore-check-again")!);
    await waitFor(() => expect(loadBackupStatus).toHaveBeenCalledTimes(2));
    fireEvent.click(screen.getByRole("button", { name: "Send to the others" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Send to the others?",
    });
    expect(within(dialog).queryByText(/0 participants/)).not.toBeInTheDocument();
    expect(
      within(dialog).getByText(/If the bot has not read a person's DMs yet/),
    ).toBeInTheDocument();
  });
  // scenario: The restore check waits for the bot token after a restore

  it("waits for the token, not for a silent bot, when a restore has no token", async () => {
    vi.mocked(loadBackupStatus).mockResolvedValue(
      status({
        restoreCheck: {
          state: "waiting",
          backupAt: T0 - 3_600,
          blockedReason: null,
          unreadParticipants: 0,
          summary: null,
          summaryText: null,
          reconciliation: [],
        },
      }),
    );
    renderCard({
      tokenConfigured: false,
      bot: botState({
        configured: false,
        restored: true,
        writer: status().writer,
        gateway: undefined,
      }),
    });
    expect(
      await screen.findByText(/Add the bot key to start it and check its messages/i),
    ).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Add bot key" })).toBeInTheDocument();
  });

  it("shows a turn that needs a decision as a row with a control", async () => {
    const onOpenDecisions = vi.fn();
    vi.mocked(loadBackupStatus).mockResolvedValue(
      status({
        restoreCheck: {
          state: "finished",
          backupAt: null,
          blockedReason: null,
          unreadParticipants: 0,
          summary: {
            turns: 3,
            files: 1,
            decisions: 1,
            left: 0,
            at: Math.floor(Date.now() / 1000) - 60,
          },
          summaryText:
            "Restore check finished. 3 turns after the backup are back in the app. 1 turn needs a host decision.",
          reconciliation: [],
        },
      }),
    );
    renderCard({ onOpenDecisions });
    const summary = await screen.findByText(/Restore check finished/);
    expect(summary).not.toHaveTextContent(/needs a host decision/i);
    expect(screen.getByText("1 turn needs a host decision")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Review in Mission control" }));
    expect(onOpenDecisions).toHaveBeenCalledTimes(1);
  });

  it("shows a waiting restore check and the finished summary", async () => {
    vi.mocked(loadBackupStatus).mockResolvedValue(
      status({
        restoreCheck: {
          state: "waiting",
          backupAt: T0 - 3_600,
          blockedReason: null,
          unreadParticipants: 0,
          summary: null,
          summaryText: null,
          reconciliation: [],
        },
      }),
    );
    const view = renderCard();
    expect(await screen.findByText(/Checking the bot's messages/i)).toBeInTheDocument();
    view.unmount();

    vi.mocked(loadBackupStatus).mockResolvedValue(
      status({
        restoreCheck: {
          state: "finished",
          backupAt: null,
          blockedReason: null,
          unreadParticipants: 0,
          summary: {
            turns: 3,
            files: 1,
            decisions: 1,
            left: 0,
            at: Math.floor(Date.now() / 1000) - 60,
          },
          summaryText: "Restore check finished. 3 turns after the backup are back in the app.",
          reconciliation: [],
        },
      }),
    );
    renderCard();
    expect(
      await screen.findByText(/Restore check finished. 3 turns after the backup/i),
    ).toBeInTheDocument();
  });

  it("shows another computer and restores focus after takeover", async () => {
    const onBotStopped = vi.fn();
    vi.mocked(loadBackupStatus).mockResolvedValue(
      status({
        writer: {
          state: "foreign",
          heartbeatAt: T0 - 42,
          lostLockAt: null,
        },
      }),
    );
    renderCard({ onBotStopped });
    expect(await screen.findByText("Another computer")).toBeInTheDocument();
    expect(
      screen.getAllByText(/then choose Check again\. Take over only if you cannot wait/i).length,
    ).toBeGreaterThan(0);
    expect(screen.queryByText(/a91c3f07/)).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Delete all backups" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Change folder" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Back up now" })).toBeDisabled();
    expect(
      screen.getByText("Backups and restore wait while another computer runs the bot."),
    ).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Take over" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Run the bot on this computer?",
    });
    expect(within(dialog).getByText(/for every event on this computer/i)).toBeInTheDocument();
    expect(
      within(dialog).getByText(/then choose Check again\. Take over only if you cannot wait/i),
    ).toBeInTheDocument();

    const input = within(dialog).getByLabelText("Confirmation");
    expect(input.getAttribute("aria-describedby")).toContain("typed-confirm-scope");
    const confirm = within(dialog).getByRole("button", { name: "Take over" });
    expect(confirm).toBeDisabled();
    fireEvent.change(input, { target: { value: "TAKE OVER" } });
    fireEvent.click(confirm);

    expect((await screen.findAllByText("This computer now runs the bot.")).length).toBeGreaterThan(
      0,
    );
    expect(takeOverWriter).toHaveBeenCalledWith("TAKE OVER");
    expect(onBotStopped).toHaveBeenCalled();
    expect(await screen.findByText("This computer")).toBeInTheDocument();
    await waitFor(() =>
      expect(screen.getByRole("heading", { name: "Backups and restore" })).toHaveFocus(),
    );
  });

  it("shows a stale takeover as a free lock", async () => {
    const locked = status({
      writer: {
        state: "free",
        heartbeatAt: null,
        lostLockAt: T0 - 540,
      },
    });
    vi.mocked(loadBackupStatus)
      .mockResolvedValueOnce(locked)
      .mockResolvedValue(
        status({
          writer: {
            state: "free",
            heartbeatAt: null,
            lostLockAt: null,
          },
        }),
      );
    renderCard();

    expect(await screen.findByText("No computer")).toBeInTheDocument();
    expect(screen.queryByText("Another computer took over")).not.toBeInTheDocument();
    // One state sentence: the takeover explains why no computer runs the bot.
    const state = screen.getAllByText(
      /Another computer took over the bot at .+ and the bot stopped on this computer\./,
    );
    expect(state.length).toBe(1);
    expect(state[0]).toHaveTextContent(
      /Choose Check again to clear the takeover, then Reconnect bot to start the bot\.$/,
    );
    expect(screen.queryByText(/No computer runs the bot/i)).toBeNull();
    expect(screen.queryByText(/another computer runs the bot/i)).toBeNull();
    expect(
      screen.getByText("The app does not write here until you choose Check again."),
    ).toBeInTheDocument();
    // The disabled control is not named.
    expect(screen.queryByText(/or Back up now/i)).toBeNull();
    expect(screen.queryByRole("button", { name: "Take over" })).not.toBeInTheDocument();
    // The Settings header owns Reconnect bot; the card repeats no link.
    expect(screen.queryByRole("button", { name: "Reconnect bot" })).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Change folder" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Back up now" })).toBeDisabled();
    expect(
      screen.getByText("Backups and restore wait until you choose Check again."),
    ).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Check again" }));
    expect(await screen.findByText("Checked again.")).toBeInTheDocument();
    expect(screen.queryByText(/Another computer took over the bot at/i)).not.toBeInTheDocument();
    expect(screen.getByTestId("backup-live")).toHaveTextContent("No computer runs the bot.");
    await waitFor(() => expect(screen.getByRole("button", { name: "Back up now" })).toBeEnabled());
  });

  it("deletes an incomplete backup after a confirm", async () => {
    const incomplete = {
      id: "backup-incomplete",
      kind: "transition",
      createdAt: 0,
      complete: false,
      events: [],
    };
    vi.mocked(loadBackupStatus).mockResolvedValue(
      status({ backups: [...status().backups, incomplete] }),
    );
    vi.mocked(deleteIncompleteBackup).mockResolvedValue(status());
    renderCard();
    fireEvent.click(
      await screen.findByRole("button", {
        name: "Delete the incomplete backup",
      }),
    );
    const dialog = await screen.findByRole("dialog", {
      name: "Delete this backup?",
    });
    expect(within(dialog).getByText(/The app cannot restore this backup/i)).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "Delete" }));
    await waitFor(() => expect(deleteIncompleteBackup).toHaveBeenCalledWith("backup-incomplete"));
    expect(
      (await screen.findAllByText("The incomplete backup is deleted.")).length,
    ).toBeGreaterThan(0);
  });

  it("links People where the copy names it", async () => {
    const onOpenPeople = vi.fn();
    vi.mocked(loadBackupStatus).mockResolvedValue(
      status({
        restoreCheck: {
          state: "others",
          backupAt: T0,
          blockedReason: "no_access",
          unreadParticipants: 1,
          summary: null,
          summaryText: null,
          reconciliation: [],
        },
      }),
    );
    renderCard({ onOpenPeople });
    const link = await screen.findByRole("button", { name: "Open People" });
    fireEvent.click(link);
    expect(onOpenPeople).toHaveBeenCalledTimes(1);
  });

  it("names the old folder in the change notice", async () => {
    vi.mocked(chooseBackupFolder).mockResolvedValue(status({ folderName: "Archive 2026" }));
    renderCard();
    await screen.findByText("Swap backups");
    fireEvent.click(screen.getByRole("button", { name: "Change folder" }));
    expect(
      (await screen.findAllByText(/The backups in Swap backups stay there/i)).length,
    ).toBeGreaterThan(0);
    expect(screen.getAllByText(/The app does not move them/i).length).toBeGreaterThan(0);
  });

  // scenario: The restore wizard starts without a backup folder
  it("shows the no-folder restore state with a footer recovery action", async () => {
    vi.mocked(loadRestoreSource).mockResolvedValue({
      folderName: null,
      backups: [],
    });
    vi.mocked(chooseBackupFolder).mockResolvedValue(status());
    renderCard();
    const dialog = await openRestore();
    expect(within(dialog).getByText(/No restore folder is selected/i)).toBeInTheDocument();
    expect(within(dialog).getByText(/choose the folder with the backups/i)).toBeInTheDocument();
    const choose = within(dialog).getByRole("button", { name: "Choose folder" });
    expect(choose).toBeEnabled();
    await waitFor(() => expect(choose).toHaveFocus(), { timeout: 3000 });
  });

  it("shows an explicit restore-folder error with Retry", async () => {
    vi.mocked(loadRestoreSource)
      .mockRejectedValueOnce({
        code: "MSW-BACKUP-001",
        message:
          "The app could not read the restore folder. The app did not change your event data. Choose another folder, then try again.",
        detail: "The folder is not readable.",
      })
      .mockResolvedValue({
        folderName: "Swap backups",
        backups: status().backups,
      });
    renderCard();
    const dialog = await openRestore();
    const alert = await within(dialog).findByRole("alert");
    expect(alert).toHaveTextContent("could not read the restore folder");
    expect(
      within(dialog).queryByText(/The app checks the backup before it changes anything/i),
    ).not.toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Retry" })).toBeInTheDocument();
    expect(
      within(dialog).getByRole("button", { name: "Choose another folder" }),
    ).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "Retry" }));
    await waitFor(() => expect(loadRestoreSource).toHaveBeenCalledTimes(2));
    expect(await within(dialog).findByRole("radio", { name: /Daily/ })).toBeInTheDocument();
  });

  // scenario: The host deletes every backup
  it("shows the empty restore state and purge scope", async () => {
    vi.mocked(loadRestoreSource).mockResolvedValue({
      folderName: "Swap backups",
      backups: [],
    });
    renderCard();
    const dialog = await openRestore();
    expect(within(dialog).getByText(/This folder has no complete backup/i)).toBeInTheDocument();
    expect(within(dialog).getByText(/The backup folder does not change/i)).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));

    const deleteButton = screen.getByRole("button", {
      name: "Delete all backups",
    });
    await waitFor(() => expect(deleteButton).toBeEnabled());
    fireEvent.click(deleteButton);
    const purge = await screen.findByRole("dialog", {
      name: "Delete all backups?",
    });
    expect(
      within(purge).getByText(/for every event, including backups for other events/i),
    ).toBeInTheDocument();
    const input = within(purge).getByLabelText("Confirmation");
    expect(input.getAttribute("aria-describedby")).toContain("typed-confirm-scope");
    expect(within(purge).getByRole("button", { name: "Delete all backups" })).toBeDisabled();
    fireEvent.change(input, { target: { value: "DELETE" } });
    fireEvent.keyDown(input, { key: "Enter" });
    await waitFor(() => expect(purgeBackups).toHaveBeenCalledWith("DELETE"));
    expect((await screen.findAllByText("All backups deleted.")).length).toBeGreaterThan(0);
    await waitFor(() =>
      expect(screen.getByTestId("backup-live")).toHaveTextContent("All backups deleted."),
    );
    await waitFor(() =>
      expect(screen.getByRole("heading", { name: "Backups and restore" })).toHaveFocus(),
    );
  });

  it("marks the purge dialog busy and disables the confirmation", async () => {
    let finish: (value: BackupStatus) => void = () => undefined;
    vi.mocked(purgeBackups).mockReturnValue(
      new Promise((resolve) => {
        finish = resolve;
      }),
    );
    renderCard();
    await screen.findByText("Swap backups");
    fireEvent.click(screen.getByRole("button", { name: "Delete all backups" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Delete all backups?",
    });
    const input = within(dialog).getByLabelText("Confirmation");
    fireEvent.change(input, { target: { value: "DELETE" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Delete all backups" }));
    expect(dialog).toHaveAttribute("aria-busy", "true");
    expect(input).toBeDisabled();
    expect(within(dialog).getByText("The app deletes every backup. Wait.")).toBeInTheDocument();
    finish({ ...status(), backups: [] });
    expect((await screen.findAllByText("All backups deleted.")).length).toBeGreaterThan(0);
  });

  it("keeps the delete dialog open when the command fails", async () => {
    vi.mocked(purgeBackups).mockRejectedValue({
      code: "MSW-BACKUP-003",
      message:
        "The app could not delete every backup. Check that the drive is connected and has free space, and that the folder is writable. Then choose Delete all backups.",
      detail: "The folder is read-only.",
    });
    renderCard();
    await screen.findByText("Swap backups");
    fireEvent.click(screen.getByRole("button", { name: "Delete all backups" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Delete all backups?",
    });
    const input = within(dialog).getByLabelText("Confirmation");
    fireEvent.change(input, { target: { value: "DELETE" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Delete all backups" }));
    const alert = await within(dialog).findByRole("alert");
    expect(alert).toHaveTextContent("MSW-BACKUP-003");
    expect(screen.getByRole("dialog", { name: "Delete all backups?" })).toBeInTheDocument();
  });

  it("announces a matching preview without a warning", async () => {
    vi.mocked(previewRestore).mockResolvedValue({
      ...preview,
      staleness: "same",
    });
    renderCard();
    const dialog = await openRestoreList();
    fireEvent.click(within(dialog).getByRole("button", { name: "Check backup" }));
    expect(
      await within(dialog).findByText(/The backup matches the event data/i, {
        selector: "#restore-preview-warning p",
      }),
    ).toBeInTheDocument();
    expect(screen.getByTestId("restore-live")).toHaveTextContent("Check passed.");
  });

  it("keeps a long folder name on one line with a middle ellipsis", async () => {
    const longName = "Samsung_T9_Shield_Backups_2026_11_28_Night_Shift_Vol_2";
    vi.mocked(loadBackupStatus).mockResolvedValue(status({ folderName: longName }));
    renderCard();
    const value = await screen.findByTitle(longName);
    expect(value).toHaveTextContent("…");
    expect(value.className).toContain("folder-name");
    expect(value).not.toHaveTextContent(longName);
  });

  it("keeps the action row above the history", async () => {
    renderCard();
    const actions = await screen.findByRole("button", { name: "Back up now" });
    const history = screen.getByRole("heading", { name: "Backup history" });
    const row = actions.closest(".backup-card__actions");
    expect(row).not.toBeNull();
    expect(row!.compareDocumentPosition(history) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  });

  it("reloads the writer when the refresh token changes", async () => {
    const first = status();
    const second = status({
      writer: { state: "free", heartbeatAt: null, lostLockAt: null },
    });
    vi.mocked(loadBackupStatus)
      .mockReset()
      .mockResolvedValueOnce(first)
      .mockResolvedValueOnce(second);
    const { rerender } = render(
      <BackupCard
        timezone="Europe/Stockholm"
        tokenConfigured
        bot={onlineBot}
        onRestored={vi.fn()}
        onEnterToken={vi.fn()}
        onBotStopped={vi.fn()}
        onBotLock={vi.fn()}
        refreshToken={0}
      />,
    );
    expect(await screen.findByText("This computer")).toBeInTheDocument();
    rerender(
      <BackupCard
        timezone="Europe/Stockholm"
        tokenConfigured
        bot={onlineBot}
        onRestored={vi.fn()}
        onEnterToken={vi.fn()}
        onBotStopped={vi.fn()}
        onBotLock={vi.fn()}
        refreshToken={1}
      />,
    );
    expect(await screen.findByText("No computer")).toBeInTheDocument();
    expect(loadBackupStatus).toHaveBeenCalledTimes(2);
  });

  it("announces a delete result after the inert shell is restored", async () => {
    const root = document.createElement("div");
    root.id = "root";
    document.body.appendChild(root);
    vi.mocked(purgeBackups).mockResolvedValue({ ...status(), backups: [] });
    render(
      <BackupCard
        timezone="Europe/Stockholm"
        tokenConfigured
        bot={onlineBot}
        onRestored={vi.fn()}
        onEnterToken={vi.fn()}
        onBotStopped={vi.fn()}
        onBotLock={vi.fn()}
      />,
      { container: root },
    );
    await screen.findByText("Swap backups");
    fireEvent.click(screen.getByRole("button", { name: "Delete all backups" }));
    const dialog = await screen.findByRole("dialog", {
      name: "Delete all backups?",
    });
    const input = within(dialog).getByLabelText("Confirmation");
    fireEvent.change(input, { target: { value: "DELETE" } });
    fireEvent.click(within(dialog).getByRole("button", { name: "Delete all backups" }));
    await waitFor(() =>
      expect(screen.getByTestId("backup-live")).toHaveTextContent("All backups deleted."),
    );
    expect(root).not.toHaveAttribute("inert");
    root.remove();
  });

  it("makes the app shell inert while a dialog is open", async () => {
    const root = document.createElement("div");
    root.id = "root";
    document.body.appendChild(root);
    render(
      <BackupCard
        timezone="Europe/Stockholm"
        tokenConfigured
        bot={onlineBot}
        onRestored={vi.fn()}
        onEnterToken={vi.fn()}
        onBotStopped={vi.fn()}
        onBotLock={vi.fn()}
      />,
      { container: root },
    );
    const dialog = await openRestore();
    expect(root).toHaveAttribute("inert");
    expect(root).toHaveAttribute("aria-hidden", "true");
    fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    await waitFor(() => expect(root).not.toHaveAttribute("inert"));
    root.remove();
  });

  it("keeps the layout busy while the status loads", () => {
    vi.mocked(loadBackupStatus).mockImplementation(
      () => new Promise<BackupStatus>(() => undefined),
    );
    const { container } = renderCard();
    expect(screen.getAllByText("Loading").length).toBeGreaterThan(0);
    expect(container.querySelector(".backup-card")).toHaveAttribute("aria-busy", "true");
    expect(screen.getByRole("button", { name: "Back up now" })).toBeDisabled();
  });
});

describe("the restore check heading", () => {
  it("does not draw the control focus ring on its programmatic focus", () => {
    const ui = join(dirname(fileURLToPath(import.meta.url)), "..");
    const scss = readFileSync(join(ui, "src/views/_restore.scss"), "utf8");
    const rule = /\.dialog__step-title:focus[^{]*\{([^}]*)\}/.exec(scss);
    expect(rule?.[1]).toMatch(/outline:\s*none/);
  });
});
