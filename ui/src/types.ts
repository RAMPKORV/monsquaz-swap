export type ViewKey =
  "mission" | "audit" | "settings" | "setup" | "people" | "plan" | "reveal" | "help";
export type Theme = "dark" | "light";
export type Scenario =
  | "default"
  | "empty"
  | "loading"
  | "error"
  | "long"
  | "dense"
  | "offline"
  | "reconnecting"
  | "not-started"
  | "lock-ready"
  | "extension-ready"
  | "round-ready"
  | "reveal-ready"
  | "join-phase"
  | "join-late"
  | "join-open"
  | "join-empty"
  | "join-seeded"
  | "join-closed"
  | "join-offline"
  | "fill-in-assigned"
  | "seed-setup"
  | "infeasible"
  | "flexible"
  | "queue"
  | "queue-invalid"
  | "expiry"
  | "outage"
  | "quiet"
  | "published"
  | "leave"
  | "stranded"
  | "stranded-round"
  | "untitled";

export type MissionControl = {
  firstRun: boolean;
  event: EventSummary | null;
  bot: BotHealth;
  /** Which computer runs the bot, so the pill is right before Settings opens. */
  writer?: WriterStatus;
  nextAction: NextAction | null;
  decisions: Decision[];
  activity: ActivityEntry[];
  timeline: TimelineStep[];
  facts: EventFact[];
  join: JoinInfo;
  lateSeeds: LateSeed[];
  queueOverview: QueueOverview | null;
  rounds: RoundRow[];
  /** A round is open now, paused or not. */
  openRound?: boolean;
  /** Slots the host passed unchanged; their gap cards stay hidden (MSW-243). */
  passedTurns?: { round: number; trackCode: string }[];
  /**
   * The current round's turns with no resolution yet (MSW-253). The queue asks
   * only for these; skipped and passed turns never come back as cards.
   */
  unresolved?: UnresolvedTurn[];
  audio: AudioStatus;
  /**
   * The starter pack review marks (MSW-124). Host-only; empty when every seed
   * matches the pack.
   */
  seedReviews?: SeedReview[];
  /** The holes that no assignment row carries, such as a person who left. */
  holes?: LeftHole[];
  /** D-113: track code to seed owner name. The host UI never shows the code. */
  trackOwners?: Record<string, string>;
  /** D-127: every participant name the snapshot can name. */
  people?: string[];
};

/** One open starter pack review mark. The host keeps the seed or asks again. */
export type SeedReview = {
  trackCode: string;
  displayName: string;
  /** One sentence per difference from the pack. */
  reasons: string[];
  /** One line that tells the host what to do. */
  fix: string;
  flaggedAt: number;
  /** D-125: why the ask for a new seed is disabled, or null while it is open. */
  resendBlockedReason?: string | null;
};

/** One hole in the open round that has no assignment row (MSW-259). */
export type LeftHole = {
  roundNo: number;
  trackCode: string;
  participantId: string;
  displayName: string;
  /** Why the plan cell became a hole, in words. */
  reason: string;
};

/** The answer to a pause or a resume (MSW-113). */
export type PauseEvent = {
  /** False when the call changed nothing. `reason` then says why. */
  changed: boolean;
  reason: string | null;
  /** The pause length on resume, in seconds. */
  shiftSecs: number;
  event: EventSummary;
};

/** One turn in the open round that still needs a resolution. */
export type UnresolvedTurn = {
  trackCode: string;
  roundNo: number;
  /** No person can take the track, so the pass is the only resolution. */
  passOnly: boolean;
};

/** Which openmpt123 the app uses, and what is lost when it is missing. */
export type AudioStatus = {
  available: boolean;
  origin: "bundled" | "path" | "missing";
  version: string;
  detail: string;
};

/** One round as a pattern row. R1 makes the first tracks; R2..RN pass them on (D-116). */
export type RoundRow = {
  round: number;
  kind: "seed" | "exchange";
  state: "done" | "current" | "planned";
  deadlineAt: number | null;
  cells: Array<"submitted" | "working" | "offered" | "gap" | "planned">;
  trackCodes: string[];
  /** D-123: submitted turns whose file arrived late. */
  late?: number;
};

