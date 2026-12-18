import packageInfo from "../../package.json";
import { convertFileSrc, invoke } from "@tauri-apps/api/core";
import { HOST_COMMENT_AUTHOR } from "../types";
import { nowSecs, roundWords } from "../format";
import { peopleCsv } from "../peopleStatus";
import {
  isPermissionGranted,
  requestPermission,
  sendNotification,
} from "@tauri-apps/plugin-notification";
import type {
  AddPersonCheck,
  AlbumArtInfo,
  AuditEntry,
  AuditPage,
  BackupItem,
  BackupStatus,
  BlockList,
  BlockRequest,
  RestoreDone,
  RestorePreview,
  RestoreSource,
  BotPreview,
  BotSetupInput,
  BotStatus,
  ChannelOption,
  MemberOption,
  MemberResolution,
  MemberSearch,
  TestDmResult,
  EventDraft,
  EventSummary,
  ExportReadiness,
  KeepsakeFolder,
  FillInReview,
  GuildOption,
  HandoverSheet,
  HostProblem,
  HostSettings,
  LateSeed,
  MissionControl,
  NudgeResult,
  PackInfo,
  ParticipantTurn,
  PeopleData,
  PersonRow,
  PlanData,
  PlanEditCandidate,
  PauseEvent,
  RevealData,
  RevealPackage,
  RevealTrack,
  RosterLock,
  RoundOpen,
  Scenario,
  SeedReview,
  SetupData,
  Theme,
  ViewKey,
} from "../types";
import {
  demoAuditLog,
  demoBackupStatus,
  demoBotChannels,
  demoBotPreview,
  demoBotPreviewFor,
  demoChannels,
  demoAddPerson,
  demoCheckAddPerson,
  demoMembers,
  demoNudge,
  demoNudgeNeeding,
  demoGuilds,
  demoHandover,
  demoMissionControl,
  demoPeople,
  demoRemoveParticipant,
  demoRestoreRemoved,
  demoBlockPerson,
  demoListBlocks,
  demoUnblockPerson,
  demoLinkAccounts,
  demoUnlinkAccounts,
  demoPlan,
  demoRevealPackage,
  demoSaveSetup,
  demoSettings,
  demoSetup,
  type BackupScenario,
} from "./demo";
import {
  demoDecideLateSeed,
  demoEventState,
  demoPause,
  demoResolveAssignment,
  demoResume,
  demoRevealPublished,
  demoSetRoundDeadline,
  demoSetSeedDeadline,
  demoShiftRoundDeadline,
  demoStopQueue,
  resetDemoEvent,
} from "./demoStore";

export class HostError extends Error {
  readonly code: string;
  readonly detail: string | null;

  constructor(message: string, code: string, detail: string | null = null) {
    super(message);
    this.name = "HostError";
    this.code = code;
    this.detail = detail;
  }
}

export function describeHostError(error: unknown, fallbackCode = "MSW-UI-001"): HostProblem {
  if (error && typeof error === "object") {
    const candidate = error as Partial<HostProblem>;
    if (typeof candidate.code === "string" && typeof candidate.message === "string") {
      return {
        code: candidate.code,
        message: candidate.message,
        detail: typeof candidate.detail === "string" ? candidate.detail : null,
      };
    }
  }
  if (error instanceof HostError) {
    return {
      code: error.code,
      message: error.message,
      detail: error.detail,
    };
  }
  if (typeof error === "string") {
    const match = /^(MSW-[A-Z]+-\d{3}):\s*([\s\S]+)$/.exec(error.trim());
    if (match) {
      return { code: match[1], message: match[2], detail: null };
    }
    return { code: fallbackCode, message: error, detail: null };
  }
  if (error instanceof Error) {
    return { code: fallbackCode, message: error.message, detail: null };
  }
  return {
    code: fallbackCode,
    message: "The command failed.",
    detail: null,
  };
}

export function isDemoMode(): boolean {
  if (import.meta.env.VITE_DEMO === "1") {
    return true;
  }
  const params = new URLSearchParams(window.location.search);
  return import.meta.env.DEV && params.get("demo") === "1";
}

export function initialScenario(): Scenario {
  const value = new URLSearchParams(window.location.search).get("state");
  const allowed: Scenario[] = [
    "default",
    "empty",
    "loading",
    "error",
    "long",
    "dense",
    "offline",
    "reconnecting",
    "not-started",
    "lock-ready",
    "extension-ready",
    "round-ready",
    "reveal-ready",
    "join-phase",
    "join-late",
    "join-open",
    "join-empty",
    "join-seeded",
    "join-closed",
    "join-offline",
    "fill-in-assigned",
    "seed-setup",
    "infeasible",
    "flexible",
    "stranded",
    "stranded-round",
    "queue",
    "queue-invalid",
    "expiry",
    "outage",
    "quiet",
    "published",
    "leave",
    "untitled",
  ];
  return allowed.includes(value as Scenario) ? (value as Scenario) : "default";
}

export function initialView(): ViewKey {
  const value = new URLSearchParams(window.location.search).get("view");
  const allowed: ViewKey[] = [
    "mission",
    "setup",
    "people",
    "plan",
    "reveal",
    "audit",
    "settings",
    "help",
  ];
  return allowed.includes(value as ViewKey) ? (value as ViewKey) : "mission";
}

export function initialTheme(): Theme {
  const value = new URLSearchParams(window.location.search).get("theme");
  if (value === "light" || value === "dark") {
    return value;
  }
  const media = window.matchMedia?.("(prefers-color-scheme: light)");
  return media?.matches ? "light" : "dark";
}

function pause(milliseconds: number): Promise<void> {
  return new Promise((resolve) => {
    window.setTimeout(resolve, milliseconds);
  });
}

function forceLoading<T>(): Promise<T> {
  return new Promise<T>(() => {
    // A deliberate non-resolving promise for the loading review state.
  });
}

function forceError(): never {
  throw new HostError("The app could not load your event data. Your data is safe.", "MSW-UI-001");
}

export async function loadMissionControl(scenario: Scenario): Promise<MissionControl> {
  if (scenario === "loading") {
    return forceLoading<MissionControl>();
  }
  if (scenario === "error") {
    forceError();
  }
  if (isDemoMode()) {
    await pause(220);
    return demoMissionControl(scenario);
  }
  return invoke<MissionControl>("host_mission_control");
}

export async function loadSettings(scenario: Scenario): Promise<HostSettings> {
  if (scenario === "loading") {
    return forceLoading<HostSettings>();
  }
  if (scenario === "error") {
    forceError();
  }
  if (isDemoMode()) {
    await pause(160);
    const settings = await demoSettings(scenario);
    // `bot=0` shows the screens a host sees before the bot token exists.
    return new URLSearchParams(window.location.search).get("bot") === "0"
      ? { ...settings, botConfigured: false }
      : settings;
  }
  const settings = await invoke<HostSettings>("host_settings");
  try {
    const status = await invoke<BotStatus>("host_bot_status");
    if (status.keychainError) {
      return { ...settings, keychainError: true };
    }
    return {
      ...settings,
      keychainError: false,
      botConfigured: status.configured,
      tokenStorage: status.tokenStorage,
      gateway: status.gateway,
    };
  } catch {
    return settings;
  }
}

export async function validateBotToken(token: string): Promise<BotPreview> {
  if (isDemoMode()) {
    await pause(320);
    const value = token.trim();
    if (value.length < 20 || value.split(".").length !== 3 || !/^[A-Za-z0-9._-]+$/.test(value)) {
      throw new HostError("The key does not have the expected shape.", "MSW-BOT-001");
    }
    return demoBotPreviewFor(initialScenario());
  }
  return invoke<BotPreview>("host_bot_validate", { token });
}

export async function loadBotGuilds(token: string): Promise<GuildOption[]> {
  if (isDemoMode()) {
    await pause(240);
    const state = new URLSearchParams(window.location.search).get("botError");
    if (state === "wait") {
      return [];
    }
    if (state === "joined") {
      return demoGuilds.slice(0, 1);
    }
    return demoGuilds;
  }
  return invoke<GuildOption[]>("host_bot_guilds", { token });
}

