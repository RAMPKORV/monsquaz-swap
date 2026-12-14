import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { SettingsView } from "./Settings";
import { botState, type BotState } from "../botState";
import type { BackupStatus, HostSettings } from "../types";
import { demoSettings } from "../data/demo";
import {
  backupNow,
  isDemoMode,
  loadBackupStatus,
  loadExportReadiness,
  saveBotSetup,
} from "../data/client";
import { invoke } from "@tauri-apps/api/core";

vi.mock("../data/client", () => ({
  isDemoMode: vi.fn(),
  describeHostError: (error: unknown, fallback = "MSW-UI-001") => {
    if (typeof error === "string") {
      const match = /^(MSW-[A-Z]+-\d{3}):\s*([\s\S]+)$/.exec(error.trim());
      if (match) {
        return { code: match[1], message: match[2], detail: null };
      }
      return { code: fallback, message: error, detail: null };
    }
    if (error instanceof Error) {
      return { code: fallback, message: error.message, detail: null };
    }
    return { code: fallback, message: String(error), detail: null };
  },
  backupNow: vi.fn(),
  listBlocks: vi.fn().mockResolvedValue({ entries: [] }),
  chooseBackupFolder: vi.fn(),
  chooseRestoreFolder: vi.fn(),
  deleteIncompleteBackup: vi.fn(),
  loadBackupStatus: vi.fn(),
  loadExportReadiness: vi.fn(),
  exportRevealZip: vi.fn(),
  exportRunbook: vi.fn(),
  exportKeepsakes: vi.fn(),
  loadRestoreSource: vi.fn(),
  openRecoveryFolder: vi.fn(),
  previewRestore: vi.fn(),
  purgeBackups: vi.fn(),
  restoreBackup: vi.fn(),
  revealBackupFolder: vi.fn(),
  saveBotSetup: vi.fn(),
  sendToOthers: vi.fn(),
  takeOverWriter: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  convertFileSrc: (value: string) => value,
}));

const backups: BackupStatus = {
  folderName: "Swap backups",
  folderError: null,
  lastFailure: null,
  checkedAt: 1_800_000_000,
  keepTransition: 20,
  keepDaily: 14,
  backups: [],
  writer: { state: "own", heartbeatAt: 1_800_000_000, lostLockAt: null },
  restoreCheck: null,
};

let settings: HostSettings;

beforeEach(async () => {
  vi.mocked(isDemoMode).mockReturnValue(false);
  vi.mocked(loadBackupStatus).mockResolvedValue(backups);
  vi.mocked(loadExportReadiness).mockResolvedValue({
    revealZip: null,
    runbook: null,
    keepsakes: null,
  });
  vi.mocked(backupNow).mockResolvedValue(backups);
  vi.mocked(invoke).mockReset();
  settings = await demoSettings("default");
});

function renderSettings({
  mode = "Classic" as const,
  onRestored = vi.fn(),
  onNotice = vi.fn(),
  onReconnected = vi.fn(),
  eventName = "Night Shift Vol. 2",
  bot = botState({ configured: true, restored: false }),
  dirty = false,
}: {
  mode?: "Classic" | "Queue";
  onRestored?: () => void;
  onNotice?: (text: string) => void;
  onReconnected?: (next: HostSettings) => void;
  eventName?: string;
  bot?: BotState;
  dirty?: boolean;
} = {}) {
  return render(
    <SettingsView
      settings={settings}
      bot={bot}
      dirty={dirty}
      onSettings={vi.fn()}
      onSave={vi.fn()}
      onTheme={vi.fn()}
      onConfigureBot={vi.fn()}
      onDiscard={vi.fn()}
      onTestNotification={vi.fn()}
      onRestored={onRestored}
      onNotice={onNotice}
      onReconnected={onReconnected}
      onBotStopped={vi.fn()}
      onBotLock={vi.fn()}
      onOpenDecisions={vi.fn()}
      onOpenPeople={vi.fn()}
      backupRefresh={0}
      mode={mode}
      eventName={eventName}
    />,
  );
}