export type QueueOverview = {
  tracks: number;
  people: number;
  exposedPairs: number;
  possiblePairs: number;
  /** Pairs with an open offer. Exposed, offered, and gaps sum to possible. */
  offeredPairs: number;
  claimedHandoffs: number;
  targetHandoffs: number;
  /** Claims a person can still take. Both queue lines read it. */
  waitingClaims: number;
  /** Offers the next wave can send now. */
  readyNow?: number;
  paused: number;
  gapCount: number;
  gapReasons: Array<{ reason: string; count: number }>;
  gaps: Array<{ trackCode: string; participantId: string; reason: string }>;
  nextWave: number;
  nextReleaseAt: number;
  /** D-124: the queue can take no more offers. */
  done?: boolean;
  /** D-126: the host stopped the queue; open turns can still finish. */
  stopped?: boolean;
  /** D-126: the turns that stay open after a stop. */
  openTurns?: number;
  /** D-126: the deadline of the queue title round, when it has started. */
  titlesDueAt?: number | null;
  /** D-126: the title window has ended; the host may publish. */
  titlesPassed?: boolean;
  /** D-125: the tracks the stop confirmation names. Absent in older data. */
  tracksOut?: number;
};

export type JoinInfo = {
  formats: string[];
  maxFileMib: number;
};

export type EventSummary = {
  id: string;
  name: string;
  mode: "Classic" | "Queue";
  /** The event's stored IANA zone for every displayed deadline. */
  hostTimezone?: string;
  stage: "Setup" | "Join phase" | "Schedule review" | "Active" | "Paused" | "Reveal";
  participants: number;
  seeded: number;
  fillIns: number;
  tracks: number;
  round: number;
  /** Exchange rounds R2..RN. N seeds allow at most N - 1. */
  exchangeRounds: number;
  /** The seed round R1 plus the exchange rounds. */
  totalRounds: number;
  /** Compatibility alias for totalRounds. */
  rounds: number;
  /** The host cap on exchange rounds, when set. */
  exchangeCap: number | null;
  /** The most tracks one person can claim, from the event settings. */
  claimCap: number;
  /** The close of the current round, when one is open. */
  roundDeadlineAt: number | null;
  phase:
    | "setup"
    | "seed-round"
    | "seed-complete"
    | "exchange-round"
    | "between-rounds"
    | "rounds-complete"
    | "paused"
    | "revealed";
  /** The next round to open, when the phase waits for one. */
  nextRound: number | null;
  seedRoundOpen: boolean;
  seedDeadlineAt: number | null;
  lateSeedCount: number;
  packId: string | null;
  /** D-117: pack or no pack. True once the host uploaded a starter pack. */
  hasPack: boolean;
  /** What moves between groups at a phase (D-044). */
  rotation: EventDraft["rotation"];
  openSchedule: boolean;
  handoffPolicy: "Strict" | "Flexible";
  fillInFlow: "host_appoints" | "auto_chain" | "host_list";
  fillInWindowHours: number;
  fillInClaimWindowHours: number;
  /** The round length (queue: the edit window). Round 1 uses it (D-118). */
  roundWindowHours: number;
  /** D-067: the first possible reveal instant. The UI says "about". */
  revealEstimateAt: number | null;
  /** When the event paused, for the banner's duration (MSW-113). */
  pausedAt?: number | null;
  /** The pause length from the server clock (MSW-285). */
  pausedSecs?: number | null;
};

export type PackInfo = {
  id: string;
  filename: string;
  sha256: string;
  size: number;
  locked: boolean;
};

export type LateSeed = {
  id: string;
  displayName: string;
  trackCode: string;
  createdAt: number;
  /** The host review of the seed (MSW-091). */
  feasibility: {
    allowed: boolean;
    reasonCode: string | null;
    reason: string | null;
    /** The event claim cap, when it has one. The quota is this plus one. */
    claimCap: number | null;
    lateJoinerQuota: number | null;
    trackMinEditors: number | null;
  };
};

