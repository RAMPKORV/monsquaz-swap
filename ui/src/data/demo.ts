// Demo data loader.
//
// The demo build shows the exact JSON that the host receives from the real
// engine. `scripts/ui-fixtures.sh` runs the engine with a fixed secret and a
// fake clock and writes one fixture per event phase into ./fixtures. This
// module only picks a fixture for the `state` query param and adds the few
// overlays that the engine cannot produce, such as gateway trouble.

import type {
  AddPersonCheck,
  AuditEntry,
  AuditPage,
  BackupStatus,
  BlockEntry,
  BlockList,
  BlockRequest,
  EventDraft,
  BotPreview,
  ChannelOption,
  MemberOption,
  GuildOption,
  HandoverRow,
  HandoverSheet,
  HostSettings,
  MissionControl,
  NudgeResult,
  PeopleData,
  PersonRow,
  PlanData,
  RevealPackage,
  Scenario,
  SetupData,
} from "../types";
import { formatInstant, nowSecs, setNow } from "../format";
import { applyDemoEventState, demoIsRevealed } from "./demoStore";

export type Fixture = {
  state: string;
  note: string;
  now: number;
  views: {
    mission: MissionControl;
    setup: SetupData;
    people: PeopleData;
    plan: PlanData;
    reveal: RevealPackage | null;
    audit: AuditPage;
    settings: Omit<HostSettings, "gateway" | "keychainError">;
  };
};

const fixtures = import.meta.glob<Fixture>("./fixtures/*.json", {
  import: "default",
});

/** Which engine phase each review scenario shows. */
const scenarioFixture: Record<Scenario, string> = {
  default: "active",
  empty: "first-run",
  loading: "active",
  error: "active",
  long: "long",
  dense: "dense",
  offline: "active",
  reconnecting: "active",
  "not-started": "schedule-review",
  "lock-ready": "lock-ready",
  "extension-ready": "active",
  "round-ready": "round-ready",
  "reveal-ready": "reveal-ready",
  untitled: "reveal-untitled",
  "join-phase": "join-phase",
  "join-late": "join-late",
  "join-open": "join-phase",
  "join-empty": "join-empty",
  "join-seeded": "join-seeded",
  "join-closed": "join-closed",
  "join-offline": "join-offline",
  "fill-in-assigned": "fill-in-assigned",
  "seed-setup": "draft",
  infeasible: "infeasible",
  flexible: "flexible",
  queue: "queue",
  "queue-invalid": "queue",
  expiry: "expiry",
  outage: "outage",
  stranded: "active",
  "stranded-round": "stranded-round",
  quiet: "active-quiet",
  published: "published",
  leave: "active",
};

export function fixtureName(scenario: Scenario): string {
  return scenarioFixture[scenario] ?? "active";
}

const cache = new Map<string, Fixture>();

export async function loadFixture(scenario: Scenario): Promise<Fixture> {
  const name = fixtureName(scenario);
  let fixture = cache.get(name);
  if (!fixture) {
    const load = fixtures[`./fixtures/${name}.json`];
    if (!load) {
      throw new Error(`The demo fixture ${name} is missing.`);
    }
    fixture = await load();
    cache.set(name, fixture);
  }
  setNow(fixture.now);
  return structuredClone(fixture);
}