export async function loadBotChannels(token: string, guildId: string): Promise<ChannelOption[]> {
  if (isDemoMode()) {
    await pause(240);
    return demoBotChannels();
  }
  return invoke<ChannelOption[]>("host_bot_channels", { token, guildId });
}

export async function saveBotSetup(input: BotSetupInput): Promise<HostSettings> {
  if (isDemoMode()) {
    await pause(420);
    const keychainDown = new URLSearchParams(window.location.search).get("botKeychain") === "down";
    if (keychainDown && !input.allowSessionOnly) {
      throw new HostError(
        "The OS keychain is not available. Install a Secret Service provider, or choose the session-only option.",
        "MSW-BOT-002",
      );
    }
    const guild = demoGuilds.find((entry) => entry.id === input.guildId);
    const announcement = demoChannels.find((entry) => entry.id === input.announcementChannelId);
    const reveal = demoChannels.find((entry) => entry.id === input.revealChannelId);
    const host = demoChannels.find((entry) => entry.id === input.hostChannelId);
    return {
      ...(await demoSettings("default")),
      botConfigured: true,
      botIdentity: demoBotPreview.identity,
      tokenStorage: input.allowSessionOnly ? "session" : "keychain",
      guildId: guild?.id ?? "",
      guildName: guild?.name ?? "",
      announcementChannelId: announcement?.id ?? "",
      announcementChannelName: announcement?.name ?? "",
      revealChannelId: reveal?.id ?? "",
      revealChannelName: reveal?.name ?? "",
      hostChannelId: host?.id ?? "",
      hostChannelName: host?.name ?? "",
    };
  }
  return invoke<HostSettings>("host_bot_save", { input });
}

/** Read the saved bot again with the stored token. */
export async function previewSavedBot(): Promise<BotPreview> {
  if (isDemoMode()) {
    await pause(200);
    return demoBotPreview;
  }
  return invoke<BotPreview>("host_bot_preview");
}

/** Prefix search over the saved server's members. Two letters minimum. */
export async function searchBotMembers(query: string): Promise<MemberSearch> {
  if (isDemoMode()) {
    await pause(160);
    const needle = query.trim().toLowerCase();
    const members = demoMembers.filter(
      (member) =>
        member.name.toLowerCase().startsWith(needle) ||
        member.username.toLowerCase().startsWith(needle),
    );
    return { members, truncated: false };
  }
  return invoke<MemberSearch>("host_bot_search_members", { query });
}

/** Resolve a pasted id, mention, or profile link. */
export async function resolveBotMember(account: string): Promise<MemberResolution> {
  if (isDemoMode()) {
    await pause(160);
    const person = demoMembers.find((member) => account.includes(member.id));
    if (!person) {
      throw new Error("That is not a Discord user id, mention, or profile link.");
    }
    return { person, isMember: true };
  }
  return invoke<MemberResolution>("host_bot_member", { account });
}

export async function loadBotMembers(): Promise<MemberOption[]> {
  if (isDemoMode()) {
    await pause(240);
    return demoMembers;
  }
  return invoke<MemberOption[]>("host_bot_members");
}

/** Without a user, the test goes to the bot application owner. */
export async function sendBotTestDm(userId?: string): Promise<TestDmResult> {
  if (isDemoMode()) {
    await pause(260);
    return { messageId: "", recipient: "" };
  }
  return invoke<TestDmResult>("host_bot_test_dm", { userId: userId ?? null });
}

export async function loadAlbumArt(): Promise<AlbumArtInfo | null> {
  if (isDemoMode()) {
    return null;
  }
  return invoke<AlbumArtInfo | null>("host_album_art");
}

export async function uploadAlbumArt(path: string): Promise<AlbumArtInfo> {
  if (isDemoMode()) {
    await pause(240);
    return { filename: "album-art.png", extension: "png", size: 240_000 };
  }
  return invoke<AlbumArtInfo>("host_upload_album_art", { path });
}

export async function removeAlbumArt(): Promise<boolean> {
  if (isDemoMode()) {
    await pause(120);
    return true;
  }
  return invoke<boolean>("host_remove_album_art");
}

export async function repairBotAccess(): Promise<string> {
  if (isDemoMode()) {
    await pause(240);
    return demoBotPreview.inviteUrl;
  }
  return invoke<string>("host_bot_repair");
}

export async function clearBotSetup(): Promise<HostSettings> {
  if (isDemoMode()) {
    await pause(240);
    return {
      ...(await demoSettings("empty")),
      theme: (await demoSettings("default")).theme,
    };
  }
  return invoke<HostSettings>("host_bot_clear");
}

/** The newest page of the audit log. Pass a page's `nextBeforeId` for older. */
export async function loadAuditLog(
  scenario: Scenario,
  beforeId?: number | null,
  query?: string,
): Promise<AuditPage> {
  if (scenario === "loading") {
    return forceLoading<AuditPage>();
  }
  if (scenario === "error") {
    forceError();
  }
  if (isDemoMode()) {
    await pause(180);
    const all = await demoAuditLog(scenario);
    const needle = query?.trim().toLowerCase() ?? "";
    const entries = needle
      ? all.filter((entry) =>
          [
            roundWords(entry.actor),
            entry.action,
            roundWords(entry.subject),
            roundWords(entry.reason),
            entry.code,
          ]
            .join(" ")
            .toLowerCase()
            .includes(needle),
        )
      : all;
    return {
      entries,
      hasMore: false,
      total: entries.length,
      nextBeforeId: null,
    };
  }
  return invoke<AuditPage>(
    "host_audit_log",
    query?.trim() ? { beforeId: beforeId ?? null, query } : beforeId == null ? {} : { beforeId },
  );
}

/** Every entry, for the CSV export. The view itself loads pages. */
export async function loadAllAuditLog(scenario: Scenario): Promise<AuditEntry[]> {
  if (isDemoMode()) {
    return demoAuditLog(scenario);
  }
  const entries: AuditEntry[] = [];
  let beforeId: number | null = null;
  for (;;) {
    const page: AuditPage = await invoke<AuditPage>("host_audit_log", {
      limit: 1000,
      beforeId,
    });
    entries.push(...page.entries);
    if (!page.hasMore || page.nextBeforeId == null) {
      return entries;
    }
    beforeId = page.nextBeforeId;
  }
}

export async function saveSettings(settings: HostSettings): Promise<HostSettings> {
  if (isDemoMode()) {
    await pause(420);
    return settings;
  }
  return invoke<HostSettings>("save_host_settings", { settings });
}

export async function sendTestNotification(): Promise<string> {
  if (isDemoMode()) {
    await pause(180);
    return "Preview: native notifications are not sent in this build.";
  }
  let granted = await isPermissionGranted();
  if (!granted) {
    granted = (await requestPermission()) === "granted";
  }
  if (!granted) {
    throw new Error("Notifications are blocked. Allow them in the operating system settings.");
  }
  sendNotification({
    title: "Monsquaz Swap",
    body: "Native notices are ready. Deadline decisions will appear here.",
  });
  return "Test notification sent.";
}

/** Download a CSV through the browser. The file never leaves this computer. */
function downloadCsv(filename: string, text: string): void {
  const blob = new Blob([text], { type: "text/csv;charset=utf-8" });
  const link = document.createElement("a");
  link.href = URL.createObjectURL(blob);
  link.download = filename;
  link.click();
  URL.revokeObjectURL(link.href);
}

export function exportAuditCsv(entries: AuditEntry[]): void {
  const header = ["time", "actor", "action", "subject", "reason", "code"];
  const rows = entries.map((entry) =>
    [
      entry.atFull ?? entry.at,
      entry.actor,
      entry.action,
      roundWords(entry.subject),
      roundWords(entry.reason),
      entry.code,
    ]
      .map((value) => {
        const safe = /^[=+\-@]/.test(value) ? `'${value}` : value;
        return `"${safe.replace(/"/g, '""')}"`;
      })
      .join(","),
  );
  downloadCsv("monsquaz-audit-log.csv", [header.join(","), ...rows].join("\n"));
}