export type FillInCandidate = {
  participantId: string;
  displayName: string;
  seen: number;
  cap: number;
  /** "volunteer" is a dedicated fill-in; "extra_turn" is a seeded participant (D-050). */
  tier: "volunteer" | "extra_turn";
  edits: number;
  /** D-123: the person pressed Step in, so they rank higher. */
  stepIn?: boolean;
};

export type FillInIneligible = {
  participantId: string;
  displayName: string;
  seen: number;
  cap: number;
  edits: number;
  reason: string;
};

export type FillInReview = {
  candidates: FillInCandidate[];
  ineligible: FillInIneligible[];
  /** The engine allows passing this track unchanged now (MSW-243). */
  passable: boolean;
};

export type BotHealth = {
  status: "Online" | "Connecting" | "Reconnecting" | "Offline" | "Not configured";
  label: string;
  detail: string;
  lastSeen: string | null;
};

export type NextAction = {
  eyebrow: string;
  title: string;
  detail: string;
  actionLabel: string;
  secondaryLabel: string | null;
  tone: "normal" | "attention";
};

export type Decision = {
  id: string;
  kind:
    | "Deadline"
    | "Extension"
    | "Offer"
    | "Schedule"
    | "Delivery"
    | "Seeds"
    | "Fill-in"
    | "Expiry"
    | "Restore"
    | "Outage";
  title: string;
  detail: string;
  due: string;
  actionLabel: string;
  assignmentId?: string;
  decisionId?: string;
  requestedHours?: number;
  deadline?: string;
  newDeadline?: string;
  /** The approved deadline in epoch seconds (R1 #16). */
  newDeadlineAt?: number | null;
  extensionsUsed?: number;
  dueAt?: number | null;
  trackCode?: string;
  roundNo?: number;
  /** The host can re-offer the expired pair (MSW-085). */
  canReoffer?: boolean;
  holderName?: string | null;
  holderState?: string | null;
  /** The holder's participant ID. */
  holderId?: string | null;
  /** The outage window of a welcome-back card (D-054). */
  outageFrom?: number | null;
  outageTo?: number | null;
  /** No fill-in candidate exists, so the card offers the pass instead (MSW-243). */
  passOnly?: boolean;
};

export type ActivityEntry = {
  id: string;
  at: string;
  actor: string;
  action: string;
  subject: string;
  /** The participant names this row shows. Hide names masks each one. */
  people?: string[];
};

export type TimelineStep = {
  id: string;
  label: string;
  caption: string;
  state: "done" | "current" | "next";
};

export type EventFact = {
  label: string;
  value: string;
};

export type AuditEntry = {
  id: string;
  at: string;
  /** The full time for the detail view and the CSV. */
  atFull?: string;
  atSeconds: number;
  actor: string;
  action: string;
  subject: string;
  reason: string;
  /** Before and after values for the action, when it changed a value. */
  changes: AuditChange[];
  /** The other recorded values, as plain label and text. */
  details: AuditDetail[];
  code: string;
  /** The participant names this entry shows. Hide names masks each one. */
  people?: string[];
};

/** One page of the audit log. The view loads older pages on request. */
export type AuditPage = {
  entries: AuditEntry[];
  hasMore: boolean;
  total: number;
  /** Pass as `beforeId` to load the next older page. */
  nextBeforeId: number | null;
};

export type AuditChange = {
  label: string;
  before: string;
  after: string;
};

export type AuditDetail = {
  label: string;
  value: string;
};

export type GatewayStatus = {
  state: "starting" | "online" | "reconnecting" | "stopped" | "failed";
  attempt: number;
  lastError: string | null;
  connectedAt: number | null;
  handlerErrors: number;
};