export async function demoMissionControl(scenario: Scenario): Promise<MissionControl> {
  const mission = (await loadFixture(scenario)).views.mission;
  const query = new URLSearchParams(window.location.search);
  const flow = query.get("fillinFlow");
  if (
    mission.event &&
    (flow === "host_appoints" || flow === "auto_chain" || flow === "host_list")
  ) {
    mission.event.fillInFlow = flow;
  }
  // D-117: pack or no pack. `packType=None` shows an event with no pack; any
  // other value shows one with a pack.
  const packType = query.get("packType");
  if (mission.event && packType) {
    mission.event.hasPack = packType !== "None";
  }
  // Review-only state: a stored seed deadline that has already passed.
  if (query.get("seedPast") === "1" && mission.event) {
    mission.event.seedRoundOpen = false;
    mission.event.seedDeadlineAt = Math.floor(nowSecs()) - 86_400;
  }
  if (scenario === "empty") {
    mission.bot = {
      status: "Not configured",
      label: "No bot connected",
      detail: "Connect a bot key to send offers and collect files.",
      lastSeen: null,
    };
  }
  // The readiness states keep the event empty but connect the bot.
  const readiness = query.get("readiness");
  if (readiness === "channels" || readiness === "ready") {
    mission.bot = {
      status: "Online",
      label: "Monsquaz Bot",
      detail: "Connected to Discord. Offers and receipts can leave the outbox.",
      lastSeen: mission.bot.lastSeen,
    };
  }
  if (readiness === "blocked") {
    // The setup step asks for a bot key. The snapshot must not claim one.
    mission.bot = {
      status: "Not configured",
      label: "No bot connected",
      detail: "Connect a bot key to send offers and collect files.",
      lastSeen: null,
    };
  }
  if (scenario === "offline") {
    mission.bot = {
      status: "Offline",
      label: mission.bot.label,
      detail: "Discord rejected the bot key. The bot cannot send now. Its messages stay queued.",
      lastSeen: null,
    };
  }
  if (scenario === "reconnecting") {
    mission.bot = {
      status: "Reconnecting",
      label: mission.bot.label,
      detail: "Discord is not answering. Attempt 3.",
      lastSeen: null,
    };
  }
  // Review-only state: a paused event, with the pause length on the banner.
  if (query.get("paused") === "1" && mission.event) {
    mission.event.stage = "Paused";
    mission.event.phase = "paused";
    const now = Math.floor(nowSecs());
    const pausedAt = now - 2 * 3600 - 15 * 60;
    mission.event.pausedAt = pausedAt;
    mission.event.pausedSecs = now - pausedAt;
    // The pause holds the clock, so no decision can become due inside the
    // window. A fixture deadline that landed there was never reached.
    mission.decisions = mission.decisions.filter(
      (decision) => decision.dueAt == null || decision.dueAt < pausedAt || decision.dueAt > now,
    );
  }
  // D-126: the stopped queue keeps its open turns and names the title
  // deadline. `queuePaused=1` stops a paused queue.
  if (query.get("queueStopped") === "1" && mission.queueOverview && mission.event) {
    const paused = query.get("queuePaused") === "1";
    const now = Math.floor(nowSecs());
    mission.event.stage = paused ? "Paused" : "Active";
    mission.event.phase = paused ? "paused" : "exchange-round";
    if (paused) {
      mission.event.pausedAt = now - 3_600;
      mission.event.pausedSecs = 3_600;
    }
    mission.queueOverview.stopped = true;
    mission.queueOverview.done = false;
    mission.queueOverview.openTurns = Math.min(2, mission.queueOverview.tracksOut ?? 2);
    mission.queueOverview.tracksOut = mission.queueOverview.openTurns;
    mission.queueOverview.titlesDueAt = now + 24 * 3600;
    mission.nextAction = null;
  }
  // D-126: the title window has ended, so the host may publish.
  if (query.get("titleWindow") === "passed" && mission.queueOverview && mission.event) {
    const now = Math.floor(nowSecs());
    mission.queueOverview.stopped = true;
    mission.queueOverview.done = true;
    mission.queueOverview.openTurns = 0;
    mission.queueOverview.titlesDueAt = now - 3_600;
    mission.queueOverview.titlesPassed = true;
    mission.nextAction = null;
  }
  if (query.get("openSchedule") === "1" && mission.event) {
    mission.event.openSchedule = true;
  }
  // R10: a queue that has not sent its first batch. The shared Stop dialog
  // must open nothing from a link.
  if (query.get("queueBeforeStart") === "1" && mission.queueOverview && mission.event) {
    const now = Math.floor(nowSecs());
    mission.event.stage = "Schedule review";
    mission.event.phase = "seed-complete";
    mission.event.seedRoundOpen = false;
    mission.queueOverview.nextWave = 1;
    mission.queueOverview.nextReleaseAt = now + 3_600;
    mission.queueOverview.done = false;
    mission.queueOverview.stopped = false;
  }
  // Review-only state: seeds that differ from the starter pack (MSW-124).
  if (query.get("packReview") === "1" && mission.event) {
    const started = mission.event.stage === "Active" || mission.event.stage === "Paused";
    const blocked = mission.event.seedRoundOpen
      ? null
      : started
        ? mission.event.mode === "Queue"
          ? "The queue has started. Keep the seed, or remove them from the swap."
          : "The schedule has started. Keep the seed, or remove them from the swap."
        : mission.event.mode === "Queue"
          ? "Joining is closed. Reopen joining before you ask for a new seed."
          : "Round 1 is closed. Reopen Round 1 before you ask for a new seed.";
    mission.seedReviews = [
      {
        trackCode: "SP6SB8",
        displayName: "Hana",
        reasons: [
          "It adds the instrument Fast Tracker.",
          "It adds 3 samples that the pack does not have.",
        ],
        fix: "Ask for a file that uses only the pack, or keep it.",
        flaggedAt: Math.floor(nowSecs()) - 3 * 3600,
        resendBlockedReason: blocked,
      },
      {
        trackCode: "SV76T6",
        displayName: "Tove",
        reasons: ["It changes the level of the hi-hat sample."],
        fix: "Ask for the unedited sample, or keep it.",
        flaggedAt: Math.floor(nowSecs()) - 40 * 60,
        resendBlockedReason: blocked,
      },
    ];
  }
  // Review-only state: a hole that a person who left carries (MSW-259).
  if (query.get("leftHole") === "1" && mission.event) {
    mission.holes = [
      {
        roundNo: mission.event.round,
        trackCode: "SP6SB8",
        participantId: "u-left",
        displayName: "Kwame",
        reason: "the person left",
      },
    ];
  }
  // Review-only state for MSW-201: show the missed deadline card first.
  if (new URLSearchParams(window.location.search).get("addFile") === "card") {
    // Review-only state for MSW-201: show the missed deadline card first.
    const index = mission.decisions.findIndex((decision) => decision.kind === "Deadline");
    if (index > 0) {
      mission.decisions.unshift(mission.decisions.splice(index, 1)[0]!);
    }
  }
  // D-125: an older fixture has no tracksOut. The stop confirmation still
  // names the tracks the queue shows.
  if (mission.queueOverview && mission.queueOverview.tracksOut === undefined) {
    mission.queueOverview.tracksOut = mission.queueOverview.done ? 0 : mission.queueOverview.tracks;
  }
  // MSW-277: the state the preview applied to the last host action comes last,
  // so a screenshot query can never mask it.
  return applyDemoEventState(mission);
}