describe("start at login", () => {
  // scenario: A new install starts at login by default
  it("is on for an install with no saved choice and saves the change", async () => {
    settings = { ...settings, startAtLogin: undefined };
    const onSettings = vi.fn();
    render(
      <SettingsView
        settings={settings}
        bot={botState({ configured: true, restored: false })}
        dirty={false}
        onSettings={onSettings}
        onSave={vi.fn()}
        onTheme={vi.fn()}
        onConfigureBot={vi.fn()}
        onDiscard={vi.fn()}
        onTestNotification={vi.fn()}
        onRestored={vi.fn()}
        onBotStopped={vi.fn()}
        onBotLock={vi.fn()}
        onOpenDecisions={vi.fn()}
        onOpenPeople={vi.fn()}
        backupRefresh={0}
      />,
    );
    const toggle = screen.getByRole("switch", { name: "Start when I sign in" });
    expect(toggle).toHaveAttribute("aria-checked", "true");
    fireEvent.click(toggle);
    expect(onSettings).toHaveBeenCalledWith(expect.objectContaining({ startAtLogin: false }));
  });
});

describe("host channel fallback", () => {
  it("says the announcement channel is the fallback, not a private channel", () => {
    settings = { ...settings, hostChannelName: "" };
    renderSettings();
    expect(screen.getByText("Not set")).toBeInTheDocument();
    expect(
      screen.getByText(
        /Host alerts go to the announcement channel until you set a private host channel/,
      ),
    ).toBeInTheDocument();
    expect(screen.queryByText(/Private channel for host alerts/)).toBeNull();
  });
});

describe("delete event data", () => {
  function confirmName(value = "Night Shift Vol. 2") {
    fireEvent.change(screen.getByLabelText("Event name"), { target: { value } });
  }
  it("shows the control only when the host command exists", () => {
    vi.mocked(isDemoMode).mockReturnValue(true);
    const { unmount } = renderSettings();
    expect(screen.queryByRole("button", { name: "Delete event data" })).not.toBeInTheDocument();
    unmount();

    vi.mocked(isDemoMode).mockReturnValue(false);
    renderSettings();
    expect(screen.getByRole("button", { name: "Delete event data" })).toBeInTheDocument();
  });

  it("names every deleted thing and asks for the event name", () => {
    renderSettings();
    fireEvent.click(screen.getByRole("button", { name: "Delete event data" }));

    const dialog = screen.getByRole("dialog");
    expect(dialog).toHaveTextContent("event database");
    expect(dialog).toHaveTextContent("every stored track version");
    expect(dialog).toHaveTextContent("previews");
    expect(dialog).toHaveTextContent("local recovery copies");
    expect(dialog).toHaveTextContent("Backups that you exported stay");
    expect(dialog).toHaveTextContent("You cannot undo this");
    expect(dialog).toHaveTextContent("Type Night Shift Vol. 2 to confirm.");
    expect(screen.getByRole("button", { name: "Export a backup first" })).toBeInTheDocument();
    expect(screen.getAllByRole("button", { name: "Delete event data" })[1]).toBeDisabled();
    confirmName("Night Shift");
    expect(screen.getAllByRole("button", { name: "Delete event data" })[1]).toBeDisabled();
    confirmName();
    expect(screen.getAllByRole("button", { name: "Delete event data" })[1]).toBeEnabled();
  });

  it("shows the reason and the action when the delete is blocked", async () => {
    vi.mocked(invoke).mockRejectedValue(
      "MSW-EVENT-002: The event has an open round. Finish the round, then delete the event.",
    );
    renderSettings();
    fireEvent.click(screen.getByRole("button", { name: "Delete event data" }));
    confirmName();
    fireEvent.click(screen.getAllByRole("button", { name: "Delete event data" })[1]);

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "The event has an open round. Finish the round, then delete the event.",
    );
  });

  it("runs the host command and reloads the event after the delete", async () => {
    vi.mocked(invoke).mockResolvedValue({
      eventName: "Night Shift Vol. 2",
      filesRemoved: 3,
      warning: null,
    });
    const onRestored = vi.fn();
    renderSettings({ onRestored });
    fireEvent.click(screen.getByRole("button", { name: "Delete event data" }));
    confirmName();
    fireEvent.click(screen.getAllByRole("button", { name: "Delete event data" })[1]);

    await waitFor(() => expect(onRestored).toHaveBeenCalled());
    expect(invoke).toHaveBeenCalledWith("host_delete_event", {
      typedName: "Night Shift Vol. 2",
    });
  });

  it("passes the delete warning to the shell before it reloads", async () => {
    const warning = "The app could not clear one local copy. Restart the app.";
    vi.mocked(invoke).mockResolvedValue({
      eventName: "Night Shift Vol. 2",
      filesRemoved: 3,
      warning,
    });
    const onRestored = vi.fn();
    const onNotice = vi.fn();
    renderSettings({ onRestored, onNotice });
    fireEvent.click(screen.getByRole("button", { name: "Delete event data" }));
    confirmName();
    fireEvent.click(screen.getAllByRole("button", { name: "Delete event data" })[1]);

    await waitFor(() => expect(onNotice).toHaveBeenCalledWith(warning));
    expect(onRestored).toHaveBeenCalled();
  });

  it("exports a backup before the delete on request", async () => {
    renderSettings();
    fireEvent.click(screen.getByRole("button", { name: "Delete event data" }));
    fireEvent.click(screen.getByRole("button", { name: "Export a backup first" }));

    await waitFor(() => expect(backupNow).toHaveBeenCalled());
    expect(
      await screen.findByText("The backup is saved. You can delete the event now."),
    ).toBeInTheDocument();
  });
});