export type HostSettings = {
  botConfigured: boolean;
  gateway?: GatewayStatus;
  botIdentity: string;
  /** The saved bot user id and invite link, so Re-invite works after a restart. */
  botId?: string;
  botInviteUrl?: string;
  /** The default test message recipient. Empty when Discord did not say. */
  botOwnerId: string;
  botOwnerName: string;
  /** "Server Members Intent" at the save. The member picker needs it. */
  botMembersIntent?: boolean;
  tokenStorage: "keychain" | "session" | "none";
  keychainError?: boolean;
  guildId: string;
  guildName: string;
  announcementChannelId: string;
  announcementChannelName: string;
  revealChannelId: string;
  revealChannelName: string;
  /** Empty: host alerts and the bot status use the announcement channel. */
  hostChannelId: string;
  hostChannelName: string;
  dmFallback: boolean;
  /** D-133: open the app when the host signs in. Defaults to true. */
  startAtLogin?: boolean;
  timezone: string;
  theme: "dark" | "light" | "system";
  notifications: {
    deadlines: boolean;
    botOffline: boolean;
    releases: boolean;
  };
};

export type BotPreview = {
  botId: string;
  identity: string;
  inviteUrl: string;
  /** The member picker needs "Server Members Intent". */
  membersIntent?: boolean;
};

export type MemberOption = {
  id: string;
  name: string;
  /** The unique @handle, without a discriminator. */
  username: string;
  bot: boolean;
  pending: boolean;
};

export type MemberSearch = {
  members: MemberOption[];
  truncated: boolean;
};

export type MemberResolution = {
  person: MemberOption;
  isMember: boolean;
};

export type GuildOption = {
  id: string;
  name: string;
};

export type TestDmResult = {
  messageId: string;
  /** The owner's name for a default send; empty for a picked person. */
  recipient: string;
};

export type ChannelOption = {
  id: string;
  name: string;
};

export type BotStatus = {
  configured: boolean;
  tokenStorage: "keychain" | "session" | "none";
  keychainError: boolean;
  gateway?: GatewayStatus;
};

export type BotSetupInput = {
  token: string;
  guildId: string;
  announcementChannelId: string;
  revealChannelId: string;
  hostChannelId: string;
  allowSessionOnly: boolean;
};

export type EventMode = "Classic" | "Queue";

export type SetupWarning = {
  id: string;
  tone: "info" | "warn" | "danger";
  title: string;
  detail: string;
};

export type EventDraft = {
  name: string;
  mode: EventMode;
  rounds: number | null;
  claimWindowHours: number;
  roundWindowHours: number;
  /** The last round's length (D-118). Absent means the round window. */
  finalRoundWindowHours?: number | null;
  groupMode: "Lookup" | "Single group" | "Manual";
  groupCount: number;
  groupSize: number;
  rotation: "Participants" | "Track pools" | "Merge/re-split";
  scheduleVisibility: "Hidden" | "Open";
  handoffPolicy: "Strict" | "Flexible";
  queueClaimsPerParticipant: number | null;
  queueReleaseTime: string;
  /** The host IANA zone for the release wall-clock time (MSW-087). */
  hostTimezone: string;
  /** `null` disables the claim reminder (MSW-086). */
  claimReminderHours: number | null;
  /** How the app answers a request for more time (D-118). */
  extensionPolicy?: "ask_host" | "auto_first_six_hours";
  /** D-117: skip a missed turn after this many hours. `null` is off. */
  autoSkipGraceHours?: number | null;
  fillInWindowHours: number;
  fillInClaimWindowHours: number;
  fillInFlow: "host_appoints" | "auto_chain" | "host_list";
  /** MSW-196: keep one living status post in the announcement channel. */
  statusPost: boolean;
  /** Why the host changes the round length (MSW-114). */
  roundLengthReason: RoundLengthReason;
};

/** The short list of reasons for a round length change (MSW-114). */
export type RoundLengthReason = "too_short" | "holiday" | "group_needs_time" | "other";