export async function demoSettings(scenario: Scenario): Promise<HostSettings> {
  const fixture = await loadFixture(scenario);
  // The gateway comes from the same snapshot the mission card reads, so the
  // pill and the card cannot disagree (MSW-236).
  const health = fixture.views.mission.bot;
  const settings: HostSettings = {
    ...fixture.views.settings,
    gateway: {
      state:
        health.status === "Reconnecting"
          ? "reconnecting"
          : health.status === "Connecting"
            ? "starting"
            : health.status === "Offline"
              ? "failed"
              : "online",
      attempt: health.status === "Online" ? 0 : 3,
      lastError: health.status === "Online" ? null : health.detail,
      connectedAt: health.status === "Online" ? fixture.now - 14 : null,
      handlerErrors: 0,
    },
  };
  // The readiness screenshots and tests choose how much of Discord is set up.
  const readiness = new URLSearchParams(window.location.search).get("readiness");
  if (readiness === "ready") {
    return settings;
  }
  if (readiness === "blocked" || readiness === "channels") {
    return {
      ...settings,
      gateway: readiness === "blocked" ? undefined : settings.gateway,
      botConfigured: readiness === "channels",
      botIdentity: readiness === "channels" ? settings.botIdentity : "",
      botOwnerId: readiness === "channels" ? settings.botOwnerId : "",
      botOwnerName: readiness === "channels" ? settings.botOwnerName : "",
      tokenStorage: readiness === "channels" ? settings.tokenStorage : "none",
      guildId: "",
      guildName: "",
      announcementChannelId: "",
      announcementChannelName: "",
      revealChannelId: "",
      revealChannelName: "",
      hostChannelId: "",
      hostChannelName: "",
    };
  }
  if (scenario === "empty") {
    return {
      ...settings,
      gateway: undefined,
      botConfigured: false,
      botIdentity: "",
      botOwnerId: "",
      botOwnerName: "",
      tokenStorage: "none",
      guildId: "",
      guildName: "",
      announcementChannelId: "",
      announcementChannelName: "",
      revealChannelId: "",
      revealChannelName: "",
      hostChannelId: "",
      hostChannelName: "",
    };
  }
  if (scenario === "offline" || scenario === "reconnecting") {
    settings.gateway = {
      state: scenario === "offline" ? "failed" : "reconnecting",
      attempt: 3,
      lastError:
        scenario === "offline" ? "Discord rejected the bot key" : "Discord is not answering",
      connectedAt: null,
      handlerErrors: 0,
    };
  }
  return settings;
}

export async function demoSetup(scenario: Scenario): Promise<SetupData> {
  const setup = (await loadFixture(scenario)).views.setup;
  const params = new URLSearchParams(window.location.search);
  if (scenario === "queue-invalid" || params.get("queueInvalid") === "1") {
    setup.draft.claimReminderHours = setup.draft.claimWindowHours;
  }
  const query = new URLSearchParams(window.location.search);
  const packType = query.get("packType");
  if (packType && setup.event) {
    setup.event.hasPack = packType !== "None";
  }
  if (query.get("pack") === "uploaded" && setup.event) {
    setup.event.packId = "pack-demo";
  }
  // Review-only overlay: show the queue form on an event under edit. No
  // engine fixture keeps a queue event before the roster lock.
  if (params.get("mode") === "Queue") {
    setup.draft.mode = "Queue";
  }
  const visibility = params.get("visibility");
  if (visibility === "Open" || visibility === "Hidden") {
    setup.draft.scheduleVisibility = visibility;
  }
  // The engine sends the exchange rounds that a plan or an open round needs.
  setup.minExchangeRounds = Math.max(
    setup.minExchangeRounds ?? 0,
    setup.event?.exchangeRounds ?? 0,
  );
  if (params.get("setupProblem") === "1") {
    // A saved draft below the plan: the field and Continue carry the refusal.
    setup.minExchangeRounds = 6;
    setup.draft.rounds = 4;
  }
  if (params.get("roundLengthLocked") === "1") {
    // Review-only overlay: every round is open, so the length is read-only
    // (MSW-114). The engine fixture always keeps one round to change.
    setup.editable = setup.editable.filter((key) => key !== "round_length");
    setup.roundLengthFromRound = null;
    setup.roundLengthLockedReason = "Every round is open or closed, so the round length stays.";
  }
  return setup;
}

/// Preview save. The demo keeps the page fixture and shows the new values.
export async function demoSaveSetup(draft: EventDraft): Promise<SetupData> {
  const state = new URLSearchParams(window.location.search).get("state");
  const setup = (await loadFixture((state ?? "default") as Scenario)).views.setup;
  setup.draft = draft;
  return setup;
}