/** The roster snapshot uses the status that the view shows (MSW-220). */
export function exportPeopleCsv(rows: PersonRow[], timezone?: string, capLimit = 20): void {
  downloadCsv("monsquaz-participants.csv", peopleCsv(rows, timezone, capLimit));
}

export async function loadSetup(scenario: Scenario): Promise<SetupData> {
  if (scenario === "loading") {
    return forceLoading<SetupData>();
  }
  if (scenario === "error") {
    forceError();
  }
  if (isDemoMode()) {
    await pause(180);
    return demoSetup(scenario);
  }
  return invoke<SetupData>("host_event_setup");
}

export async function loadPeople(scenario: Scenario): Promise<PeopleData> {
  if (scenario === "loading") {
    return forceLoading<PeopleData>();
  }
  if (scenario === "error") {
    forceError();
  }
  if (isDemoMode()) {
    await pause(180);
    return demoPeople(scenario);
  }
  return invoke<PeopleData>("host_people");
}

/** MSW-246: one nudge for the turn a person holds now. */
export async function nudgePerson(userId: string): Promise<NudgeResult> {
  if (isDemoMode()) {
    return demoNudge(userId);
  }
  return invoke<NudgeResult>("host_nudge_person", { userId });
}

/** MSW-246: one action for every person who needs a nudge now. */
export async function nudgeNeeding(): Promise<number> {
  if (isDemoMode()) {
    return demoNudgeNeeding();
  }
  return invoke<number>("host_nudge_needing");
}

/** MSW-246: the plan re-check before the host adds a person. */
export async function checkAddPerson(userId: string, displayName: string): Promise<AddPersonCheck> {
  if (isDemoMode()) {
    await pause(220);
    return demoCheckAddPerson(userId, displayName);
  }
  return invoke<AddPersonCheck>("host_check_add_person", {
    userId,
    displayName,
  });
}

/** MSW-246: add a person for the rounds that have not opened. */
export async function addPerson(
  userId: string,
  displayName: string,
  seedPath?: string,
): Promise<PeopleData> {
  if (isDemoMode()) {
    await pause(260);
    return demoAddPerson(userId, displayName);
  }
  return invoke<PeopleData>("host_add_person", { userId, displayName, seedPath });
}

/** The host claims an open offer for a person who cannot use Discord. */
export async function claimForParticipant(userId: string): Promise<PeopleData> {
  if (isDemoMode()) {
    await pause(220);
    return demoPeople(initialScenario());
  }
  return invoke<PeopleData>("host_claim_for_participant", { userId });
}

/** The host adds a seed for an existing signed-up person. */
export async function addSeedForParticipant(userId: string, seedPath: string): Promise<PeopleData> {
  if (isDemoMode()) {
    await pause(220);
    return demoPeople(initialScenario());
  }
  return invoke<PeopleData>("host_add_seed_for_participant", { userId, seedPath });
}

/** The host asks for an extension for a person. */
export async function extendForParticipant(userId: string, hours = 6): Promise<PeopleData> {
  if (isDemoMode()) {
    await pause(220);
    return demoPeople(initialScenario());
  }
  return invoke<PeopleData>("host_extend_for_participant", { userId, hours });
}

/** The host skips a turn for a person who cannot use Discord. */
export async function skipForParticipant(userId: string): Promise<PeopleData> {
  if (isDemoMode()) {
    await pause(220);
    return demoPeople(initialScenario());
  }
  return invoke<PeopleData>("host_skip_for_participant", { userId });
}

/** Start the queue. The start sends the first batch (MSW-279). */
export async function startQueueEvent(): Promise<EventSummary & { offers: number }> {
  if (isDemoMode()) {
    await pause(300);
    return { ...demoEventSummary({ stage: "Active" }), offers: 8 };
  }
  return invoke<EventSummary & { offers: number }>("host_start_queue_event");
}

/**
 * D-125: stop the queue. Open offers and claimed turns finish; no new batch
 * starts. The final editors get a short title round before the reveal.
 */
export type QueueStopResult = EventSummary & {
  /** Tracks that never reached the end of the queue. */
  tracksOut: number;
  /** Turns that stay open after the stop; their people were told. */
  openTurns: number;
  /** Final editors that got a title ask. */
  titlesAsked: number;
  /** The deadline of the title round, in UTC seconds. */
  titleDueAt: number | null;
  /** True when the queue was already stopped; nothing changed. */
  alreadyStopped: boolean;
};

export async function stopQueueEvent(): Promise<QueueStopResult> {
  if (isDemoMode()) {
    await pause(200);
    const event = (await demoMissionControl(initialScenario())).event!;
    demoStopQueue();
    return {
      ...event,
      tracksOut: 0,
      openTurns: 0,
      titlesAsked: 0,
      titleDueAt: null,
      alreadyStopped: false,
    };
  }
  return invoke<QueueStopResult>("host_stop_queue");
}

export async function dispatchQueueWave(): Promise<{ offers: number }> {
  if (isDemoMode()) {
    await pause(320);
    return { offers: 4 };
  }
  return invoke<{ offers: number }>("host_queue_dispatch");
}

/** MSW-201: the host adds a file for a participant who cannot send it. */
export async function addFileForParticipant(
  eventId: string,
  participantId: string,
  path: string,
): Promise<ParticipantTurn> {
  if (isDemoMode()) {
    await pause(260);
    return {
      participantId,
      displayName: "Noor",
      trackCode: "SCZ7MH",
      round: 3,
      state: "submitted",
      dueAt: nowSecs() + 86_400,
      submittedAt: nowSecs(),
      version: 3,
      lateAddedByHost: false,
    };
  }
  return invoke<ParticipantTurn>("host_submit_for_participant", {
    eventId,
    participantId,
    path,
  });
}

export async function setParticipantPaused(userId: string, paused: boolean): Promise<PeopleData> {
  if (isDemoMode()) {
    await pause(220);
    return demoPeople("default");
  }
  return invoke<PeopleData>("host_set_participant_paused", { userId, paused });
}

/** The host raises one claim cap after a strict plan is refused (MSW-237). */
export async function setClaimCap(userId: string, claimCap: number): Promise<PeopleData> {
  if (isDemoMode()) {
    await pause(220);
    return demoPeople("default");
  }
  return invoke<PeopleData>("host_set_claim_cap", { userId, claimCap });
}

/** D-051: the host marks a participant as left. The UI confirms twice. */
export async function markParticipantLeft(userId: string): Promise<PeopleData> {
  if (isDemoMode()) {
    await pause(220);
    return demoPeople("default");
  }
  return invoke<PeopleData>("host_mark_participant_left", { userId });
}

/** D-051: the bot asks a participant who left to come back. */
export async function answerRestore(userId: string, approve: boolean): Promise<PeopleData> {
  if (isDemoMode()) {
    return demoPeople(initialScenario());
  }
  return invoke<PeopleData>("host_answer_restore", { userId, approve });
}

/** The host withdraws a restore invite that the person has not answered. */
export async function cancelRestore(userId: string): Promise<PeopleData> {
  if (isDemoMode()) {
    return demoPeople(initialScenario());
  }
  return invoke<PeopleData>("host_cancel_restore", { userId });
}

export async function restoreParticipant(userId: string): Promise<PeopleData> {
  if (isDemoMode()) {
    await pause(220);
    return demoPeople("default");
  }
  return invoke<PeopleData>("host_restore_participant", { userId });
}

/** D-127: the host undoes a removal. A blocked person is refused. */
export async function restoreRemovedParticipant(userId: string): Promise<PeopleData> {
  if (isDemoMode()) {
    await pause(220);
    return demoRestoreRemoved(userId);
  }
  return invoke<PeopleData>("host_restore_removed", { userId });
}