export type SetupData = {
  firstRun: boolean;
  event: EventSummary | null;
  draft: EventDraft;
  warnings: SetupWarning[];
  /** True when the roster lock or the reveal froze most settings (MSW-202). */
  locked: boolean;
  /** The plain phrase that says when the settings locked. */
  lockedWhen: string | null;
  /** The setting keys that the form can still change. */
  editable: string[];
  /** A note from the last save, such as a cleared plan (MSW-202). */
  notice: string | null;
  /** The exchange rounds that a plan or an open round already needs. */
  minExchangeRounds: number;
  /** The shortest round that the phase chain allows (MSW-114). */
  roundLengthMinHours: number;
  /** The longest allowed round (MSW-114). */
  roundLengthMaxHours: number;
  /** The first round a length change moves, or null when none can change. */
  roundLengthFromRound: number | null;
  /** Why the round length control is read-only, when it is (MSW-114). */
  roundLengthLockedReason: string | null;
  /** The event's file limit in MB. Setup and the join preview quote it. */
  maxFileMib: number;
  formats: string[];
  /** The exact pack DM, built by the engine (D-117: one pack kind). */
  packPreview?: string;
};

/** What the host has connected, for the setup readiness check. */
export type SetupReadiness = {
  botConfigured: boolean;
  server: string | null;
  announcementChannel: string | null;
  revealChannel: string | null;
  packUploaded: boolean;
};

export type PersonRow = {
  id: string;
  displayName: string;
  role: "Participant" | "Fill-in";
  status: "Ready" | "Paused" | "Left" | "Removed";
  seedTrack: string | null;
  timezone: string;
  maxHandoffs: number;
  /** Handoff turns the person has used or held, from the seen ledger. */
  handoffsUsed: number;
  /** Compatibility with the pre-reform DTO. */
  joined?: string;
  /** When the person joined, UTC seconds. */
  joinedAt: number;
  deliveryRisk: boolean;
  away: AwayRange[];
  /** The bot asked a participant who left to come back (D-051). */
  restorePending?: boolean;
  /** When a pending restore invite expires, UTC seconds. */
  restoreExpiresAt?: number | null;
  /** Expired offers. D-117: they only lower fill-in priority. */
  expiryCount: number;
  /** The person holds a track past its deadline. */
  late?: boolean;
  /** D-123: the person pressed Step in, so they rank higher for fill-ins. */
  stepIn?: boolean;
  /** An open offer the person has not claimed yet. */
  offer?: {
    trackCode: string;
    roundNo: number;
    state: string;
    dueAt: number | null;
    lateAddedByHost: boolean;
  } | null;
  /** A turn the person submitted, before the track moves on. */
  submitted?: {
    trackCode: string;
    roundNo: number;
    state: string;
    dueAt: number | null;
    lateAddedByHost: boolean;
    /** D-123: the file arrived after the deadline, before the round moved on. */
    late?: boolean;
  } | null;
  /** The track the person holds now, when one exists. */
  holding?: {
    trackCode: string;
    roundNo: number;
    /** The assignment state in plain words. */
    state: string;
    dueAt: number | null;
    /** The host added the current version after the deadline. */
    lateAddedByHost: boolean;
    /** Extensions already used. The ask hides at 2. */
    extensionsUsed?: number;
  } | null;
  /** MSW-246: whether the host can nudge this person now, and why not. */
  nudge: NudgeState;
  /** MSW-116: the other account of this person, when a link is open. */
  linkedName?: string | null;
  /** D-110: a block covers this person in this event. Unblock before a restore. */
  blocked?: boolean;
};

/** D-110: one entry of the block lists. */
export type BlockEntry = {
  userId: string;
  displayName: string;
  /** The event the block covers. Null: every event of this host. */
  eventId: string | null;
  eventName: string | null;
  note: string;
  createdAt: number;
};

export type BlockList = { entries: BlockEntry[] };

/** D-110: a ban from a row, or a block in advance. */
export type BlockRequest = {
  /** A user ID, a pasted ID, a mention, or a profile link. */
  account: string;
  displayName: string;
  everyEvent: boolean;
  hideCredit: boolean;
  note: string;
};

