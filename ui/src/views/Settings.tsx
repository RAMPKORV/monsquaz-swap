import { useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import type { AudioStatus, EventSummary, HostSettings, WriterStatus } from "../types";
import type { BotState } from "../botState";
import { Button, Dialog, Field, PageHeader, Skeleton, StatusChip, Toggle } from "../components";
import { Icon } from "../icons";
import { BackupCard } from "./Backups";
import { ExportsCard } from "../components/ExportsCard";
import { BlockedPeopleCard } from "./Blocks";
import { backupNow, describeHostError, isDemoMode, saveBotSetup } from "../data/client";

/** Every IANA zone the platform knows, with the saved zone first if missing. */
export function timezoneOptions(current: string): string[] {
  const known = Intl.supportedValuesOf?.("timeZone") ?? [];
  // V8's list has no UTC entry, so add it back: it is a real choice.
  const zones = known.includes("UTC") ? known : ["UTC", ...known];
  return zones.includes(current) ? zones : [current, ...zones];
}

const themes: Array<{
  value: HostSettings["theme"];
  label: string;
  detail: string;
}> = [
  { value: "dark", label: "Dark", detail: "Warm stage light." },
  { value: "light", label: "Light", detail: "Paper and ink for bright rooms." },
  { value: "system", label: "Match system", detail: "Follow the OS setting." },
];

export function SettingsView({
  settings,
  bot,
  audio,
  dirty,
  onSettings,
  onSave,
  onTheme,
  onConfigureBot,
  onDiscard,
  onTestNotification,
  onRestored,
  onNotice,
  onReconnected,
  onBotStopped,
  onBotLock,
  onOpenDecisions,
  onOpenPeople,
  onUnblocked,
  backupRefresh,
  mode,
  eventName,
  deleteRefusal = null,
}: {
  settings: HostSettings;
  bot: BotState;
  audio?: AudioStatus;
  dirty: boolean;
  onSettings: (next: HostSettings) => void;
  onSave: () => void;
  onTheme: (theme: HostSettings["theme"]) => void;
  onConfigureBot: (intent?: "replace" | "map") => void;
  onDiscard: () => void;
  onTestNotification: () => void;
  onRestored: () => void;
  /** A one-line shell notice that survives the reload after an action. */
  onNotice?: (text: string) => void;
  /** The saved connection started the gateway again. */
  onReconnected?: (next: HostSettings) => void;
  onBotStopped: () => void;
  onBotLock: (writer: WriterStatus | "unknown") => void;
  onOpenDecisions: () => void;
  onOpenPeople: () => void;
  /** D-127: reload the roster after an unblock. */
  onUnblocked?: () => void;
  backupRefresh: number;
  mode?: EventSummary["mode"];
  /** D-126: the delete dialog asks the host to type this event name. */
  eventName?: string;
  /** Why deleting the event data must wait, when it must. */
  deleteRefusal?: string | null;
}) {
  const [backupDialogOpen, setBackupDialogOpen] = useState(false);
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [deleteTyped, setDeleteTyped] = useState("");
  const [deleteBusy, setDeleteBusy] = useState(false);
  const [exporting, setExporting] = useState(false);
  const [reconnecting, setReconnecting] = useState(false);
  const [reconnectProblem, setReconnectProblem] = useState<string | null>(null);
  const [deleteProblem, setDeleteProblem] = useState<string | null>(null);
  const [deleteNotice, setDeleteNotice] = useState<string | null>(null);
  const [deleteWarning, setDeleteWarning] = useState<string | null>(null);
  function update<K extends keyof HostSettings>(key: K, value: HostSettings[K]) {
    onSettings({ ...settings, [key]: value });
  }

  // The command exists only in the desktop app. A demo or an empty install
  // shows no control that cannot act.
  const canDelete = mode !== undefined && !isDemoMode();
  // D-126: deleting the event data is as final as deleting every backup, so
  // the dialog asks for the event name (the backup dialog asks for DELETE).
  const deleteWord = (eventName ?? "").trim();
  const deleteMatches = deleteWord.length > 0 && deleteTyped.trim() === deleteWord;

  function closeDelete() {
    if (deleteBusy || exporting) {
      return;
    }
    setDeleteOpen(false);
    setDeleteProblem(null);
    setDeleteNotice(null);
  }

  async function exportFirst() {
    setExporting(true);
    setDeleteProblem(null);
    try {
      await backupNow();
      setDeleteNotice("The backup is saved. You can delete the event now.");
    } catch (error) {
      setDeleteProblem(describeHostError(error).message);
    } finally {
      setExporting(false);
    }
  }

  async function deleteEventData() {
    setDeleteBusy(true);
    setDeleteProblem(null);
    try {
      const result = await invoke<{ warning: string | null }>("host_delete_event", {
        typedName: deleteTyped.trim(),
      });
      setDeleteOpen(false);
      setDeleteWarning(result.warning);
      // The reload unmounts this view, so the shell carries the warning.
      if (result.warning) {
        onNotice?.(result.warning);
      }
      onRestored();
    } catch (error) {
      setDeleteProblem(describeHostError(error).message);
    } finally {
      setDeleteBusy(false);
    }
  }

  // Settings → Reconnect bot starts the gateway with the saved key and
  // channels. It must not only open the setup summary, which left the bot off.
  async function reconnectBot() {
    if (reconnecting) {
      return;
    }
    setReconnecting(true);
    setReconnectProblem(null);
    try {
      const next = await saveBotSetup({
        token: "",
        guildId: settings.guildId,
        announcementChannelId: settings.announcementChannelId,
        revealChannelId: settings.revealChannelId,
        hostChannelId: settings.hostChannelId,
        allowSessionOnly: false,
      });
      onReconnected?.(next);
    } catch (error) {
      setReconnectProblem(describeHostError(error).message);
    } finally {
      setReconnecting(false);
    }
  }

  // One place says how the bot is: the shell derives it once, and the chip,
  // the Bot row, the Backups card, and the top-bar pill render that value
  // (MSW-207, MSW-228).
  const connectionTone = bot.tone;
  const connectionLabel = bot.chip;
  const botLine = bot.detail;

  return (
    <div className="view">
      <form
        onSubmit={(event) => {
          event.preventDefault();
          onSave();
        }}
      >
        <PageHeader
          title="Settings"
          description="Bot, channels, defaults, and backups."
          actions={
            dirty ? undefined : (
              <Button
                variant={settings.botConfigured ? "secondary" : "primary"}
                icon="bot"
                onClick={() => {
                  // A rejected key cannot heal: ask for a new one. An offline
                  // bot with a saved connection starts now from here.
                  if (
                    !settings.botConfigured ||
                    bot.kind === "rejected-key" ||
                    bot.kind === "online"
                  ) {
                    onConfigureBot(bot.kind === "rejected-key" ? "replace" : undefined);
                  } else {
                    void reconnectBot();
                  }
                }}
                disabled={backupDialogOpen || reconnecting}
              >
                {/* R1 #13: a connected bot needs no reconnect; the button opens
                    the bot dialog. */}
                {!settings.botConfigured
                  ? "Add bot key"
                  : bot.kind === "online"
                    ? "Manage bot"
                    : reconnecting
                      ? "Reconnecting…"
                      : "Reconnect bot"}
              </Button>
            )
          }
        />

        {dirty ? (
          // The page is long: the one Save stays in view while the host
          // scrolls to a toggle at the bottom.
          <div className="settings-save-bar" role="group" aria-label="Unsaved changes">
            <span>Changes are not saved</span>
            <Button variant="secondary" onClick={onDiscard}>
              Discard changes
            </Button>
            <Button variant="primary" type="submit" icon="check">
              Save changes
            </Button>
          </div>
        ) : null}
        <p className={`save-state ${dirty ? "save-state--warn" : ""}`} role="status">
          <Icon name={dirty ? "alert" : "check"} size={16} />
          {dirty
            ? "Unsaved changes. Save before you quit the app."
            : settings.tokenStorage === "session"
              ? "Settings are saved. The bot key lasts for this session only."
              : "Settings are saved. Event files, backups, and the audit log stay on this computer."}
        </p>
        {reconnecting ? (
          <p className="save-state" role="status">
            <Icon name="clock" size={16} />
            Starting the bot with the saved key and channels…
          </p>
        ) : null}
        {reconnectProblem ? (
          <p className="field-error" role="alert">
            {reconnectProblem}
          </p>
        ) : null}

        <div className="settings-grid">
          <section className="card" aria-labelledby="connection-title" data-bot-state={bot.kind}>
            <div className="card__header">
              <div>
                <h2 id="connection-title">Discord connection</h2>
                <p className="card__subtitle">The bot runs with your own key.</p>
              </div>
              <StatusChip tone={connectionTone}>{connectionLabel}</StatusChip>
            </div>

            {/* R1 #13: one row for the bot: its name, then its state. */}
            <div className="connection-row">
              <span className="connection-row__icon">
                <Icon name="bot" size={24} />
              </span>
              <span className="visually-hidden" role="status" aria-live="polite" aria-atomic="true">
                Bot {connectionLabel}.
              </span>
              <div className="connection-row__copy">
                <span className="field-label">
                  {settings.botConfigured && settings.botIdentity ? settings.botIdentity : "Bot"}
                </span>
                <span className="field-help">{botLine}</span>
              </div>
            </div>

            <div className="bot-storage">
              {settings.botConfigured ? (
                <div>
                  <span className="field-label">Key storage</span>
                  <span className="field-help">
                    {settings.tokenStorage === "keychain"
                      ? "Saved in the operating system keychain."
                      : "The key is stored only until you quit the app. The bot stops then. Add the key again after a restart."}
                  </span>
                </div>
              ) : null}
              {settings.keychainError ? (
                <span className="field-error" role="alert">
                  The OS keychain is locked. Unlock it before you send messages or remove the
                  connection.
                </span>
              ) : null}
              <div>
                <span className="field-label">Server</span>
                <span className="field-help">
                  {settings.guildName
                    ? settings.guildName
                    : settings.botConfigured
                      ? "No server selected yet."
                      : "Connect the bot to choose a server."}
                </span>
              </div>
            </div>

            <div className="connection-fallback">
              <Toggle
                checked={settings.dmFallback}
                onChange={(next) => update("dmFallback", next)}
                label="Private thread if a direct message fails"
                description="The bot opens a private thread that you and moderators can read; it never posts a track in a public channel."
              />
            </div>
          </section>

          <section className="card" aria-labelledby="channels-title">
            <div className="card__header">
              <div>
                <h2 id="channels-title">Channels</h2>
                <p className="card__subtitle">
                  Public posts show progress and the reveal. Files never travel through a public
                  channel.
                </p>
                {settings.botConfigured ? null : (
                  <p className="card__subtitle">
                    The server and channels are available after you connect the bot.
                  </p>
                )}
              </div>
              {settings.botConfigured ? (
                <Button variant="secondary" onClick={() => onConfigureBot("map")}>
                  Map channels
                </Button>
              ) : null}
            </div>
            <div className="channel-map">
              <div className="channel-map__row">
                <div>
                  <span className="field-label">Announcement channel</span>
                  <span className="field-help">
                    {mode === "Queue" ? "Releases and deadlines." : "Round openings and deadlines."}
                  </span>
                </div>
                <span className="channel-map__value">
                  {settings.announcementChannelName
                    ? `#${settings.announcementChannelName}`
                    : "Not selected"}
                </span>
              </div>
              <div className="channel-map__row">
                <div>
                  <span className="field-label">Reveal channel</span>
                  <span className="field-help">The album, credits, comments, and keepsakes.</span>
                </div>
                <span className="channel-map__value">
                  {settings.revealChannelName ? `#${settings.revealChannelName}` : "Not selected"}
                </span>
              </div>
              <div className="channel-map__row">
                <div>
                  <span className="field-label">Host channel</span>
                  <span className="field-help">
                    {settings.hostChannelName
                      ? "Private channel for host alerts. The bot also keeps a short note here that says which computer runs it."
                      : "Host alerts go to the announcement channel until you set a private host channel. The bot also keeps a short note there that says which computer runs it."}
                  </span>
                </div>
                <span className="channel-map__value">
                  {settings.hostChannelName ? `#${settings.hostChannelName}` : "Not set"}
                </span>
              </div>
            </div>
          </section>

          <section className="card" aria-labelledby="schedule-title">
            <div className="card__header">
              <div>
                <h2 id="schedule-title">Schedule</h2>
                <p className="card__subtitle">
                  Defaults for new events. Each event can change its own schedule before the event
                  starts.
                </p>
              </div>
            </div>
            <div className="form-grid form-grid--schedule">
              <Field
                label="Default timezone"
                htmlFor="timezone"
                helpId="timezone-help"
                help="New events use this zone. Each event keeps its own."
              >
                <select
                  id="timezone"
                  className="input"
                  value={settings.timezone}
                  title={settings.timezone}
                  aria-describedby="timezone-help"
                  onChange={(event) => update("timezone", event.target.value)}
                >
                  {timezoneOptions(settings.timezone).map((zone) => (
                    <option value={zone} key={zone}>
                      {zone}
                    </option>
                  ))}
                </select>
              </Field>
              {/* D-117: event files stay until the host deletes them. Backups
                  keep their own count in the Backups card. */}
            </div>
          </section>

          <section className="card startup-card" aria-labelledby="startup-title">
            <div className="card__header">
              <div>
                <h2 id="startup-title">Startup</h2>
                <p className="card__subtitle">
                  The bot answers only while the app runs. Keep the app ready after a restart.
                </p>
              </div>
            </div>
            <div className="toggle-stack">
              <Toggle
                checked={settings.startAtLogin ?? true}
                onChange={(next) => update("startAtLogin", next)}
                label="Start when I sign in"
                description="Open the app and connect the bot when you sign in to this computer."
              />
            </div>
          </section>

          <section className="card" aria-labelledby="notifications-title">
            <div className="card__header">
              <div>
                <h2 id="notifications-title">Notifications</h2>
                <p className="card__subtitle">
                  Desktop notices while the app runs in the tray. Discord messages are separate.
                </p>
              </div>
            </div>
            <div className="toggle-stack">
              <Toggle
                checked={settings.notifications.deadlines}
                onChange={(next) =>
                  update("notifications", {
                    ...settings.notifications,
                    deadlines: next,
                  })
                }
                label="Deadline decisions"
                description="Tell me when a track needs a host decision."
              />
              <Toggle
                checked={settings.notifications.botOffline}
                onChange={(next) =>
                  update("notifications", {
                    ...settings.notifications,
                    botOffline: next,
                  })
                }
                label="Bot offline"
                description="Tell me when the Discord connection drops or recovers."
              />
              <Toggle
                checked={settings.notifications.releases}
                onChange={(next) =>
                  update("notifications", {
                    ...settings.notifications,
                    releases: next,
                  })
                }
                label={mode === "Queue" ? "Batch releases" : "Round releases"}
                description="Tell me when new tracks go out."
              />
            </div>
            <Button variant="secondary" icon="mail" onClick={onTestNotification}>
              Send test notification
            </Button>
          </section>

          <section className="card" aria-labelledby="appearance-title">
            <div className="card__header">
              <div>
                <h2 id="appearance-title">Appearance</h2>
                <p className="card__subtitle">Choose how the app looks.</p>
              </div>
            </div>
            <div className="theme-options" role="radiogroup" aria-labelledby="appearance-title">
              {themes.map((theme) => (
                <label
                  key={theme.value}
                  className={`theme-option ${
                    settings.theme === theme.value ? "theme-option--active" : ""
                  }`}
                >
                  <input
                    className="visually-hidden"
                    type="radio"
                    name="theme"
                    value={theme.value}
                    checked={settings.theme === theme.value}
                    onChange={() => onTheme(theme.value)}
                  />
                  <Icon
                    name={
                      theme.value === "light"
                        ? "sun"
                        : theme.value === "system"
                          ? "monitor"
                          : "moon"
                    }
                    size={20}
                  />
                  <span>
                    <strong>{theme.label}</strong>
                    <small>{theme.detail}</small>
                  </span>
                  {settings.theme === theme.value ? (
                    <Icon name="check" size={16} className="theme-option__check" />
                  ) : null}
                </label>
              ))}
            </div>
          </section>

          {audio ? (
            <section className="card" aria-labelledby="audio-title">
              <div className="card__header">
                <div>
                  <h2 id="audio-title">Audio previews</h2>
                  <p className="card__subtitle">Preview and the A/B audio check use openmpt123.</p>
                </div>
                <StatusChip tone={audio.available ? "muted" : "warn"}>
                  {audio.available
                    ? audio.origin === "bundled"
                      ? "Bundled"
                      : "On this computer"
                    : "Off"}
                </StatusChip>
              </div>
              <p
                className={audio.available ? "muted" : "save-state save-state--warn"}
                role={audio.available ? undefined : "status"}
              >
                {audio.detail}
              </p>
              {!audio.available ? (
                <p className="muted">
                  Module delivery still works. The A/B audio check is recorded as unverified for
                  each module.
                </p>
              ) : null}
            </section>
          ) : null}

          <BlockedPeopleCard timezone={settings.timezone} onUnblocked={onUnblocked} />

          <ExportsCard />

          <BackupCard
            timezone={settings.timezone}
            tokenConfigured={settings.botConfigured}
            bot={bot}
            onEnterToken={onConfigureBot}
            onReconnectBot={() => void reconnectBot()}
            onRestored={onRestored}
            onBotStopped={onBotStopped}
            onBotLock={onBotLock}
            onOpenDecisions={onOpenDecisions}
            onOpenPeople={onOpenPeople}
            onDialogChange={setBackupDialogOpen}
            refreshToken={backupRefresh}
          />

          {canDelete ? (
            <section className="card" aria-labelledby="delete-event-title">
              <div className="card__header">
                <div>
                  <h2 id="delete-event-title">Delete event data</h2>
                  <p className="card__subtitle">
                    Remove this event and its local files from this computer.
                  </p>
                </div>
              </div>
              <div className="bot-remove">
                <div>
                  <span className="field-label">Delete event data</span>
                  <span className="field-help">
                    Deletes the event database, every stored track version, the previews, and the
                    app's local recovery copies. You cannot undo this.
                  </span>
                </div>
                <Button
                  variant="danger"
                  icon="trash"
                  disabled={deleteRefusal !== null}
                  describedBy={deleteRefusal ? "delete-event-refusal" : undefined}
                  onClick={() => {
                    setDeleteProblem(null);
                    setDeleteNotice(null);
                    setDeleteTyped("");
                    setDeleteOpen(true);
                  }}
                >
                  Delete event data
                </Button>
              </div>
              {deleteRefusal ? (
                <p className="field-help" id="delete-event-refusal">
                  {deleteRefusal}
                </p>
              ) : null}
              {deleteWarning ? (
                <p className="save-state save-state--warn" role="status">
                  <Icon name="alert" size={16} />
                  {deleteWarning}
                </p>
              ) : null}
            </section>
          ) : null}
        </div>
      </form>

      {deleteOpen ? (
        <Dialog
          title="Delete this event?"
          labelledBy="delete-event-dialog-title"
          onClose={closeDelete}
          closeDisabled={deleteBusy || exporting}
          initialFocusId="delete-event-confirm"
          returnFocusId="delete-event-title"
          busy={deleteBusy}
          footer={
            <>
              <Button
                id="delete-event-cancel"
                variant="secondary"
                disabled={deleteBusy || exporting}
                onClick={closeDelete}
              >
                Cancel
              </Button>
              <Button variant="secondary" disabled={deleteBusy || exporting} onClick={exportFirst}>
                {exporting ? "Saving the backup…" : "Export a backup first"}
              </Button>
              <Button
                variant="danger"
                disabled={deleteBusy || exporting || !deleteMatches}
                onClick={deleteEventData}
              >
                {deleteBusy ? "Deleting…" : "Delete event data"}
              </Button>
            </>
          }
        >
          <p>
            This deletes the event database, every stored track version, the previews, and the app's
            local recovery copies. Backups that you exported stay. You cannot undo this.
          </p>
          <Field
            label="Event name"
            htmlFor="delete-event-confirm"
            help={
              deleteWord
                ? `Type ${deleteWord} to confirm.`
                : "The event name is not loaded, so the delete stays off."
            }
          >
            <input
              id="delete-event-confirm"
              className="input"
              value={deleteTyped}
              autoComplete="off"
              spellCheck={false}
              onChange={(event) => setDeleteTyped(event.target.value)}
            />
          </Field>
          {deleteNotice ? (
            <p className="save-state" role="status">
              {deleteNotice}
            </p>
          ) : null}
          {deleteProblem ? (
            <p className="field-error" role="alert">
              {deleteProblem}
            </p>
          ) : null}
        </Dialog>
      ) : null}
    </div>
  );
}

export function SettingsSkeleton() {
  return (
    <div className="view" role="status" aria-busy="true" aria-label="Loading settings">
      <span className="visually-hidden">Loading settings</span>
      <div className="page-header">
        <div className="page-header__copy">
          <Skeleton width="90px" height={12} />
          <Skeleton width="420px" height={38} className="skeleton--title" />
          <Skeleton width="min(100%, 560px)" height={16} />
        </div>
      </div>
      <div className="settings-grid">
        {Array.from({ length: 4 }, (_, index) => (
          <section className="card" key={index}>
            <Skeleton width="40%" height={22} />
            <div className="skeleton-stack">
              <Skeleton width="92%" height={14} />
              <Skeleton width="70%" height={14} />
              <Skeleton width="100%" height={44} />
            </div>
          </section>
        ))}
      </div>
    </div>
  );
}