/** D-058, MSW-116: the host removes a person. The reason is host-only. */
export async function removeParticipant(userId: string, reason: string): Promise<PeopleData> {
  if (isDemoMode()) {
    await pause(220);
    return demoRemoveParticipant(userId);
  }
  return invoke<PeopleData>("host_remove_participant", { userId, reason });
}

/** D-110: the block lists, the newest first. */
export async function listBlocks(): Promise<BlockList> {
  if (isDemoMode()) {
    await pause(160);
    return demoListBlocks();
  }
  return invoke<BlockList>("host_list_blocks");
}

/** D-110: block a person, or ban a participant of the current event. */
export async function blockPerson(request: BlockRequest): Promise<BlockList> {
  if (isDemoMode()) {
    await pause(220);
    return demoBlockPerson(request);
  }
  return invoke<BlockList>("host_block_person", { request });
}

/** D-110: lift one block. A null event is the block for every event. */
export async function unblockPerson(userId: string, eventId: string | null): Promise<BlockList> {
  if (isDemoMode()) {
    await pause(200);
    return demoUnblockPerson(userId, eventId);
  }
  return invoke<BlockList>("host_unblock_person", { userId, eventId });
}

/** D-058, MSW-116: link a second account of the same person. */
export async function linkAccounts(participantId: string, linkedId: string): Promise<PeopleData> {
  if (isDemoMode()) {
    await pause(220);
    return demoLinkAccounts(participantId, linkedId);
  }
  return invoke<PeopleData>("host_link_accounts", { participantId, linkedId });
}

/** D-058, MSW-116: unlink the second account. The seen ledger is untouched. */
export async function unlinkAccounts(userId: string): Promise<PeopleData> {
  if (isDemoMode()) {
    await pause(220);
    return demoUnlinkAccounts(userId);
  }
  return invoke<PeopleData>("host_unlink_accounts", { userId });
}

export async function addAvailability(
  participantId: string,
  startsAt: number,
  endsAt: number,
  note: string,
): Promise<PeopleData> {
  if (isDemoMode()) {
    await pause(200);
    return demoPeople("default");
  }
  return invoke<PeopleData>("host_add_availability", {
    participantId,
    startsAt,
    endsAt,
    note: note || null,
  });
}

export async function removeAvailability(id: string): Promise<PeopleData> {
  if (isDemoMode()) {
    await pause(180);
    return demoPeople("default");
  }
  return invoke<PeopleData>("host_remove_availability", { id });
}

let demoPlanState: PlanData | null = null;

export function resetDemoPlan(): void {
  demoPlanState = null;
}

/** MSW-277: forget every host action the preview applied to the event. */
export function resetDemoHostActions(): void {
  resetDemoEvent();
}

/** MSW-277: the preview writes the sheet it shows, through the browser. */
export { demoHandoverFile } from "./demo";

export async function loadHandover(): Promise<HandoverSheet> {
  if (isDemoMode()) {
    return demoHandover(initialScenario());
  }
  return invoke<HandoverSheet>("host_handover_sheet");
}

/** Write the sheet through the path that the save dialog returned. */
export async function exportHandover(path: string, format: "csv" | "html"): Promise<void> {
  if (isDemoMode()) {
    await pause(200);
    return;
  }
  await invoke<void>("host_export_handover", { path, format });
}

export async function loadPlan(scenario: Scenario): Promise<PlanData> {
  if (scenario === "loading") {
    return forceLoading<PlanData>();
  }
  if (scenario === "error") {
    forceError();
  }
  if (isDemoMode()) {
    await pause(180);
    const data = await demoPlan(scenario);
    demoPlanState = data;
    return structuredClone(data);
  }
  return invoke<PlanData>("host_plan");
}

export async function generatePlan(): Promise<PlanData> {
  if (isDemoMode()) {
    await pause(420);
    demoPlanState = await demoPlan("default");
    return structuredClone(demoPlanState);
  }
  return invoke<PlanData>("host_generate_plan");
}

export async function repairGroups(): Promise<PlanData> {
  if (isDemoMode()) {
    await pause(320);
    demoPlanState = demoPlanState ?? (await demoPlan("default"));
    return structuredClone(demoPlanState);
  }
  return invoke<PlanData>("host_repair_groups");
}

function demoSwapValid(
  plan: PlanData,
  round: number,
  trackCode: string,
  participantId: string,
): boolean {
  const track = plan.matrix.find((item) => item.trackCode === trackCode);
  const target = track?.cells.find((cell) => cell.round === round);
  if (!track || !target || target.participantId === participantId) {
    return false;
  }
  const current = plan.matrix
    .flatMap((item) => item.cells)
    .find((cell) => cell.round === round && cell.participantId === participantId);
  if (!current) {
    return false;
  }
  if (track.ownerId === participantId) {
    return false;
  }
  const currentTrack = plan.matrix.find((item) => item.trackCode === current.trackCode);
  if (!currentTrack || currentTrack.ownerId === target.participantId) {
    return false;
  }
  const candidateSawTarget = plan.matrix.some(
    (item) =>
      item.trackCode === trackCode &&
      item.cells.some((cell) => cell.round !== round && cell.participantId === participantId),
  );
  if (candidateSawTarget) {
    return false;
  }
  const displacedSawCurrent = plan.matrix.some(
    (item) =>
      item.trackCode === current.trackCode &&
      item.cells.some(
        (cell) => cell.round !== round && cell.participantId === target.participantId,
      ),
  );
  return !displacedSawCurrent;
}

export async function loadPlanEditCandidates(
  round: number,
  trackCode: string,
): Promise<PlanEditCandidate[]> {
  if (isDemoMode()) {
    await pause(160);
    if (!demoPlanState) {
      demoPlanState = await demoPlan("default");
    }
    if (new URLSearchParams(window.location.search).get("nocandidates") === "1") {
      return [];
    }
    const plan = demoPlanState;
    const target = plan.matrix
      .find((item) => item.trackCode === trackCode)
      ?.cells.find((cell) => cell.round === round);
    if (!target) {
      return [];
    }
    const people = new Map<string, string>();
    for (const track of plan.matrix) {
      for (const cell of track.cells) {
        if (cell.round === round && cell.participantId) {
          people.set(cell.participantId, cell.participantName);
        }
      }
    }
    return [...people]
      .filter(
        ([participantId]) =>
          participantId !== target.participantId &&
          demoSwapValid(plan, round, trackCode, participantId),
      )
      .map(([participantId, participantName]) => ({
        participantId,
        participantName,
        currentTrack:
          plan.matrix
            .flatMap((item) => item.cells)
            .find((cell) => cell.round === round && cell.participantId === participantId)
            ?.trackCode ?? "",
      }))
      .sort((left, right) => left.participantName.localeCompare(right.participantName));
  }
  return invoke<PlanEditCandidate[]>("host_plan_edit_candidates", {
    round,
    trackCode,
  });
}

export async function editPlanAssignment(
  round: number,
  trackCode: string,
  participantId: string,
  expectedVersion: number,
): Promise<PlanData> {
  if (isDemoMode()) {
    await pause(260);
    if (!demoPlanState) {
      demoPlanState = await demoPlan("default");
    }
    if (demoPlanState.version !== expectedVersion) {
      throw new Error("The plan changed. Close this dialog and try again.");
    }
    if (!demoSwapValid(demoPlanState, round, trackCode, participantId)) {
      throw new Error("That person cannot take this track without breaking a rule.");
    }
    const track = demoPlanState.matrix.find((item) => item.trackCode === trackCode);
    const target = track?.cells.find((cell) => cell.round === round);
    const current = demoPlanState.matrix
      .flatMap((item) => item.cells)
      .find((cell) => cell.round === round && cell.participantId === participantId);
    if (!target || !current) {
      throw new Error("That assignment cannot be changed.");
    }
    const previous = {
      participantId: target.participantId,
      participantName: target.participantName,
    };
    target.participantId = current.participantId;
    target.participantName = current.participantName;
    current.participantId = previous.participantId;
    current.participantName = previous.participantName;
    demoPlanState.version += 1;
    return structuredClone(demoPlanState);
  }
  return invoke<PlanData>("host_edit_plan_assignment", {
    round,
    trackCode,
    participantId,
    expectedVersion,
  });
}