/** MSW-246: one nudge for each turn. */
export type NudgeState = {
  allowed: boolean;
  reason: string | null;
  /** The last nudge for this turn, in UTC seconds. */
  lastAt: number | null;
};

export type NudgeResult = {
  sent: boolean;
  reason: string | null;
  lastAt: number | null;
};

/** MSW-246: the re-check before the host adds a person mid-event. */
export type AddPersonCheck = {
  allowed: boolean;
  name: string;
  /** The round the person starts in, as people see it. */
  startRound: number;
  /** True when the person takes fill-in turns because the plan is set. */
  fillIn: boolean;
  reason: string | null;
};

/** The assignment state after the host adds a file for a person. */
export type ParticipantTurn = {
  participantId: string;
  displayName: string;
  trackCode: string;
  round: number;
  state: string;
  dueAt: number | null;
  submittedAt: number | null;
  version: number;
  lateAddedByHost: boolean;
};

export type AwayRange = {
  id: string;
  startsAt: number;
  endsAt: number;
  note: string | null;
};

export type RosterCounts = {
  active: number;
  ready: number;
  paused: number;
  late: number;
  editing: number;
  gone: number;
  fillIns: number;
};

export type PeopleData = {
  event: EventSummary | null;
  rows: PersonRow[];
  /** The engine's roster totals; a row belongs to one status. */
  counts?: RosterCounts;
};

export type PlanCell = {
  round: number;
  trackCode: string;
  participantId: string;
  participantName: string;
  /** The live assignment state of the planned holder, when one exists. */
  assignmentState: string | null;
  /** True when the host can appoint a fill-in for this cell now. */
  fillInAvailable: boolean;
  isYou?: boolean;
};

export type MatrixTrack = {
  trackCode: string;
  ownerId: string;
  ownerGroup: string;
  cells: PlanCell[];
};

export type PlanEditCandidate = {
  participantId: string;
  participantName: string;
  currentTrack: string;
};

export type PlannerGroup = {
  name: string;
  size: number;
  tracks: number;
  trackCodes: string[];
  participants: string[];
};

export type PlannerPhase = {
  index: number;
  startRound: number;
  rounds: number;
  globalPool: boolean;
};

export type PlannerWarning = {
  id: string;
  severity: "info" | "warn" | "danger";
  title: string;
  detail: string;
};

export type GraphEdge = {
  trackCode: string;
  participantName: string;
  isYou?: boolean;
};

export type RosterLock = {
  active: number;
  /** Signups with no Round 1 track. The close drops them (D-117). */
  dropped: number;
};

export type RoundOpen = {
  round: number;
  offers: number;
};

export type RevealEntry = {
  round: number;
  displayName: string;
  status: string;
  fillIn: boolean;
};

export type RevealTrack = {
  trackCode: string;
  seedOwnerName: string;
  seedOwner: string;
  entries: RevealEntry[];
};

export type RevealData = {
  published: boolean;
  blocked: PublishBlocker[];
  tracks: RevealTrack[];
};

export type SeedOwner = {
  trackCode: string;
  ownerId: string;
  ownerName: string;
};

export type PlanData = {
  status: "No event" | "No plan" | "Draft" | "Committed" | "Infeasible";
  event: EventSummary | null;
  version: number;
  exchangeRounds: number;
  totalRounds: number;
  gaps: number;
  handoffPolicy: "Strict" | "Flexible";
  openSchedule: boolean;
  tracks: number;
  participants: number;
  committed: boolean;
  matrix: MatrixTrack[];
  seedOwners: SeedOwner[];
  graph: { round: number; edges: GraphEdge[] };
  groups: PlannerGroup[];
  phases: PlannerPhase[];
  warnings: PlannerWarning[];
  /** MSW-107/217: why the lock is refused, or null. */
  lockCheck: PlanLockCheck | null;
};