export async function demoPeople(scenario: Scenario): Promise<PeopleData> {
  const fixture = await loadFixture(scenario);
  const people = fixture.views.people;
  const peopleQuery = new URLSearchParams(window.location.search);
  if (peopleQuery.get("openSchedule") === "1" && people.event) {
    people.event.openSchedule = true;
  }
  // D-126: while paused, a due time waits. The page must not read the raw
  // deadline as expired.
  if (peopleQuery.get("paused") === "1" && people.event) {
    const now = Math.floor(nowSecs());
    people.event.stage = "Paused";
    people.event.phase = "paused";
    people.event.pausedAt = now - 2 * 3600;
    people.event.pausedSecs = 2 * 3600;
  }
  // R14: the preview's Participants page follows a publish in this session,
  // so Leave, Remove, Link, and Add file close as the real engine does.
  if (demoIsRevealed() && people.event) {
    people.event.stage = "Reveal";
    people.event.phase = "revealed";
    people.event.seedRoundOpen = false;
  }
  if (scenario === "leave" && people.rows[0]) {
    // Review-only state. The engine fixture has no leaver; the command path
    // and the dialog are shared with the production build.
    people.rows[0] = {
      ...people.rows[0],
      status: "Left",
      restorePending: false,
    };
  }
  if (new URLSearchParams(window.location.search).get("turn") === "holding") {
    // Review-only state for MSW-201: the first person holds a turn, so the
    // add-file action is live.
    if (people.rows[0]) {
      people.rows[0] = {
        ...people.rows[0],
        holding: {
          trackCode: "SCZ7MH",
          roundNo: 3,
          state: "Overdue",
          dueAt: fixture.now - 3_600,
          lateAddedByHost: false,
        },
        submitted: null,
        nudge: { allowed: true, reason: null, lastAt: null },
      };
    }
  }
  if (new URLSearchParams(window.location.search).get("turn") === "none") {
    // Review-only state for MSW-201: a person with no held turn.
    if (people.rows[0]) {
      people.rows[0] = {
        ...people.rows[0],
        holding: null,
        submitted: null,
        late: false,
      };
    }
  }
  if (new URLSearchParams(window.location.search).get("risk") === "1") {
    // Review-only state: two people did not get the join DM, so the delivery
    // banner shows a real count and the filter has more than one row.
    for (const index of [0, 1]) {
      if (people.rows[index]) {
        people.rows[index] = { ...people.rows[index], deliveryRisk: true };
      }
    }
  }
  for (const row of people.rows) {
    const lastAt = nudgedThisSession.get(row.id);
    if (lastAt !== undefined && row.nudge) {
      row.nudge = {
        allowed: false,
        reason: "You nudged this turn recently. One nudge for each turn.",
        lastAt,
      };
    }
  }
  if (new URLSearchParams(window.location.search).get("linked") === "1") {
    // Review-only state for MSW-116: the first person shares a second account.
    const other = people.rows[1];
    if (people.rows[0] && other) {
      people.rows[0] = {
        ...people.rows[0],
        linkedName: other.displayName,
      };
    }
  }
  if (new URLSearchParams(window.location.search).get("nudged") === "1") {
    // Review-only state for MSW-246: every open turn was nudged just now.
    people.rows = people.rows.map((row) =>
      row.nudge?.allowed
        ? {
            ...row,
            nudge: {
              allowed: false,
              reason: "You nudged this turn recently. One nudge for each turn.",
              lastAt: fixture.now - 600,
            },
          }
        : row,
    );
  }
  if (scenario === "expiry") {
    // Review-only state. The engine fixture is not run through expiry yet.
    people.rows[0] = {
      ...people.rows[0],
      status: "Paused",
    };
    // The overlay edits the rows, so it owns the matching totals. D-117: an
    // expired offer is not a status, so nine people wait and one is paused.
    people.counts = {
      active: 10,
      ready: 9,
      paused: 1,
      late: 0,
      editing: 0,
      gone: 0,
      fillIns: 0,
    };
  }
  await applyDemoBlocks(people);
  return people;
}

/**
 * MSW-246: nudges sent in this session. The demo store is the equivalent of the
 * server's rate window, so a reload shows the same state the server would; a
 * row-local flag would drift as soon as anything refetched.
 */
const nudgedThisSession = new Map<string, number>();

/** MSW-246: preview one nudge. The row keeps the result for the session. */
export async function demoNudge(userId: string): Promise<NudgeResult> {
  const scenario = (new URLSearchParams(window.location.search).get("state") ??
    "default") as Scenario;
  const people = await demoPeople(scenario);
  const row = people.rows.find((person) => person.id === userId);
  if (!row?.nudge?.allowed) {
    return {
      sent: false,
      reason: row?.nudge?.reason ?? "No turn is due now.",
      lastAt: row?.nudge?.lastAt ?? null,
    };
  }
  const lastAt = nowSecs();
  nudgedThisSession.set(userId, lastAt);
  return { sent: true, reason: null, lastAt };
}

/** MSW-246: the count on the bulk nudge button. */
export async function demoNudgeNeeding(): Promise<number> {
  const scenario = (new URLSearchParams(window.location.search).get("state") ??
    "default") as Scenario;
  const people = await demoPeople(scenario);
  return people.rows.filter((row) => row.nudge?.allowed).length;
}

/** MSW-246: the plan re-check for the add-person dialog. */
export async function demoCheckAddPerson(
  _userId: string,
  displayName: string,
): Promise<AddPersonCheck> {
  const scenario = (new URLSearchParams(window.location.search).get("state") ??
    "default") as Scenario;
  const people = await demoPeople(scenario);
  const event = people.event;
  const start =
    event && (event.stage === "Active" || event.stage === "Paused")
      ? Math.max(2, (event.round ?? 0) + 1)
      : 2;
  const fillIn = event?.stage !== "Schedule review";
  const override = new URLSearchParams(window.location.search).get("addPerson");
  if (override === "ok") {
    return {
      allowed: true,
      name: displayName,
      startRound: start,
      fillIn,
      reason: null,
    };
  }
  if (override === "refused" || (!fillIn && event?.handoffPolicy === "Strict")) {
    return {
      allowed: false,
      name: displayName,
      startRound: start,
      fillIn,
      reason: `A strict plan gives every person one track in every round. ${displayName} has no track, so the plan cannot include ${displayName}. Use flexible participation.`,
    };
  }
  return {
    allowed: true,
    name: displayName,
    startRound: start,
    fillIn,
    reason: null,
  };
}

/** The row of a removed person: no turn, no nudge. */
function removedRow(row: PersonRow): PersonRow {
  return {
    ...row,
    status: "Removed",
    holding: null,
    late: false,
    nudge: {
      allowed: false,
      reason: "This person left the event.",
      lastAt: null,
    },
  };
}