const demoRevealTracks: RevealTrack[] = [
  {
    trackCode: "S7F3A",
    seedOwnerName: "Ari",
    seedOwner: "user-ari",
    entries: [
      { round: 0, displayName: "Noor", status: "Submitted", fillIn: false },
      { round: 1, displayName: "Remy", status: "Submitted", fillIn: false },
    ],
  },
  {
    trackCode: "S4K2M",
    seedOwnerName: "Noor",
    seedOwner: "user-noor",
    entries: [
      { round: 0, displayName: "Jules", status: "Submitted", fillIn: true },
      { round: 1, displayName: "Ari", status: "SkippedAfterClaim", fillIn: false },
    ],
  },
];

export async function lockRoster(): Promise<RosterLock> {
  if (isDemoMode()) {
    await pause(300);
    return { active: 12, dropped: 0 };
  }
  return invoke<RosterLock>("host_lock_roster");
}

export async function openRound(round: number): Promise<RoundOpen> {
  if (isDemoMode()) {
    await pause(360);
    return { round, offers: 12 };
  }
  return invoke<RoundOpen>("host_open_round", { round });
}

export async function decideExtension(
  decisionId: string,
  approve: boolean,
  reason: string,
): Promise<string> {
  if (isDemoMode()) {
    await pause(260);
    return approve ? "approved" : "refused";
  }
  return invoke<string>("host_decide_extension", {
    decisionId,
    approve,
    reason,
  });
}

export async function decideDeadline(
  assignmentId: string,
  action: string,
  hours: number,
  reason: string,
): Promise<void> {
  if (isDemoMode()) {
    await pause(300);
    // MSW-277: the preview applies the move, so the header shows the new time.
    if (action === "extend") {
      demoShiftRoundDeadline(await demoRoundDeadline(), hours * 3600);
    }
    demoResolveAssignment(assignmentId);
    return;
  }
  return invoke<void>("host_decide_deadline", {
    assignmentId,
    action,
    hours,
    reason,
  });
}

/** Extend every deadline that an outage held by the outage length (D-054). */
export async function extendAfterOutage(decisionId: string): Promise<number> {
  if (isDemoMode()) {
    await pause(300);
    return 0;
  }
  return invoke<number>("host_extend_after_outage", { decisionId });
}

/** Post the re-join note after an outage (D-054). */
export async function sendOutageNote(decisionId: string): Promise<boolean> {
  if (isDemoMode()) {
    await pause(300);
    return true;
  }
  return invoke<boolean>("host_send_outage_note", { decisionId });
}

/** Decide one expired offer (MSW-084, MSW-085). */
export async function decideExpiry(decisionId: string, action: string): Promise<void> {
  if (isDemoMode()) {
    await pause(300);
    return;
  }
  return invoke<void>("host_decide_expiry", { decisionId, action });
}

let demoRevealState: RevealPackage | null = null;
// A title the host names in the demo survives a package reload, so the
// untitled review state keeps only the tracks that still have no title.
const demoSavedTitles = new Map<string, string>();

export function resetDemoReveal(): void {
  demoRevealState = null;
  demoSavedTitles.clear();
}

export async function loadRevealPackage(scenario: Scenario): Promise<RevealPackage> {
  if (scenario === "loading") {
    return forceLoading<RevealPackage>();
  }
  if (scenario === "error") {
    forceError();
  }
  if (isDemoMode()) {
    await pause(220);
    if (scenario !== "default" || !demoRevealState) {
      // A published reveal stays published across a reload in the preview.
      if (!demoRevealState?.published) {
        demoRevealState = await demoRevealPackage(scenario);
      }
    }
    if (new URLSearchParams(window.location.search).get("published") === "1" && demoRevealState) {
      demoRevealState.published = true;
      demoRevealState.eventState = "Reveal";
    }
    if (!demoRevealState) {
      throw new Error("The demo reveal fixture is missing.");
    }
    // A review state for the untitled warning: the engine fixture names every
    // track, so blank the first four in the demo only. Apply it on every load
    // so a reload keeps them blank, and restore any title named in this
    // session (MSW-254).
    if (new URLSearchParams(window.location.search).get("titles") === "missing") {
      demoRevealState.album = demoRevealState.album.map((track, index) =>
        index < 4 && !demoSavedTitles.has(track.trackCode) ? { ...track, title: null } : track,
      );
    }
    for (const [trackCode, title] of demoSavedTitles) {
      const track = demoRevealState.album.find((item) => item.trackCode === trackCode);
      if (track) {
        track.title = title;
      }
    }
    return structuredClone(demoRevealState);
  }
  return invoke<RevealPackage>("host_reveal_package");
}

async function demoRevealUpdate(
  update: (packageData: RevealPackage) => void,
): Promise<RevealPackage> {
  if (!demoRevealState) {
    demoRevealState = await demoRevealPackage("default");
  }
  if (!demoRevealState) {
    throw new Error("The demo reveal fixture is missing.");
  }
  update(demoRevealState);
  return structuredClone(demoRevealState);
}

export async function setTrackTitle(trackCode: string, title: string): Promise<RevealPackage> {
  if (isDemoMode()) {
    await pause(200);
    demoSavedTitles.set(trackCode, title.trim());
    return demoRevealUpdate((packageData) => {
      const track = packageData.album.find((item) => item.trackCode === trackCode);
      if (track) {
        track.title = title.trim();
      }
    });
  }
  return invoke<RevealPackage>("host_set_track_title", { trackCode, title });
}

export async function addTrackComment(
  trackCode: string,
  participantId: string,
  kind: string,
  body: string,
): Promise<RevealPackage> {
  if (isDemoMode()) {
    await pause(200);
    return demoRevealUpdate((packageData) => {
      const track = packageData.album.find((item) => item.trackCode === trackCode);
      if (!track) {
        return;
      }
      const known =
        track.seedOwnerId === participantId
          ? track.seedOwnerName
          : (track.credits.find((credit) => credit.participantId === participantId)?.displayName ??
            track.comments.find((comment) => comment.participantId === participantId)?.authorName);
      const authorName =
        participantId === HOST_COMMENT_AUTHOR ? "Host" : (known ?? track.seedOwnerName);
      track.comments.push({
        id: `comment-${trackCode}-${track.comments.length + 1}`,
        participantId,
        authorName,
        kind,
        body: body.trim(),
        createdAt: Math.floor(nowSecs()),
      });
    });
  }
  return invoke<RevealPackage>("host_add_track_comment", {
    trackCode,
    participantId,
    kind,
    body,
  });
}

export async function redactTrackComment(commentId: string): Promise<RevealPackage> {
  if (isDemoMode()) {
    await pause(160);
    return demoRevealUpdate((packageData) => {
      for (const track of packageData.album) {
        track.comments = track.comments.filter((comment) => comment.id !== commentId);
      }
    });
  }
  return invoke<RevealPackage>("host_redact_track_comment", { commentId });
}

export function previewUrl(fileId: string): string {
  if (isDemoMode()) {
    return "";
  }
  return convertFileSrc(fileId, "swap-preview");
}

/** MSW-125/126: what each album download can do now, and why not. */
export async function loadExportReadiness(): Promise<ExportReadiness> {
  if (isDemoMode()) {
    await pause(120);
    const blocked = new URLSearchParams(window.location.search).get("exports") === "blocked";
    return {
      revealZip: null,
      runbook: blocked ? "The schedule is not generated yet." : null,
      keepsakes: blocked ? "The final audio is missing for SCZ7MH." : null,
    };
  }
  return invoke<ExportReadiness>("host_export_readiness");
}