export type HandoverHeader = {
  eventName: string;
  /** The host reads "Rounds", never the internal "Classic" (D-122). */
  mode: EventMode | "Rounds";
  scheduleVersion: number;
  exportedAt: number;
  rounds: number;
  tracks: number;
  plannedCells: number;
  gaps: number;
  fillIns: number;
  rows: number;
};

export type HandoverRow = {
  /** The round as people see it. R1 is the seed round. */
  round: number;
  /** D-124: the queue step, 1-based. Null for the seed row and for rounds. */
  step?: number | null;
  trackCode: string;
  title: string | null;
  holder: string | null;
  plannedHolder: string | null;
  status: "planned" | "offered" | "claimed" | "submitted" | "skipped" | "gap";
  fillIn: boolean;
  deadlineAt: number | null;
  fileSha256: string | null;
  versionCount: number;
  /** The change summary of the file at this cell, when it has a file. */
  summary?: ChangeSummary | null;
};

export type HandoverSheet = {
  header: HandoverHeader;
  rows: HandoverRow[];
  /** D-123: submitted cells whose file arrived late. The printed page marks them. */
  lateCells?: { round: number; trackCode: string }[];
};

export type PlanHole = {
  /** The round number as people see it; R2 is the first exchange round. */
  round: number;
  trackCode: string;
};

export type PlanLockCheck = {
  round: number;
  reason: string;
  message: string;
  tracks: string[];
  eligible: string[];
  holes: PlanHole[];
};

export type PublishBlocker = {
  /** What stops the publish, naming the exact turn. */
  message: string;
  /** The turn that mission control opens, when the blocker is one turn. */
  trackCode: string | null;
  /** The domain round: R1 is the seed round. */
  roundNo: number | null;
};

export type AlbumArtInfo = {
  filename: string;
  extension: string;
  size: number;
};

export type RevealPackage = {
  eventName: string;
  eventState: string;
  published: boolean;
  /** What stops a publish now, in plain words. Empty when it can publish. */
  publishBlockers?: PublishBlocker[];
  /** D-127: every person the event names, so Hide names can mask a holder
   * who has no seed, credit, or comment yet. */
  people?: string[];
  album: RevealAlbumTrack[];
  /** The exact channel messages that the reveal sends, in order. */
  posts?: string[];
  /** The size of the reveal ZIP, when the app can build it (D-106). */
  albumBytes?: number | null;
  /** The server upload limit that the transport adapter reports (D-106). */
  uploadLimit?: number;
};

export type RevealAlbumTrack = {
  position: number;
  trackCode: string;
  title: string | null;
  seedOwnerId: string;
  seedOwnerName: string;
  credits: RevealCredit[];
  comments: RevealComment[];
  versions: RevealVersion[];
  stats: RevealStats;
};

export type RevealCredit = {
  round: number;
  participantId: string;
  displayName: string;
  status: string;
  fillIn: boolean;
};

export type RevealComment = {
  id: string;
  participantId: string;
  authorName: string;
  kind: string;
  body: string;
  createdAt: number;
};

/**
 * The host's own note. No participant has this id: Discord user ids are
 * numeric. The engine and the UI both know the value.
 */
export const HOST_COMMENT_AUTHOR = "host";

export type RevealVersion = {
  version: number;
  holderId: string;
  holderName: string;
  role: "seed" | "edit";
  round: number | null;
  fileId: string;
  extension: string;
  createdAt: number;
  playable: boolean;
  finalVersion: boolean;
  /** True for a version a rewind kept as credited extra material (a B-side). */
  extraMaterial: boolean;
  /** D-123: the file arrived after its turn deadline. */
  late?: boolean;
  /**
   * What this version holds and what its editor changed (D-102). Host-only
   * until the reveal. Absent in data from an older version of the app.
   */
  summary?: ChangeSummary | null;
};

/** The measured facts of one delivered version, as the engine words them. */
export type ChangeSummary = {
  /** The length as m:ss, or null when it was not measured. */
  length: string | null;
  /** The change against the version that the editor received, as one line. */
  change: string | null;
  /** The sample and instrument names that are new in this version. */
  newNames: string[];
  /** False when the bot could not measure the file. */
  summarised: boolean;
};