/** MSW-116: the host removes a person. The demo row says Removed. */
export async function demoRemoveParticipant(userId: string): Promise<PeopleData> {
  const scenario = (new URLSearchParams(window.location.search).get("state") ??
    "default") as Scenario;
  const people = await demoPeople(scenario);
  people.rows = people.rows.map((row) => (row.id === userId ? removedRow(row) : row));
  return people;
}

/** D-127: the host restores a removed person in the demo. */
export async function demoRestoreRemoved(userId: string): Promise<PeopleData> {
  const scenario = (new URLSearchParams(window.location.search).get("state") ??
    "default") as Scenario;
  const people = await demoPeople(scenario);
  people.rows = people.rows.map((row) =>
    row.id === userId && !row.blocked ? { ...row, status: "Ready" } : row,
  );
  return people;
}

/**
 * D-110: the demo block lists and the people that a ban removed, for this
 * session. `blocks=1` starts with one block for every event and one ban in
 * this event, so the Settings card and the blocked row have real data.
 */
let demoBlocks: BlockEntry[] | null = null;
const demoBanned = new Set<string>();

function demoScenario(): Scenario {
  return (new URLSearchParams(window.location.search).get("state") ?? "default") as Scenario;
}

async function demoBlockState(): Promise<BlockEntry[]> {
  if (demoBlocks) {
    return demoBlocks;
  }
  const fixture = await loadFixture(demoScenario());
  demoBlocks = [];
  if (new URLSearchParams(window.location.search).get("blocks") === "1") {
    const people = fixture.views.people;
    const row = people.rows[0];
    if (row && people.event) {
      demoBlocks.push({
        userId: row.id,
        displayName: row.displayName,
        eventId: people.event.id,
        eventName: people.event.name,
        note: "",
        createdAt: fixture.now - 2 * 86_400,
      });
      demoBanned.add(row.id);
    }
    demoBlocks.push({
      userId: "391204857720193024",
      displayName: "nightjar",
      eventId: null,
      eventName: null,
      note: "Posted other people's tracks in the spring swap.",
      createdAt: fixture.now - 40 * 86_400,
    });
  }
  return demoBlocks;
}

/** The demo marks banned rows Removed and blocked rows blocked. */
async function applyDemoBlocks(people: PeopleData): Promise<void> {
  const blocks = await demoBlockState();
  const eventId = people.event?.id ?? null;
  people.rows = people.rows.map((row) => {
    const blocked = blocks.some(
      (block) => block.userId === row.id && (block.eventId === null || block.eventId === eventId),
    );
    const next = demoBanned.has(row.id) ? removedRow(row) : row;
    return { ...next, blocked };
  });
}

/** The account that the backend reads from a paste (D-110). */
function demoAccount(text: string): string | null {
  const value = text.trim();
  if (demoMembers.some((member) => member.id === value)) {
    // The demo member ids are short. The real list holds real snowflakes.
    return value;
  }
  const match =
    /^<@!?(\d+)>$/.exec(value) ??
    /^(?:https:\/\/(?:discord|discordapp)\.com|discord\.com)\/users\/(\d+)\/?(?:\?.*)?$/.exec(
      value,
    ) ??
    /^(\d+)$/.exec(value);
  const digits = match?.[1] ?? "";
  return /^[1-9]\d{16,19}$/.test(digits) ? digits : null;
}

export async function demoListBlocks(): Promise<BlockList> {
  return { entries: [...(await demoBlockState())] };
}

export async function demoBlockPerson(request: BlockRequest): Promise<BlockList> {
  const userId = demoAccount(request.account);
  if (!userId) {
    throw new Error(
      "Paste a Discord user ID, a mention, or a profile link. An ID has 17 to 20 digits.",
    );
  }
  const blocks = await demoBlockState();
  const people = await demoPeople(demoScenario());
  if (!request.everyEvent && !people.event) {
    throw new Error("There is no event yet. Block the person for every event.");
  }
  const row = people.rows.find((entry) => entry.id === userId);
  const eventId = request.everyEvent ? null : (people.event?.id ?? null);
  const entry: BlockEntry = {
    userId,
    displayName: row?.displayName ?? (request.displayName.trim() || userId),
    eventId,
    eventName: eventId ? (people.event?.name ?? null) : null,
    note: request.note.trim(),
    createdAt: nowSecs(),
  };
  demoBlocks = [
    entry,
    ...blocks.filter((block) => !(block.userId === userId && block.eventId === eventId)),
  ];
  if (row && row.status !== "Left" && row.status !== "Removed") {
    demoBanned.add(userId);
  }
  return { entries: [...demoBlocks] };
}

export async function demoUnblockPerson(
  userId: string,
  eventId: string | null,
): Promise<BlockList> {
  const blocks = await demoBlockState();
  demoBlocks = blocks.filter((block) => !(block.userId === userId && block.eventId === eventId));
  return { entries: [...demoBlocks] };
}

/** Tests start each case with empty block lists. */
export function resetDemoBlocks(): void {
  demoBlocks = null;
  demoBanned.clear();
}

/** MSW-116: the demo link names the other account on both rows. */
export async function demoLinkAccounts(
  participantId: string,
  linkedId: string,
): Promise<PeopleData> {
  const scenario = (new URLSearchParams(window.location.search).get("state") ??
    "default") as Scenario;
  const people = await demoPeople(scenario);
  const first = people.rows.find((row) => row.id === participantId);
  const second = people.rows.find((row) => row.id === linkedId);
  if (first && second) {
    first.linkedName = second.displayName;
    second.linkedName = first.displayName;
  }
  return people;
}