/** MSW-125: the runbook ZIP, written to the path the host chose. */
export async function exportRunbook(path: string): Promise<void> {
  if (isDemoMode()) {
    await pause(240);
    return;
  }
  return invoke<void>("host_export_runbook", { path });
}

/** MSW-126: the keepsake ZIP, with the host-only folder map. */
export async function exportKeepsakes(path: string): Promise<KeepsakeFolder[]> {
  if (isDemoMode()) {
    await pause(240);
    return [
      {
        folder: "track-01",
        userId: "1184276030002",
        displayName: "Noor",
        tracks: ["SCZ7MH"],
      },
      {
        folder: "track-02",
        userId: "1184276030003",
        displayName: "Priya",
        tracks: ["SUENNZ"],
      },
    ];
  }
  return invoke<KeepsakeFolder[]>("host_export_keepsakes", { path });
}

export async function exportRevealZip(path: string): Promise<string> {
  if (isDemoMode()) {
    await pause(260);
    return path;
  }
  return invoke<string>("host_export_reveal_zip", { path });
}

export async function loadFillInReview(trackCode: string, roundNo: number): Promise<FillInReview> {
  if (isDemoMode()) {
    await pause(200);
    if (new URLSearchParams(window.location.search).get("fillinError") === "1") {
      throw new Error("The app did not answer. Your data is safe. Select Retry.");
    }
    if (new URLSearchParams(window.location.search).get("fillinEmpty") === "1") {
      return {
        candidates: [],
        ineligible: [
          {
            participantId: "user-02",
            displayName: "Mira",
            seen: 8,
            cap: 8,
            edits: 6,
            reason: "the person already holds a track",
          },
          {
            participantId: "user-06",
            displayName: "Ash",
            seen: 2,
            cap: 8,
            edits: 1,
            reason: "the person did not submit their own turn in this round",
          },
          {
            participantId: "user-09",
            displayName: "Remy",
            seen: 4,
            cap: 8,
            edits: 2,
            reason: "the person has seen the track",
          },
        ],
        passable: true,
      };
    }
    return {
      candidates: [
        {
          participantId: "user-08",
          displayName: "Tove",
          seen: 2,
          cap: 8,
          tier: "volunteer",
          edits: 1,
        },
        {
          participantId: "user-04",
          displayName: "Jules",
          seen: 3,
          cap: 8,
          tier: "volunteer",
          edits: 3,
        },
      ],
      ineligible: [
        {
          participantId: "user-02",
          displayName: "Mira",
          seen: 8,
          cap: 8,
          edits: 6,
          reason: "the person already holds a track",
        },
        {
          participantId: "user-06",
          displayName: "Ash",
          seen: 2,
          cap: 8,
          edits: 1,
          reason: "the person did not submit their own turn in this round",
        },
      ],
      passable: true,
    };
  }
  return invoke<FillInReview>("host_fill_in_review", {
    trackCode,
    roundNo,
  });
}

/** `dueAt` is UTC seconds. Without it, the app uses the default due time. */
export async function assignFillIn(
  trackCode: string,
  roundNo: number,
  participantId: string,
  dueAt?: number,
): Promise<void> {
  if (isDemoMode()) {
    await pause(220);
    if (new URLSearchParams(window.location.search).get("fillinFail") === "1") {
      throw new Error("The offer could not be sent. The bot is offline.");
    }
    return;
  }
  return invoke<void>("host_assign_fill_in", {
    trackCode,
    roundNo,
    participantId,
    dueAt: dueAt ?? null,
  });
}

/** Accept that the stranded track has no fill-in in this round. */
export async function passFillIn(trackCode: string, roundNo: number): Promise<void> {
  if (isDemoMode()) {
    await pause(180);
    if (new URLSearchParams(window.location.search).get("fillinFail") === "1") {
      throw new Error("The app did not answer. Your data is safe. Select Retry.");
    }
    return;
  }
  return invoke<void>("host_pass_fill_in", { trackCode, roundNo });
}

export type FillInListResult = {
  offeredTo: string | null;
  status: string;
  decisionOpened: boolean;
};

/** The bot offers the track down the ordered list, one person at a time. */
export async function startFillInList(
  trackCode: string,
  roundNo: number,
  participantIds: string[],
): Promise<FillInListResult> {
  if (isDemoMode()) {
    await pause(220);
    return {
      offeredTo: participantIds[0] ?? null,
      status: "active",
      decisionOpened: false,
    };
  }
  return invoke<FillInListResult>("host_start_fill_in_list", {
    trackCode,
    roundNo,
    participantIds,
  });
}

export async function revealEvent(albumLink?: string): Promise<RevealData> {
  if (isDemoMode()) {
    await pause(420);
    if (new URLSearchParams(window.location.search).get("blocked") === "1") {
      // The same package owns the round and the track. Never invent a turn
      // that the album and the sidebar do not show.
      const current = await demoRevealPackage("default");
      return {
        published: false,
        blocked: current?.publishBlockers ?? [],
        tracks: [],
      };
    }
    if (demoRevealState) {
      demoRevealState.published = true;
    }
    demoRevealPublished();
    return {
      published: true,
      blocked: [],
      tracks: demoRevealTracks,
    };
  }
  return invoke<RevealData>("host_reveal", { albumUrl: albumLink ?? null });
}

export async function startEvent(acceptEmptyCells = false): Promise<PlanData> {
  if (isDemoMode()) {
    await pause(360);
    return demoPlan("default");
  }
  return invoke<PlanData>("host_start_event", {
    acceptGaps: acceptEmptyCells,
  });
}

export async function createEvent(draft: EventDraft): Promise<EventSummary> {
  if (isDemoMode()) {
    await pause(420);
    return {
      id: "preview-event",
      name: draft.name,
      mode: draft.mode,
      stage: "Schedule review",
      participants: 0,
      seeded: 0,
      fillIns: 0,
      tracks: 0,
      round: 0,
      rounds: draft.rounds ?? 0,
      exchangeRounds: draft.rounds ?? 0,
      totalRounds: (draft.rounds ?? 0) + 1,
      exchangeCap: draft.rounds ?? null,
      claimCap: draft.rounds ?? 20,
      phase: "setup",
      nextRound: null,
      seedRoundOpen: false,
      seedDeadlineAt: null,
      roundDeadlineAt: null,
      lateSeedCount: 0,
      packId: null,
      hasPack: false,
      rotation: draft.rotation,
      openSchedule: false,
      handoffPolicy: "Strict",
      fillInFlow: draft.fillInFlow,
      fillInWindowHours: draft.fillInWindowHours,
      fillInClaimWindowHours: draft.fillInClaimWindowHours,
      roundWindowHours: draft.roundWindowHours,
      revealEstimateAt: null,
    };
  }
  return invoke<EventSummary>("host_create_event", { draft });
}

/// Save the settings of the current event (MSW-202). Never creates an event.
export async function saveEventSettings(draft: EventDraft): Promise<SetupData> {
  if (isDemoMode()) {
    await pause(360);
    return demoSaveSetup(draft);
  }
  return invoke<SetupData>("host_update_event", { draft });
}

export async function uploadPack(path: string): Promise<PackInfo> {
  if (isDemoMode()) {
    await pause(300);
    return {
      id: "pack-demo",
      filename: path.split(/[\\/]/).pop() ?? "pack.zip",
      sha256: "e3b0c44298fc1c149afbf4c8996fb924",
      size: 12_400_000,
      locked: false,
    };
  }
  return invoke<PackInfo>("host_upload_pack", { path });
}

export async function openSeedRound(
  deadlineAt: number,
  channelId: string | null,
): Promise<EventSummary> {
  if (isDemoMode()) {
    await pause(320);
    demoSetSeedDeadline(deadlineAt);
    return demoEventSummary({ seedRoundOpen: true, seedDeadlineAt: deadlineAt, round: 1 });
  }
  return invoke<EventSummary>("host_open_seed_round", {
    deadlineAt,
    channelId,
  });
}