export type RevealStats = {
  edits: number;
  fillIns: number;
  skips: number;
  contributors: number;
};

/** MSW-125/126: the blocker of each album export, or null when it can run. */
export type ExportReadiness = {
  revealZip: string | null;
  runbook: string | null;
  keepsakes: string | null;
};

/** One person's folder in the keepsake ZIP. The map stays with the host. */
export type KeepsakeFolder = {
  folder: string;
  userId: string;
  displayName: string;
  tracks: string[];
};

export type BackupEvent = {
  name: string;
  state: string;
};

export type BackupItem = {
  id: string;
  kind: "transition" | "daily" | "manual" | string;
  createdAt: number;
  complete: boolean;
  events: BackupEvent[];
};

export type HostProblem = {
  code: string;
  message: string;
  detail: string | null;
};

export type BackupFailure = HostProblem & {
  at: number;
};

export type NewerCopy = {
  /** The short label of the computer that wrote the newer copy. */
  ownerName: string;
  lastSeen: number;
  /** The head of that copy's audit chain. Larger is newer. */
  sequence: number;
  /** The backup that reaches the newer copy, when one exists. */
  backupId: string | null;
};

export type WriterStatus = {
  state: "free" | "own" | "foreign";
  heartbeatAt: number | null;
  lostLockAt: number | null;
  /** The short label of the computer that owns the event (MSW-271). */
  ownerName?: string | null;
  /** The copy that is ahead of this one, when the folder names it. */
  newerCopy?: NewerCopy | null;
};

export type BackupStatus = {
  folderName: string | null;
  folderError: HostProblem | null;
  lastFailure: BackupFailure | null;
  checkedAt: number;
  keepTransition: number;
  keepDaily: number;
  backups: BackupItem[];
  writer: WriterStatus;
  restoreCheck: RestoreCheck | null;
};

/** The check after a restore during an event (D-090). */
export type RestoreCheck = {
  /** `others`: the host chose "Send to the others" and some people wait. */
  state: "waiting" | "blocked" | "others" | "finished";
  backupAt: number | null;
  blockedReason: "offline" | "no_access" | "unreadable" | "partial" | "other_bot" | null;
  unreadParticipants: number;
  summary: {
    turns: number;
    files: number;
    decisions: number;
    left: number;
    at: number;
  } | null;
  summaryText: string | null;
  /** The tracks whose rebuilt latest version differs from the backup. */
  reconciliation: TrackDelta[];
};

export type RestoreSource = {
  folderName: string | null;
  backups: BackupItem[];
};

/** One audit entry that a backup does not contain (MSW-272). */
export type LossEntry = {
  eventId: string;
  kind:
    | "extension"
    | "skip"
    | "reassignment"
    | "title"
    | "seed"
    | "leave"
    | "quarantine"
    | "turn"
    | "delivery"
    | "other";
  action: string;
  at: number;
  trackCode: string | null;
  participantId: string | null;
  participantName: string | null;
  subject: string | null;
};

export type LossPerson = { userId: string; displayName: string };

/** Every change that a restore removes. Its length is the stated count. */
export type LossReport = {
  entries: LossEntry[];
  tracks: string[];
  people: LossPerson[];
};

/** A track whose rebuilt latest version differs from the backup (MSW-272). */
export type TrackDelta = {
  eventId: string;
  trackCode: string;
  direction: "ahead" | "behind";
  backupVersion: number;
  rebuiltVersion: number;
  reason: string;
  choice: "rebuilt" | "backup" | null;
};

export type RestorePreview = {
  id: string;
  kind: string;
  createdAt: number;
  appVersion: string;
  files: number;
  events: BackupEvent[];
  staleness: "none" | "same" | "older" | "newer" | "diverged";
  loss: LossReport;
};

export type RestoreDone = {
  events: BackupEvent[];
  keptPrevious: boolean;
  /** The bot sends nothing until it reads its own DMs (D-090). */
  checkPending: boolean;
};