describe("Settings reconnect starts the bot with the saved connection", () => {
  const offline = botState({
    configured: true,
    restored: false,
    gateway: {
      state: "failed",
      attempt: 1,
      lastError: "The gateway stopped.",
      connectedAt: null,
      handlerErrors: 0,
    },
  });

  it("starts the gateway with the saved key and channels, and shows progress", async () => {
    let finish: (next: HostSettings) => void = () => undefined;
    vi.mocked(saveBotSetup).mockReturnValue(
      new Promise<HostSettings>((resolve) => {
        finish = resolve;
      }),
    );
    const onReconnected = vi.fn();
    renderSettings({ bot: offline, onReconnected });
    fireEvent.click(screen.getByRole("button", { name: "Reconnect bot" }));
    expect(screen.getByRole("button", { name: "Reconnecting…" })).toBeDisabled();
    expect(saveBotSetup).toHaveBeenCalledWith({
      token: "",
      guildId: settings.guildId,
      announcementChannelId: settings.announcementChannelId,
      revealChannelId: settings.revealChannelId,
      hostChannelId: settings.hostChannelId,
      allowSessionOnly: false,
    });
    finish(settings);
    await waitFor(() => expect(onReconnected).toHaveBeenCalledWith(settings));
    expect(screen.getByRole("button", { name: "Reconnect bot" })).toBeEnabled();
  });

  it("shows a plain reason when the saved connection cannot start", async () => {
    vi.mocked(saveBotSetup).mockRejectedValue(new Error("Discord did not answer."));
    renderSettings({ bot: offline });
    fireEvent.click(screen.getByRole("button", { name: "Reconnect bot" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("Discord did not answer.");
    expect(screen.getByRole("button", { name: "Reconnect bot" })).toBeEnabled();
  });
});

describe("the save bar", () => {
  it("keeps the one Save in view on the long page", () => {
    renderSettings({ dirty: true });
    const bar = screen.getByRole("group", { name: "Unsaved changes" });
    expect(within(bar).getByRole("button", { name: "Save changes" })).toBeEnabled();
    expect(within(bar).getByRole("button", { name: "Discard changes" })).toBeEnabled();
    expect(screen.getAllByRole("button", { name: "Save changes" })).toHaveLength(1);
  });
});