export async function extendSeedDeadline(deadlineAt: number): Promise<EventSummary> {
  if (isDemoMode()) {
    await pause(220);
    demoSetSeedDeadline(deadlineAt);
    return demoEventSummary({ seedRoundOpen: true, seedDeadlineAt: deadlineAt, round: 1 });
  }
  return invoke<EventSummary>("host_extend_seed_deadline", { deadlineAt });
}

/** D-124: the reopen answer names the draft plan that the engine voided. */
export type ReopenSeedRoundResult = {
  event: EventSummary;
  voidedPlan: number | null;
};

export async function reopenSeedRound(deadlineAt: number): Promise<ReopenSeedRoundResult> {
  if (isDemoMode()) {
    await pause(220);
    demoSetSeedDeadline(deadlineAt);
    return {
      event: demoEventSummary({ seedRoundOpen: true, seedDeadlineAt: deadlineAt, round: 1 }),
      voidedPlan: null,
    };
  }
  return invoke<ReopenSeedRoundResult>("host_reopen_seed_round", { deadlineAt });
}

export async function pendingLateSeeds(): Promise<LateSeed[]> {
  if (isDemoMode()) {
    await pause(180);
    return [];
  }
  return invoke<LateSeed[]>("host_pending_late_seeds");
}

export async function decideLateSeed(
  id: string,
  accept: boolean,
  reason: string,
): Promise<EventSummary> {
  if (isDemoMode()) {
    await pause(240);
    demoDecideLateSeed(id);
    return demoEventSummary({ lateSeedCount: 0 });
  }
  return invoke<EventSummary>("host_decide_late_seed", { id, accept, reason });
}

export async function moveRoundDeadline(
  roundNo: number,
  deadlineAt: number,
  reason: string,
): Promise<EventSummary> {
  if (isDemoMode()) {
    await pause(240);
    demoSetRoundDeadline(deadlineAt);
    return demoEventSummary({ round: roundNo, roundDeadlineAt: deadlineAt });
  }
  return invoke<EventSummary>("host_move_round_deadline", {
    roundNo,
    deadlineAt,
    reason,
  });
}

/** Pause the whole event (MSW-113). */
export async function pauseEvent(): Promise<PauseEvent> {
  if (isDemoMode()) {
    await pause(180);
    const event = (await demoMissionControl(initialScenario())).event!;
    const pausedAt = Math.floor(nowSecs());
    // MSW-277: the preview applies the pause, so the banner and Resume appear.
    demoPause(pausedAt);
    return {
      changed: true,
      reason: null,
      shiftSecs: 0,
      event: {
        ...event,
        stage: "Paused",
        phase: "paused",
        pausedAt,
        pausedSecs: 0,
      },
    };
  }
  return invoke<PauseEvent>("host_pause_event");
}

/** Resume the event (MSW-113). Every open deadline moves by the pause length. */
export async function resumeEvent(): Promise<PauseEvent> {
  if (isDemoMode()) {
    await pause(180);
    const event = (await demoMissionControl(initialScenario())).event!;
    const pausedAt = demoEventState().pausedAt;
    const shiftSecs = pausedAt ? Math.max(0, Math.floor(nowSecs()) - pausedAt) : 0;
    demoResume(shiftSecs);
    return {
      changed: true,
      reason: null,
      shiftSecs,
      event: {
        ...event,
        stage: "Active",
        phase: "exchange-round",
        pausedAt: null,
        pausedSecs: null,
      },
    };
  }
  return invoke<PauseEvent>("host_resume_event");
}

/** Keep one starter pack review mark, or ask for a new seed (MSW-124). */
export async function decideSeedReview(trackCode: string, keep: boolean): Promise<SeedReview[]> {
  if (isDemoMode()) {
    await pause(140);
    const mission = await demoMissionControl(initialScenario());
    return (mission.seedReviews ?? []).filter((review) => review.trackCode !== trackCode);
  }
  return invoke<SeedReview[]>("host_decide_seed_review", { trackCode, keep });
}

/** Post the join message to the announcement channel (MSW-240). */
export async function postJoinMessage(content: string): Promise<boolean> {
  if (isDemoMode()) {
    await pause(200);
    return content.trim().length > 0;
  }
  return invoke<boolean>("host_post_join_message", { content });
}

/** The round deadline the preview currently shows, for a relative move. */
async function demoRoundDeadline(): Promise<number | null> {
  const event = (await demoMissionControl(initialScenario())).event;
  return event?.roundDeadlineAt ?? null;
}

function demoEventSummary(overrides: Partial<EventSummary> = {}): EventSummary {
  return {
    id: "preview-event",
    name: "Monsquaz Swap",
    mode: "Classic",
    stage: "Join phase",
    participants: 12,
    seeded: 9,
    fillIns: 0,
    tracks: 9,
    round: 1,
    rounds: 12,
    exchangeRounds: 11,
    totalRounds: 12,
    exchangeCap: null,
    claimCap: 11,
    phase: "seed-round",
    nextRound: null,
    seedRoundOpen: true,
    seedDeadlineAt: null,
    roundDeadlineAt: null,
    lateSeedCount: 0,
    packId: "pack-demo",
    hasPack: true,
    rotation: "Participants",
    openSchedule: false,
    handoffPolicy: "Strict",
    fillInFlow: "host_appoints",
    fillInWindowHours: 24,
    fillInClaimWindowHours: 6,
    roundWindowHours: 24,
    revealEstimateAt: null,
    ...overrides,
  };
}

// Backups, the restore wizard, and the single-writer guard. The main process
// keeps every folder path; the UI receives display names and opaque ids.

const demoBackupScenarios: readonly BackupScenario[] = [
  "empty",
  "long",
  "foreign",
  "foreign-newer",
  "locked",
  "lost",
  "no-lock",
  "last-failure",
  "error",
  "restore-waiting",
  "restore-blocked",
  "restore-other-bot",
  "restore-others",
  "restore-finished",
];

function demoBackupScenario(): BackupScenario {
  const value = new URLSearchParams(window.location.search).get("backup");
  return demoBackupScenarios.find((scenario) => scenario === value) ?? "default";
}

export async function loadBackupStatus(): Promise<BackupStatus> {
  if (isDemoMode()) {
    const state = new URLSearchParams(window.location.search).get("backup");
    if (state === "loading") {
      return new Promise<BackupStatus>(() => {
        // A deliberate non-resolving promise for the loading review state.
      });
    }
    if (state === "status-error") {
      throw new HostError(
        "The app could not read the backups or check where the bot runs. The app did not change your event data. Choose Retry.",
        "MSW-UI-001",
        "The app did not answer.",
      );
    }
    await pause(120);
    return demoBackupStatus(demoBackupScenario());
  }
  return invoke<BackupStatus>("host_backup_status");
}

export async function chooseBackupFolder(): Promise<BackupStatus> {
  if (isDemoMode()) {
    await pause(200);
    return demoBackupStatus(demoBackupScenario() === "long" ? "long" : "default");
  }
  return invoke<BackupStatus>("host_backup_choose_folder");
}

export async function backupNow(): Promise<BackupStatus> {
  if (isDemoMode()) {
    await pause(300);
    return demoBackupStatus(demoBackupScenario() === "long" ? "long" : "default");
  }
  return invoke<BackupStatus>("host_backup_now");
}

export async function deleteIncompleteBackup(id: string): Promise<BackupStatus> {
  if (isDemoMode()) {
    await pause(200);
    const status = demoBackupStatus(demoBackupScenario());
    return {
      ...status,
      backups: status.backups.filter((item) => item.id !== id),
    };
  }
  return invoke<BackupStatus>("host_backup_delete_incomplete", { id });
}

export async function purgeBackups(confirmation: string): Promise<BackupStatus> {
  if (isDemoMode()) {
    await pause(200);
    if (confirmation.trim() !== "DELETE") {
      throw new HostError("Type DELETE in capital letters to continue.", "MSW-BACKUP-004");
    }
    return { ...demoBackupStatus(), backups: [], lastFailure: null };
  }
  return invoke<BackupStatus>("host_backup_purge", { confirmation });
}