/** MSW-116: the demo unlink clears the name on both rows. */
export async function demoUnlinkAccounts(userId: string): Promise<PeopleData> {
  const scenario = (new URLSearchParams(window.location.search).get("state") ??
    "default") as Scenario;
  const people = await demoPeople(scenario);
  for (const row of people.rows) {
    if (row.id === userId) {
      row.linkedName = null;
    }
  }
  return people;
}

/** MSW-246: the new person joins the roster for the rounds ahead. */
export async function demoAddPerson(userId: string, displayName: string): Promise<PeopleData> {
  const scenario = (new URLSearchParams(window.location.search).get("state") ??
    "default") as Scenario;
  const people = await demoPeople(scenario);
  const fillIn = people.event?.stage !== "Schedule review";
  people.rows.push({
    id: userId,
    displayName,
    role: fillIn ? "Fill-in" : "Participant",
    status: "Ready",
    seedTrack: null,
    timezone: "Europe/Stockholm",
    maxHandoffs: 20,
    handoffsUsed: 0,
    joinedAt: nowSecs(),
    deliveryRisk: false,
    away: [],
    expiryCount: 0,
    late: false,
    holding: null,
    nudge: { allowed: false, reason: "No turn is due now.", lastAt: null },
  });
  return people;
}

/** The demo sheet mirrors the plan matrix and the seed owners. */
export async function demoHandover(scenario: Scenario): Promise<HandoverSheet> {
  const fixture = await loadFixture(scenario);
  const plan = fixture.views.plan;
  const event = plan.event;
  const hash = "9f2c4e7a1b3d5f608192a3b4c5d6e7f8091a2b3c4d5e6f708192a3b4c5d6e7f8";
  const rows: HandoverRow[] = plan.seedOwners.map((owner) => ({
    round: 1,
    trackCode: owner.trackCode,
    title: null,
    holder: owner.ownerName,
    plannedHolder: owner.ownerName,
    status: "submitted",
    fillIn: false,
    deadlineAt: event?.seedDeadlineAt ?? null,
    fileSha256: hash,
    versionCount: 1,
  }));
  for (const track of plan.matrix) {
    for (const cell of track.cells) {
      const state = cell.assignmentState;
      const status: HandoverRow["status"] =
        state === "submitted"
          ? "submitted"
          : state === "claimed" || state === "overdue"
            ? "claimed"
            : state === "offered"
              ? "offered"
              : state?.startsWith("skipped") || state === "offer expired"
                ? "skipped"
                : cell.participantName
                  ? "planned"
                  : "gap";
      rows.push({
        round: cell.round + 2,
        trackCode: cell.trackCode,
        title: null,
        holder: status === "gap" ? null : cell.participantName,
        plannedHolder: cell.participantName || null,
        status,
        fillIn: false,
        deadlineAt: event?.roundDeadlineAt ?? null,
        fileSha256: status === "submitted" ? hash : null,
        versionCount: status === "submitted" ? 2 : 0,
      });
    }
  }
  return {
    header: {
      eventName: event?.name ?? "Demo swap",
      mode: event?.mode ?? "Rounds",
      scheduleVersion: plan.version,
      exportedAt: fixture.now,
      rounds: plan.totalRounds,
      tracks: plan.tracks,
      plannedCells: plan.matrix.reduce(
        (sum, track) => sum + track.cells.filter((cell) => cell.participantName).length,
        0,
      ),
      gaps: plan.gaps,
      fillIns: rows.filter((row) => row.fillIn).length,
      rows: rows.length,
    },
    rows,
  };
}

/**
 * MSW-277: a preview build has no save dialog and no writer, so it hands the
 * sheet to the browser's own download. The real host writes the same rows from
 * the database; this mirror keeps the preview honest.
 */
export function demoHandoverFile(sheet: HandoverSheet, format: "csv" | "html"): string {
  const cell = (value: string | number | null) => (value === null ? "" : String(value));
  const time = (at: number | null) => (at === null ? "" : formatInstant(at));
  const queue = sheet.header.mode === "Queue";
  // D-124: a queue sheet names Step N rows and labels the seed row.
  const turn = (row: HandoverSheet["rows"][number]) =>
    queue ? (row.step != null ? `Step ${row.step}` : "seed") : `Round ${row.round}`;
  const late = sheet.lateCells ?? [];
  const isLate = (row: HandoverSheet["rows"][number]) =>
    row.status === "submitted" &&
    late.some((entry) => entry.round === row.round && entry.trackCode === row.trackCode);
  const columns = [
    "Turn",
    "Track",
    "Title",
    "Person editing now",
    "Planned person",
    "Status",
    "Fill-in",
    "Deadline",
    "File SHA-256",
    "Versions",
    "Late",
  ];
  const rows = sheet.rows.map((row) => [
    turn(row),
    row.trackCode,
    cell(row.title),
    cell(row.holder),
    cell(row.plannedHolder),
    row.status,
    row.fillIn ? "yes" : "no",
    time(row.deadlineAt),
    cell(row.fileSha256),
    row.versionCount,
    isLate(row) ? "yes" : "",
  ]);
  if (format === "csv") {
    const escape = (value: string) =>
      /[",\n]/.test(value) ? `"${value.replace(/"/g, '""')}"` : value;
    return [columns, ...rows]
      .map((row) => row.map((value) => escape(String(value))).join(","))
      .join("\r\n");
  }
  const head = columns.map((column) => `<th>${column}</th>`).join("");
  const body = rows
    .map(
      (row) =>
        `<tr>${row.map((value) => `<td>${String(value).replace(/</g, "&lt;")}</td>`).join("")}</tr>`,
    )
    .join("\n");
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>${sheet.header.eventName} · handover sheet</title>
<style>
body { font: 14px/1.4 system-ui, sans-serif; margin: 2rem; color: #111; }
table { border-collapse: collapse; width: 100%; }
th, td { border-bottom: 1px solid #ccc; padding: 0.35rem 0.5rem; text-align: left; }
</style>
</head>
<body>
<h1>${sheet.header.eventName}</h1>
<p>${sheet.header.rows} rows · ${sheet.header.gaps} empty spots · ${sheet.header.fillIns} fill-ins · schedule v${sheet.header.scheduleVersion}</p>
<table>
<thead><tr>${head}</tr></thead>
<tbody>
${body}
</tbody>
</table>
</body>
</html>`;
}

export async function demoPlan(scenario: Scenario): Promise<PlanData> {
  const fixture = await loadFixture(scenario);
  const plan = fixture.views.plan;
  if (scenario === "stranded") {
    // Review-only state. The planner gate needs a running event with one open
    // round, one stranded holder, and one gap.
    const event = {
      ...plan.event!,
      stage: "Active" as const,
      phase: "exchange-round" as const,
      round: 3,
      nextRound: null,
      roundDeadlineAt: fixture.now + 2 * 3600,
    };
    plan.status = "Committed";
    plan.committed = true;
    plan.gaps = 2;
    plan.event = event;
    plan.matrix = plan.matrix.map((track, trackIndex) => ({
      ...track,
      cells: track.cells.map((cell) => {
        if (cell.round !== 1) {
          return { ...cell, fillInAvailable: false };
        }
        if (trackIndex === 0) {
          return {
            ...cell,
            assignmentState: "skipped after claim",
            fillInAvailable: true,
          };
        }
        if (trackIndex === 1) {
          return {
            ...cell,
            participantId: "",
            participantName: "",
            assignmentState: null,
            fillInAvailable: true,
          };
        }
        return { ...cell, fillInAvailable: false };
      }),
    }));
  }
  return plan;
}

export async function demoAuditLog(scenario: Scenario): Promise<AuditEntry[]> {
  return (await loadFixture(scenario)).views.audit.entries;
}

export async function demoRevealPackage(scenario: Scenario): Promise<RevealPackage | null> {
  const reveal = (await loadFixture(scenario)).views.reveal;
  // D-126: a stopped queue still names its open turns. The demo carries the
  // album track on each blocker so the card can link to it.
  const query = new URLSearchParams(window.location.search);
  if (reveal && query.get("titleWindow") === "passed") {
    // D-126: the title window ended and every open turn is resolved.
    reveal.publishBlockers = [];
  } else if (reveal && query.get("queueStopped") === "1") {
    // A stop leaves only the open turns. The demo keeps two, as the overlay
    // on the mission snapshot does.
    reveal.publishBlockers = (reveal.publishBlockers ?? []).slice(0, 2).map((blocker, index) => ({
      ...blocker,
      trackCode: reveal.album[index]?.trackCode ?? null,
      roundNo: 2,
    }));
  }
  return reveal;
}

export const demoBotPreview: BotPreview = {
  botId: "1184276038192",
  identity: "Monsquaz Bot",
  inviteUrl:
    "https://discord.com/oauth2/authorize?client_id=1184276038192&scope=bot%20applications.commands&permissions=343597501440",
  membersIntent: false,
};

export const demoMembers: MemberOption[] = [
  { id: "1184276030002", name: "Mira", username: "mira", bot: false, pending: false },
  { id: "1184276030001", name: "Robin", username: "robin", bot: false, pending: false },
  { id: "1184276030003", name: "Tove", username: "tove", bot: false, pending: false },
];

// Bot names can be long and have no spaces. The identity row must wrap such a
// name, not paint it under the action buttons.
export function demoBotPreviewFor(scenario: Scenario): BotPreview {
  if (scenario !== "long") {
    return demoBotPreview;
  }
  return {
    ...demoBotPreview,
    identity: "MonsquazBotWithAVeryLongUnbrokenDisplayName1576631372657983781",
  };
}

export const demoGuilds: GuildOption[] = [
  { id: "1184276038192", name: "The Night Shift" },
  { id: "1184276038193", name: "Basement Tapes" },
];

export const demoChannels: ChannelOption[] = [
  { id: "1184276040001", name: "swap-announcements" },
  { id: "1184276040002", name: "swap-reveal" },
  { id: "1184276040003", name: "swap-chat" },
  { id: "1184276040004", name: "swap-help" },
];

/// The demo channel list for one server. `botChannels=one` and
/// `botChannels=none` narrow it for tests and screenshots.
export function demoBotChannels(): ChannelOption[] {
  const pick = new URLSearchParams(window.location.search).get("botChannels");
  if (pick === "one") {
    return demoChannels.slice(0, 1);
  }
  if (pick === "none") {
    return [];
  }
  return demoChannels;
}

export type BackupScenario =
  | "default"
  | "empty"
  | "long"
  | "foreign"
  | "foreign-newer"
  | "locked"
  | "lost"
  | "no-lock"
  | "last-failure"
  | "error"
  | "restore-waiting"
  | "restore-blocked"
  | "restore-other-bot"
  | "restore-others"
  | "restore-finished";

const longBackupEvent = "Midwinter Relay: Twelve Producers, One Long Night (Deluxe Edition)";

export function demoBackupStatus(scenario: BackupScenario = "default"): BackupStatus {
  const now = Math.floor(nowSecs());
  const event = (state: string, name = "Night Shift Vol. 2") => [{ name, state }];
  const backup = (
    id: string,
    kind: string,
    age: number,
    state: string,
    name = "Night Shift Vol. 2",
  ) => ({
    id,
    kind,
    createdAt: now - age,
    complete: true,
    events: event(state, name),
  });
  const folderName =
    scenario === "long" ? "Samsung_T9_Shield_Backups_2026_11_28_Night_Shift_Vol_2" : "Swap backups";
  const manual = [
    backup("demo-manual", "manual", 25 * 60, "active"),
    backup("demo-daily", "daily", 9 * 3600, "active"),
    backup("demo-transition", "transition", 2 * 86_400, "schedule_review"),
    backup("demo-signup", "transition", 6 * 86_400, "signup"),
  ];
  const long = [
    ...manual,
    backup("demo-draft", "transition", 8 * 86_400, "draft", longBackupEvent),
    backup("demo-seed", "transition", 10 * 86_400, "signup", longBackupEvent),
    backup("demo-lock", "transition", 12 * 86_400, "schedule_review", longBackupEvent),
    backup("demo-round", "transition", 14 * 86_400, "active", longBackupEvent),
    backup("demo-pause", "transition", 18 * 86_400, "paused", longBackupEvent),
    backup("demo-archive", "transition", 21 * 86_400, "archived", longBackupEvent),
    {
      id: "demo-incomplete",
      kind: "transition",
      createdAt: 0,
      complete: false,
      events: [],
    },
  ];
  const backups =
    scenario === "empty" || scenario === "error" ? [] : scenario === "long" ? long : manual;
  const folderError =
    scenario === "error"
      ? {
          code: "MSW-BACKUP-001",
          message:
            "The app cannot read the backup folder. Connect the drive, then choose Retry. If the folder moved, choose Change folder. The app did not change your event data while the backup fails.",
          detail: "The folder is not readable.",
        }
      : null;
  const lastFailure =
    scenario === "last-failure"
      ? {
          at: now - 1_200,
          code: "MSW-BACKUP-003",
          message:
            "The app could not write the backup. The app did not change your event data. Check that the drive is connected and has free space, and that the folder is writable. Then choose Back up now.",
          detail: "No space left on the drive.",
        }
      : null;
  const writer =
    scenario === "foreign"
      ? {
          state: "foreign" as const,
          heartbeatAt: now - 42,
          lostLockAt: null,
          ownerName: "3f9c1a2e",
          newerCopy: null,
        }
      : scenario === "foreign-newer"
        ? {
            state: "foreign" as const,
            heartbeatAt: now - 42,
            lostLockAt: null,
            ownerName: "3f9c1a2e",
            newerCopy: {
              ownerName: "3f9c1a2e",
              lastSeen: now - 42,
              sequence: 42,
              backupId: "demo-daily",
            },
          }
        : scenario === "locked"
          ? {
              // The other computer checked in 2 minutes ago; the takeover is
              // older. The lock is still active and clears 5 minutes after the
              // last check.
              state: "foreign" as const,
              heartbeatAt: now - 120,
              lostLockAt: now - 60,
            }
          : scenario === "lost"
            ? {
                state: "free" as const,
                heartbeatAt: null,
                lostLockAt: now - 60,
              }
            : scenario === "no-lock"
              ? {
                  state: "free" as const,
                  heartbeatAt: null,
                  lostLockAt: null,
                }
              : {
                  state: "own" as const,
                  heartbeatAt: now - 120,
                  lostLockAt: null,
                };
  return {
    folderName: scenario === "empty" ? null : folderName,
    folderError,
    lastFailure,
    checkedAt: now - 15,
    keepTransition: 20,
    keepDaily: 14,
    backups,
    writer,
    restoreCheck: demoRestoreCheck(scenario, now),
  };
}

function demoRestoreCheck(scenario: BackupScenario, now: number): BackupStatus["restoreCheck"] {
  const base = {
    backupAt: now - 3 * 3600,
    blockedReason: null,
    unreadParticipants: 0,
    summary: null,
    summaryText: null,
    reconciliation: [],
  };
  if (scenario === "restore-waiting") {
    return { ...base, state: "waiting" };
  }
  if (scenario === "restore-blocked") {
    return {
      ...base,
      state: "blocked",
      blockedReason: "no_access",
      unreadParticipants: 1,
    };
  }
  if (scenario === "restore-other-bot") {
    return {
      ...base,
      state: "blocked",
      blockedReason: "other_bot",
      unreadParticipants: 6,
    };
  }
  if (scenario === "restore-others") {
    return {
      ...base,
      state: "others",
      blockedReason: "no_access",
      unreadParticipants: 1,
    };
  }
  if (scenario === "restore-finished") {
    return {
      ...base,
      state: "finished",
      summary: {
        turns: 3,
        files: 1,
        decisions: 1,
        left: 0,
        at: now - 600,
      },
      summaryText:
        "Restore check finished. 3 turns after the backup are back in the app. The app reads 1 sent file again from the DMs. 1 turn needs a host decision. 2 tracks have a version that differs from the backup. The host decides. The bot sends again now.",
      reconciliation: [
        {
          eventId: "demo-event",
          trackCode: "S7F3A",
          direction: "ahead",
          backupVersion: 3,
          rebuiltVersion: 4,
          reason: "A file that the bot read again is the latest version.",
          choice: null,
        },
        {
          eventId: "demo-event",
          trackCode: "SZH9NU",
          direction: "behind",
          backupVersion: 2,
          rebuiltVersion: 2,
          reason: "A skip after the backup left this turn open.",
          choice: null,
        },
      ],
    };
  }
  return null;
}