/** Reload the owner's copy when this computer is the older one (MSW-271). */
export async function reloadFromOwner(): Promise<RestoreDone> {
  if (isDemoMode()) {
    await pause(200);
    return { events: [], keptPrevious: false, checkPending: false };
  }
  return invoke<RestoreDone>("host_reload_from_owner");
}

export async function takeOverWriter(confirmation: string): Promise<BackupStatus> {
  if (isDemoMode()) {
    await pause(200);
    if (confirmation.trim() !== "TAKE OVER") {
      throw new HostError("Type TAKE OVER in capital letters to continue.", "MSW-BACKUP-004");
    }
    return {
      ...demoBackupStatus(),
      writer: {
        state: "own",
        heartbeatAt: Math.floor(nowSecs()),
        lostLockAt: null,
      },
    };
  }
  return invoke<BackupStatus>("host_writer_takeover", { confirmation });
}

export async function revealBackupFolder(): Promise<void> {
  if (isDemoMode()) {
    await pause(120);
    return;
  }
  return invoke<void>("host_backup_reveal_folder");
}

export async function openRecoveryFolder(): Promise<void> {
  if (isDemoMode()) {
    await pause(120);
    return;
  }
  return invoke<void>("host_open_recovery_folder");
}

export async function loadRestoreSource(): Promise<RestoreSource> {
  if (isDemoMode()) {
    await pause(120);
    const state = new URLSearchParams(window.location.search).get("restore");
    if (state === "nofolder") {
      return { folderName: null, backups: [] };
    }
    if (state === "folder-error") {
      throw new HostError(
        "The app could not read the restore folder. The app did not change your event data. Choose Retry to read the same folder, or choose another folder.",
        "MSW-BACKUP-001",
        "The folder is not readable.",
      );
    }
    if (state === "empty") {
      return { folderName: "Swap backups", backups: [] };
    }
    if (state === "dense") {
      const status = demoBackupStatus("long");
      return { folderName: status.folderName, backups: status.backups };
    }
    const status = demoBackupStatus();
    return { folderName: status.folderName, backups: status.backups };
  }
  return invoke<RestoreSource>("host_restore_source");
}

export async function chooseRestoreFolder(): Promise<RestoreSource> {
  if (isDemoMode()) {
    await pause(100);
    const status = demoBackupStatus();
    return { folderName: status.folderName, backups: status.backups };
  }
  return invoke<RestoreSource>("host_restore_choose_folder");
}

export async function previewRestore(id: string): Promise<RestorePreview> {
  if (isDemoMode()) {
    // The design gate captures the final state, not the spinner.
    await pause(new URLSearchParams(window.location.search).has("static") ? 0 : 260);
    const state = new URLSearchParams(window.location.search).get("restore");
    if (state === "damaged") {
      throw new HostError(
        "The app cannot use this backup. One file is damaged. The app did not change your event data. Choose another backup, then choose Check backup.",
        "MSW-BACKUP-002",
        "The backup has a file or record that the app cannot read.",
      );
    }
    if (state === "error") {
      throw new HostError(
        "The app could not check this backup. The local service did not answer. The app did not change your event data. Choose Check backup.",
        "MSW-UI-001",
        "The local service did not answer.",
      );
    }
    const backup = demoBackupStatus().backups.find((item: BackupItem) => item.id === id);
    const staleness = new URLSearchParams(window.location.search).get("staleness");
    return {
      id,
      kind: backup?.kind ?? "daily",
      createdAt: backup?.createdAt ?? 0,
      appVersion:
        new URLSearchParams(window.location.search).get("appVersion") ?? packageInfo.version,
      files: 31,
      events: backup?.events ?? [],
      staleness:
        staleness === "none" || state === "none"
          ? "none"
          : state === "same"
            ? "same"
            : state === "newer"
              ? "newer"
              : "older",
      loss: {
        entries: [
          {
            eventId: "demo-event",
            kind: "extension",
            action: "Extension approved",
            at: Date.now() / 1000 - 3 * 3600,
            trackCode: "S7F3A",
            participantId: "demo-user-1",
            participantName: "Alex",
            subject: "Extension",
          },
          {
            eventId: "demo-event",
            kind: "skip",
            action: "Participant skipped",
            at: Date.now() / 1000 - 2 * 3600,
            trackCode: "SZH9NU",
            participantId: "demo-user-2",
            participantName: "Bea",
            subject: "SZH9NU",
          },
          {
            eventId: "demo-event",
            kind: "title",
            action: "Track title set",
            at: Date.now() / 1000 - 90 * 60,
            trackCode: "S7QJLL",
            participantId: "demo-user-3",
            participantName: "Cai",
            subject: "S7QJLL",
          },
          {
            eventId: "demo-event",
            kind: "reassignment",
            action: "Schedule edited",
            at: Date.now() / 1000 - 30 * 60,
            trackCode: "S4WMPA",
            participantId: "demo-user-4",
            participantName: "Dana",
            subject: "Schedule",
          },
        ],
        tracks: ["S7F3A", "SZH9NU", "S7QJLL", "S4WMPA"],
        people: [
          { userId: "demo-user-1", displayName: "Alex" },
          { userId: "demo-user-2", displayName: "Bea" },
          { userId: "demo-user-3", displayName: "Cai" },
          { userId: "demo-user-4", displayName: "Dana" },
        ],
      },
    };
  }
  return invoke<RestorePreview>("host_restore_preview", { id });
}

export async function restoreBackup(id: string, confirmation: string): Promise<RestoreDone> {
  if (isDemoMode()) {
    await pause(new URLSearchParams(window.location.search).has("static") ? 0 : 400);
    if (confirmation.trim() !== "RESTORE") {
      throw new HostError("Type RESTORE in capital letters to continue.", "MSW-BACKUP-004");
    }
    const state = new URLSearchParams(window.location.search).get("restore");
    if (state === "busy") {
      return new Promise<RestoreDone>(() => {
        // A deliberate non-resolving promise for the busy review state.
      });
    }
    if (state === "failed") {
      throw new HostError(
        "The app could not restore the backup. The bot is off. The app did not change your event data. Check that the drive is connected and has free space, and that the folder is writable. Then choose Check backup.",
        "MSW-BACKUP-003",
        "No space left on the drive.",
      );
    }
    if (state === "applied") {
      throw new HostError(
        "The restore applied the backup, but the app could not write the audit entry. The event data now matches the backup. The bot is off. Choose Reconnect bot.",
        "MSW-BACKUP-006",
        "The audit log is not writable.",
      );
    }
    const preview = await previewRestore(id);
    const staleness = new URLSearchParams(window.location.search).get("staleness");
    return {
      events: preview.events,
      keptPrevious: state !== "none" && staleness !== "none",
      checkPending: preview.events.some(
        (event) => event.state !== "reveal" && event.state !== "archived",
      ),
    };
  }
  return invoke<RestoreDone>("host_restore", { id, confirmation });
}

/** Pick the version that stays current for one rebuilt track (MSW-272). */
export async function chooseRestoreVersion(
  trackCode: string,
  choice: "rebuilt" | "backup",
): Promise<BackupStatus> {
  if (isDemoMode()) {
    await pause(200);
    const status = demoBackupStatus("restore-finished");
    if (status.restoreCheck) {
      status.restoreCheck.reconciliation = status.restoreCheck.reconciliation.map((delta) =>
        delta.trackCode === trackCode ? { ...delta, choice } : delta,
      );
    }
    return status;
  }
  return invoke<BackupStatus>("host_restore_choose_version", {
    trackCode,
    choice,
  });
}

/** "Send to the others" after a restore check that stopped (D-090). */
export async function sendToOthers(): Promise<BackupStatus> {
  if (isDemoMode()) {
    await pause(400);
    return demoBackupStatus("restore-others");
  }
  return invoke<BackupStatus>("host_restore_send_to_others");
}
