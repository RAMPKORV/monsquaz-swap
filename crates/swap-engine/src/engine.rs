use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{Duration as ChronoDuration, NaiveDate, Offset, TimeZone, Timelike, Utc};
use chrono_tz::Tz;
use serde::Serialize;
use swap_core::{
    AssignmentStatus, AsyncCandidate, EventState, HoleReason, Membership, ParticipantId, Readiness,
    Role, RoundKind, RoundStatus, Schedule, StateError, TrackCode, TrackSpec, TrackState,
    album_order, choose_async_offers, round_hole_reason,
};
use swap_db::{
    AssignmentRecord, AssignmentRepo, AuditRepo, AvailabilityRecord, AvailabilityRepo, CoHostRepo,
    Connection, Db, DbError, DeadlineRepo, DeliveryRepo, EventRecord, EventRepo, EventRoundRecord,
    ExpiredPairRecord, ExpiredPairRepo, ExpiryStateRecord, ExpiryStateRepo, FileRecord, FileRepo,
    FillInChainRepo, HostDecisionRecord, HostDecisionRepo, LateSeedRecord, LateSeedRepo, MetaRepo,
    OutageHoldRecord, OutageHoldRepo, OutageUndeliveredRecord, OutageUndeliveredRepo, PackRecord,
    PackRepo, ParticipantRecord, ParticipantRepo, PlanAssignmentRecord, PlanRecord, PlanRepo,
    ProcessedAttachmentRepo, RoundRepo, SeedOwnerRepo, SeenRepo, TrackCommentRecord,
    TrackCommentRepo, TrackRecord, TrackRepo, TrackTitleRecord, TrackTitleRepo, Transaction,
    TransactionBehavior, VersionFactsRecord, VersionFactsRepo,
};
use swap_files::{
    BlobStore, FileError, MODULE_EXTENSIONS, NameGuard, PolicyOverrides, StoredBlob, ValidatedFile,
    sha256_hex,
};
use thiserror::Error;

use crate::delivery::{DeliveryError, PendingDelivery, enqueue_effect, enqueue_pending};
use crate::effects::{Effect, PromptAction};
use crate::fill_in::is_fill_in_turn;
use crate::host_import::{HostImportOverride, ImportRule};
use crate::ids::{
    CommitmentInputs, RandomError, assignment_id, plan_canonical_text, plan_canonical_text_v2,
    plan_commitment, plan_commitment_v2, random_hex_128, track_code, track_code_from_secret,
};
use crate::prepare::{DeliveryPreparer, PreparedBytes};
use crate::settings::{
    EventSettings, ExpiryProtection, Mode, PackType, ReofferAfterExpiry, SettingsError,
    SkipVisibility, format_phrase,
};
use crate::status_post;

/// The author id for a note that belongs to the host. Discord user ids are
/// numeric, so no participant can have this id.
pub const HOST_COMMENT_AUTHOR: &str = "host";

#[derive(Debug, Error)]
pub enum EngineError {
    #[error(transparent)]
    Db(#[from] DbError),
    #[error(transparent)]
    File(#[from] FileError),
    #[error(transparent)]
    Store(#[from] swap_files::StoreError),
    #[error("the file could not be prepared for delivery: {0}")]
    Prepare(#[from] swap_files::PrepareError),
    #[error(transparent)]
    Schedule(#[from] swap_core::ScheduleError),
    #[error(transparent)]
    Settings(#[from] SettingsError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Delivery(#[from] DeliveryError),
    #[error(transparent)]
    State(#[from] StateError),
    #[error(transparent)]
    Random(#[from] RandomError),
    #[error("event not found: {0}")]
    EventNotFound(String),
    #[error("event already exists: {0}")]
    EventExists(String),
    #[error("the event id is not a safe identifier")]
    InvalidEventId,
    #[error("the event name is empty")]
    EmptyEventName,
    #[error("participant not found: {0}")]
    ParticipantNotFound(String),
    #[error("the event is in state {state:?}; {action} requires {expected}")]
    WrongEventState {
        action: &'static str,
        state: EventState,
        expected: &'static str,
    },
    #[error("the participant has already seeded a track")]
    AlreadySeeded,
    #[error("the participant left the event")]
    ParticipantLeft,
    #[error("participant {0} is not in the event; pick a participant from the event")]
    ParticipantNotInEvent(String),
    #[error("an account cannot be linked to itself; pick another account")]
    LinkSameAccount,
    #[error("participant {0} already has a linked account; unlink it first")]
    LinkAlreadyLinked(String),
    #[error("account {0} is already linked to another participant; unlink it first")]
    LinkAccountBusy(String),
    #[error("account {0} left or was removed; link an account that is still in the event")]
    LinkAccountOut(String),
    #[error("account {0} has no linked account; pick a participant that has one")]
    LinkNotFound(String),
    #[error("the participant must seed a track before this action")]
    NotSeeded,
    #[error(
        "participant {participant} allows {allowed} handoffs but the strict event needs {required}"
    )]
    InsufficientHandoffs {
        participant: String,
        allowed: u32,
        required: u32,
    },
    #[error("the event has no active participants")]
    NoParticipants,
    #[error("the event has no seeded tracks")]
    NoSeededTracks,
    #[error("the seed round is not open")]
    SeedRoundNotOpen,
    #[error("the seed round is closed")]
    SeedRoundClosed,
    #[error("the event needs at least {minimum} seeds; it has {seeds}")]
    SeedMinimum { seeds: usize, minimum: u32 },
    #[error("the host did not upload the required pack")]
    PackRequired,
    #[error("this event uses no starter pack")]
    PackNotUsed,
    #[error("a .{extension} file is not accepted for this pack type")]
    PackTypeRejected { extension: String },
    #[error("the pack zip has no module template")]
    PackNoModule,
    #[error("the pack zip has a .{first} module and a .{second} module")]
    PackTwoFormats { first: String, second: String },
    #[error("the pack zip cannot be opened")]
    PackZipUnreadable,
    #[error("the pack is locked and cannot be replaced")]
    PackLocked { locked_at: i64 },
    #[error("the seed round is already open")]
    PackSeedRoundOpen,
    #[error("round {round} is not open")]
    RoundNotOpen { round: u32 },
    #[error("round {round} has no deadline")]
    RoundDeadlineMissing { round: u32 },
    #[error("the late seed was not found: {0}")]
    LateSeedNotFound(String),
    #[error("the late seed is not pending")]
    LateSeedNotPending,
    #[error("the late seed cannot join this event: {0}")]
    LateSeedInfeasible(String),
    #[error("{count} late seeds wait for you. Accept or decline each late seed first")]
    LateSeedsPending { count: usize },
    #[error("the availability range is invalid")]
    InvalidAvailability,
    #[error("participant {participant} has already seen track {track}; the offer is refused")]
    SeenPairOffer { track: String, participant: String },
    #[error("participant {participant} owns track {track}; the offer is refused")]
    OwnTrackOffer { track: String, participant: String },
    #[error("a fill-in list needs at least one person")]
    FillInListEmpty,
    #[error("a fill-in list cannot name the same person twice")]
    FillInListDuplicate,
    #[error("the fill-in due time must be in the future")]
    FillInDueInPast,
    #[error("the fill-in due time is more than 14 days away")]
    FillInDueTooFar,
    #[error("the participant cannot take this fill-in: {0}")]
    FillInNotEligible(String),
    #[error("strict participation cannot honor {count} away ranges; use flexible participation")]
    AvailabilityBlocksStrict { count: usize },
    #[error("the event needs at least two active participants to schedule a round")]
    NoRounds,
    #[error("the event has no committed plan")]
    NoPlan,
    #[error("the plan commitment does not match the stored plan")]
    CommitmentMismatch,
    #[error("round {round} is outside the plan (0..{rounds})")]
    RoundOutOfRange { round: u32, rounds: u32 },
    #[error("round {round} still has active assignments")]
    RoundNotResolved { round: u32 },
    #[error("round {round} still needs a resolution for track {track}")]
    TurnUnresolved { round: u32, track: String },
    #[error("round {round} has not started")]
    PlanNotFinished { round: u32 },
    #[error("round {round} is already open or resolved")]
    RoundAlreadyOpened { round: u32 },
    #[error("round {expected} must open before round {requested}")]
    RoundOutOfOrder { expected: u32, requested: u32 },
    #[error("track {0} has no file")]
    NoFile(String),
    #[error("track {0} cannot reach the requested state")]
    TrackPath(String),
    #[error("assignment not found: {0}")]
    AssignmentNotFound(String),
    #[error("the assignment does not belong to this participant")]
    NotAssignmentOwner,
    #[error("the assignment is in state {0:?}")]
    WrongAssignmentState(AssignmentStatus),
    #[error("the offer has expired")]
    OfferExpired,
    #[error("the edit deadline has passed")]
    DeadlinePassed,
    #[error("the offer is not due yet")]
    OfferNotDue,
    #[error("the participant has no active assignment")]
    NoActiveAssignment,
    #[error("the file format changed from .{current} to .{submitted}")]
    FormatChange { current: String, submitted: String },
    #[error("the host import is refused by {rule}: {detail}")]
    HostImportRefused { rule: &'static str, detail: String },
    #[error("the file cannot be read and must be sent again: {0}")]
    HostImportUnreadable(String),
    #[error("the file passes the policy; add it without an override")]
    HostImportNotNeeded,
    #[error("the override names {named} but the file breaks {actual}")]
    HostImportRuleMismatch {
        named: &'static str,
        actual: &'static str,
    },
    #[error("the event uses .{required} files, not .{submitted}")]
    WrongTrackFormat { required: String, submitted: String },
    #[error("the reveal is blocked by {count} active assignments")]
    PendingAssignments { count: usize, ids: Vec<String> },
    #[error("the reveal package could not be built: {0}")]
    RevealZip(String),
    #[error(
        "the album is too large to attach: its ZIP is {bytes} bytes and this server accepts {limit} bytes. Add an album link, then publish again"
    )]
    AlbumTooLarge { bytes: u64, limit: u64 },
    #[error("the album link must start with http:// or https://")]
    AlbumLinkInvalid,
    #[error("you are no longer a co-host")]
    CoHostRevoked,
    #[error("{0}")]
    PersonCannotJoin(String),
    #[error("the attachment was already processed")]
    AttachmentAlreadyProcessed,
    #[error("That file is already the current version.")]
    DuplicateFile,
    #[error("an extension must be between 1 and 168 hours")]
    InvalidExtensionHours,
    /// D-110: a block covers this person in this event.
    #[error("this person is on the block list. Unblock them first.")]
    Blocked,
    /// D-110: a block for one event needs that event.
    #[error("choose the event for this block, or block the person for every event")]
    BlockNeedsEvent,
    #[error("host decision not found: {0}")]
    DecisionNotFound(String),
    #[error("the host decision is not open")]
    DecisionNotOpen,
    #[error("the host decision has an unexpected kind: {0}")]
    WrongDecisionKind(String),
    #[error("the re-offer setting does not allow a host re-offer")]
    ReofferNotAllowed,
    #[error("the participant cannot take a new offer: {0}")]
    ExpiryNotEligible(String),
    #[error("the assignment has used the maximum number of extensions")]
    ExtensionLimit,
    #[error("the assignment has no edit deadline")]
    NoDeadline,
    #[error("track not found: {0}")]
    TrackNotFound(String),
    #[error("that version is already the current basis")]
    RewindSameBasis,
    #[error("the rewind needs a reason")]
    RewindReasonEmpty,
    #[error("track {track} has no mainline version {version}")]
    RewindVersionNotFound { track: String, version: u32 },
    #[error("track {track} has no version {version}")]
    QuarantineVersionNotFound { track: String, version: u32 },
    #[error("that version is already out of the album")]
    QuarantineAlready,
    #[error("that version is not out of the album")]
    QuarantineNotActive,
    #[error("pick a reason from the list: wrong file, policy, author request, or other")]
    QuarantineReasonUnknown,
    #[error("the track title is empty")]
    EmptyTitle,
    #[error("the track title is longer than 80 characters")]
    TitleTooLong,
    #[error("only the person who last edited the track or the host can name it")]
    NotTitleHolder,
    #[error("more than one track waits for a title: {0:?}")]
    TitleTrackChoice(Vec<String>),
    #[error("the host has already named this track")]
    TitleAlreadySet,
    #[error("the comment is empty")]
    EmptyComment,
    #[error("the comment is longer than 1000 characters")]
    CommentTooLong,
    #[error("the comment kind must be comment or questionnaire")]
    InvalidCommentKind,
    #[error("the comment was not found: {0}")]
    CommentNotFound(String),
    #[error(transparent)]
    GroupSchedule(#[from] swap_core::GroupScheduleError),
    #[error("the groups do not need repair")]
    GroupRepairNotNeeded,
    #[error("the event is not in async mode")]
    NotAsyncMode,
    #[error(
        "the async event has {tracks} tracks and {people} seeded participants; expected {expected:?} songs"
    )]
    AsyncTargetMismatch {
        people: usize,
        tracks: usize,
        expected: Option<u32>,
    },
    #[error("claims per participant {claims} exceeds the {tracks} available tracks")]
    AsyncClaimTarget { claims: u32, tracks: usize },
    #[error("the comment is already redacted")]
    CommentAlreadyRedacted,
    #[error("the participant did not work on this track")]
    NotTrackContributor,
    #[error("plan cell not found: round {round} track {track}")]
    PlanCellNotFound { round: u32, track: String },
    #[error("the participant is not assigned in this round")]
    PlanParticipantNotInRound,
    #[error("the assignment did not change")]
    PlanNoChange,
    #[error("the change would give {participant} their own track {track}")]
    PlanOwnTrack { participant: String, track: String },
    #[error("the change would give {participant} track {track} twice")]
    PlanRepeat { participant: String, track: String },
    #[error("the plan changed; reload and try again")]
    PlanChanged,
    #[error("the plan is not valid: {0}")]
    PlanInvalid(String),
    /// The independent plan check refused the plan (MSW-107).
    #[error("{0}")]
    PlanBlocked(crate::plan_check::PlanBlock),
    #[error("the participant has not left the event")]
    ParticipantNotLeft,
    #[error("the participant is not removed from the event")]
    ParticipantNotRemoved,
    #[error("a restore request is already pending for this participant")]
    RestorePending,
    #[error("there is no pending restore request for this participant")]
    NoPendingRestore,
    #[error("type {0} to confirm")]
    Confirmation(&'static str),
    #[error("no restore check is waiting")]
    NoRestoreCheck,
    /// MSW-272: the host must pick one of the two versions.
    #[error("the restore has no track {0} with two versions")]
    NoTrackReconciliation(String),
    #[error("pick the rebuilt version or the backup version")]
    ChooseVersion,
    /// MSW-202: a field that the roster lock froze.
    #[error("{label} cannot change {when}.")]
    SettingsLocked {
        label: &'static str,
        when: &'static str,
    },
    #[error(
        "The event already has {planned} editing rounds. A shorter length would drop a planned round."
    )]
    RoundsBelowPlan { planned: u32 },
    /// MSW-114: the length cannot hold the phase chain of a round.
    #[error(
        "The round must last at least {min_hours} hours: the claim window. Pick {min_hours} hours to {max_hours} hours."
    )]
    RoundLengthTooShort { min_hours: i64, max_hours: i64 },
    /// MSW-114: the length is past the documented range.
    #[error(
        "The round must end within {max_hours} hours. Pick {min_hours} hours to {max_hours} hours."
    )]
    RoundLengthTooLong { min_hours: i64, max_hours: i64 },
    /// MSW-114: the named round already opened, so its deadline is fixed.
    #[error("Round {round} is open, so its length stays. Change the length from the next round.")]
    RoundLengthRoundOpen { round: u32 },
    /// MSW-279: D-033 freezes the claim and edit windows at queue start.
    #[error(
        "The async claim and edit windows lock when the queue starts. Extend one offer to give a participant more time."
    )]
    AsyncWindowLocked,
    /// MSW-279: a stopped queue sends no offers until the host acts.
    #[error("The async queue is stopped, so no offers are sent.")]
    AsyncQueueStopped,
    #[error("The mode cannot change because seeds exist.")]
    ModeHasSeeds,
    #[error("The allowlist cannot change because files are stored.")]
    FormatHasFiles,
    #[error("The starter pack type cannot change because a pack or file is stored.")]
    PackTypeHasFiles,
}

#[derive(Debug, Clone)]
pub struct JoinRequest<'a> {
    pub event_id: &'a str,
    pub user_id: &'a str,
    pub display_name: &'a str,
    pub timezone: &'a str,
    pub max_handoffs: u32,
    pub filename: &'a str,
    pub bytes: &'a [u8],
}

#[derive(Debug, Clone)]
pub struct SubmitRequest<'a> {
    pub event_id: &'a str,
    pub user_id: &'a str,
    pub filename: &'a str,
    pub bytes: &'a [u8],
}

#[derive(Debug, Clone, Copy)]
pub struct SubmissionSource<'a> {
    pub message_id: &'a str,
    pub attachment_id: &'a str,
    /// The names that the message gave for its author: the Discord display
    /// name and the user name. The scrub guards them with the stored display
    /// name (D-108).
    pub sender_names: &'a [&'a str],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JoinOutcome {
    pub track_code: String,
    pub sha256: String,
    pub original_sha256: String,
    pub effects: Vec<Effect>,
    pub held: bool,
    pub late_seed_id: Option<String>,
    pub replaced: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockOutcome {
    pub active: usize,
    pub fill_ins: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleOutcome {
    pub version: u32,
    pub rounds: u32,
    pub commitment: String,
    pub fallback: bool,
    pub gaps: u32,
    pub assignments: Vec<PlanAssignmentRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupRepairOutcome {
    pub version: u32,
    pub commitment: String,
    pub previous_sizes: Vec<u32>,
    pub sizes: Vec<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AsyncWaveOutcome {
    pub offers: usize,
    pub effects: Vec<Effect>,
    /// Ready people that the wave passed over, with the reason.
    pub skips: Vec<AsyncSkip>,
}

/// One ready participant that the queue did not offer a track this wave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsyncSkip {
    pub participant_id: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanEditCandidate {
    pub participant_id: String,
    pub participant_name: String,
    pub current_track: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartOutcome {
    pub plan_version: u32,
    pub commitment: String,
    pub effects: Vec<Effect>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenRoundOutcome {
    pub round: u32,
    pub offers: usize,
    pub effects: Vec<Effect>,
}

/// The result of a claim. The participant payload is typed: it can hold only
/// the claimant's own opaque track data (MSW-105).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimOutcome {
    pub payload: swap_core::anonymity::Participant<swap_core::ClaimPayload>,
    /// The edit deadline that the claim set.
    pub due_at: i64,
    pub effects: Vec<Effect>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmitOutcome {
    pub version: u32,
    pub sha256: String,
    pub original_sha256: String,
    pub effects: Vec<Effect>,
}

/// The result of a rewind (D-053, MSW-111). The basis version is appended as
/// a new version, so no version is deleted or replaced in place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewindOutcome {
    pub basis_version: u32,
    pub discarded_version: Option<u32>,
    pub new_version: u32,
    /// The active holder who receives the new basis again, if any.
    pub holder_id: Option<String>,
    pub round: Option<u32>,
    pub effects: Vec<Effect>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkipOutcome {
    pub status: AssignmentStatus,
    pub effects: Vec<Effect>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpireOutcome {
    pub assignment_id: String,
    pub track_code: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreditEntry {
    pub round: u32,
    pub participant_id: String,
    pub display_name: String,
    pub status: AssignmentStatus,
    pub fill_in: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackCredits {
    pub track_code: String,
    pub title: Option<String>,
    pub seed_owner: String,
    pub seed_owner_name: String,
    pub entries: Vec<CreditEntry>,
    pub comments: Vec<RevealComment>,
    /// The accounts whose version a rewind kept as extra material (D-053).
    /// The public post marks that pass as a B-side (MSW-282).
    pub bside_holders: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevealOutcome {
    pub tracks: Vec<TrackCredits>,
    pub effects: Vec<Effect>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevealPackage {
    pub event_name: String,
    pub event_state: EventState,
    pub published: bool,
    pub album: Vec<RevealTrack>,
    /// The exact channel messages that the reveal sends, in order.
    pub posts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevealTrack {
    pub position: u32,
    pub track_code: String,
    pub title: Option<String>,
    pub seed_owner_id: String,
    pub seed_owner_name: String,
    pub credits: Vec<CreditEntry>,
    pub comments: Vec<RevealComment>,
    pub versions: Vec<RevealVersion>,
    pub stats: RevealStats,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevealComment {
    pub id: String,
    pub participant_id: String,
    pub author_name: String,
    pub kind: String,
    pub body: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevealVersion {
    pub version: u32,
    pub holder_id: String,
    pub holder_name: String,
    pub role: RevealVersionRole,
    pub round: Option<u32>,
    pub file_id: String,
    pub extension: String,
    pub created_at: i64,
    pub playable: bool,
    pub final_version: bool,
    /// True for a version that a rewind replaced. The reveal keeps it as
    /// credited extra material (a B-side).
    pub extra_material: bool,
    /// True when the host imported this version with an explicit override
    /// (MSW-118). The credit still belongs to the participant.
    pub imported_by_host: bool,
    /// What this version holds and what its editor changed (D-102). It is
    /// host-only until the reveal (D-100).
    pub summary: Option<crate::round_summary::ChangeSummary>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RevealVersionRole {
    Seed,
    Edit,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RevealStats {
    pub edits: u32,
    pub fill_ins: u32,
    pub skips: u32,
    pub contributors: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DeadlineReport {
    pub overdue: usize,
    pub reminders: usize,
    pub decisions: usize,
    pub expired_offers: usize,
    /// Claimed async turns that the tick resolved as seen (MSW-280).
    pub missed_edits: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtensionStatus {
    Approved,
    PendingHost,
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtensionOutcome {
    pub status: ExtensionStatus,
    pub due_at: Option<i64>,
    pub decision_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeadlineDecisionOutcome {
    pub action: String,
    pub due_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventStatus {
    pub event_id: String,
    pub state: EventState,
    pub rounds: u32,
    pub total_rounds: u32,
    pub seed_round_open: bool,
    pub committed: bool,
    pub active_assignments: usize,
    pub submitted_assignments: usize,
    /// The fill-in turns that the next classic round waits on.
    pub waiting_fill_ins: Vec<crate::fill_in::WaitingFillIn>,
}

pub fn create_event(
    db: &Db,
    id: &str,
    name: &str,
    seed: u64,
    settings: &EventSettings,
    now: i64,
) -> Result<(), EngineError> {
    create_event_with_secret(db, id, name, seed, settings, None, now)
}

/// Create an event with a caller-supplied 128-bit secret. Tests use a fixed
/// secret to keep a plan reproducible. Production uses a random secret.
pub fn create_event_with_secret(
    db: &Db,
    id: &str,
    name: &str,
    seed: u64,
    settings: &EventSettings,
    secret_hex: Option<&str>,
    now: i64,
) -> Result<(), EngineError> {
    let transaction = begin(db)?;
    create_event_in(&transaction, id, name, seed, settings, secret_hex, now)?;
    commit(transaction)
}

/// Create an event inside the caller's transaction, so the host can add its
/// audit entry and the current-event mark in the same commit (MSW-147).
pub fn create_event_in(
    conn: &Connection,
    id: &str,
    name: &str,
    seed: u64,
    settings: &EventSettings,
    secret_hex: Option<&str>,
    now: i64,
) -> Result<(), EngineError> {
    if !is_safe_id(id) {
        return Err(EngineError::InvalidEventId);
    }
    if name.trim().is_empty() {
        return Err(EngineError::EmptyEventName);
    }
    settings.validate()?;
    if EventRepo::get(conn, id)?.is_some() {
        return Err(EngineError::EventExists(id.to_string()));
    }
    // Generate the secret before the first write, so a random failure leaves
    // no event without a secret.
    let generated_secret;
    let secret = match secret_hex {
        Some(secret) => secret,
        None => {
            generated_secret = random_hex_128()?;
            generated_secret.as_str()
        }
    };
    EventRepo::insert(
        conn,
        &EventRecord {
            id: id.to_string(),
            name: name.trim().to_string(),
            state: EventState::Draft,
            seed,
            settings_json: serde_json::to_string(settings)?,
            created_at: now,
            updated_at: now,
        },
    )?;
    EventRepo::set_secret_hex(conn, id, secret)?;
    EventRepo::set_round_model(conn, id, 1)?;
    Ok(())
}

pub fn signup(
    db: &Db,
    event_id: &str,
    user_id: &str,
    display_name: &str,
    timezone: &str,
    max_handoffs: u32,
    now: i64,
) -> Result<(), EngineError> {
    // D-110: a blocked person cannot sign up.
    if crate::blocks::is_blocked(db.conn(), event_id, user_id)? {
        return Err(EngineError::Blocked);
    }
    let event = load_event(db, event_id)?;
    require_seed_state(&event, "signup")?;
    let transaction = begin(db)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    require_seed_state(&current, "signup")?;
    if let Some(mut existing) = ParticipantRepo::get(&transaction, event_id, user_id)? {
        match existing.membership {
            Membership::SignedUp => {
                existing.display_name = display_name.to_string();
                existing.timezone = timezone.to_string();
                existing.max_handoffs = max_handoffs;
                existing.updated_at = now;
                ParticipantRepo::upsert(&transaction, &existing)?;
                commit(transaction)?;
                status_post::refresh_quietly(db, event_id, None, now);
                return Ok(());
            }
            Membership::Seeded | Membership::Active => return Err(EngineError::AlreadySeeded),
            Membership::Left | Membership::Removed => return Err(EngineError::ParticipantLeft),
        }
    }
    ParticipantRepo::upsert(
        &transaction,
        &ParticipantRecord {
            event_id: event_id.to_string(),
            user_id: user_id.to_string(),
            display_name: display_name.to_string(),
            role: Role::Participant,
            membership: Membership::SignedUp,
            readiness: Readiness::Ready,
            timezone: timezone.to_string(),
            max_handoffs,
            created_at: now,
            updated_at: now,
        },
    )?;
    commit(transaction)?;
    status_post::refresh_quietly(db, event_id, None, now);
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackOutcome {
    pub id: String,
    pub sha256: String,
    pub size: u64,
    /// The format of a module template starter file (D-087).
    pub track_format: Option<String>,
}

/// The file extensions that each pack type accepts (D-044, D-087).
fn pack_extensions(pack_type: PackType) -> &'static [&'static str] {
    match pack_type {
        PackType::TemplateSamples => {
            &["zip", "it", "mptm", "xm", "mod", "s3m", "mtm", "669", "far"]
        }
        PackType::SamplesOnly => &["zip"],
        PackType::ReferenceTrack => &[
            "it", "mptm", "xm", "mod", "s3m", "mtm", "669", "far", "wav", "flac", "mp3", "ogg",
        ],
        PackType::None => &[],
    }
}

/// The lower-case extension of a pack file name, or an empty string.
fn pack_extension(filename: &str) -> String {
    filename
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default()
}

/// The distinct module formats inside a zip, in the order that they appear.
/// A template pack holds one module format (D-087).
fn zip_module_formats(bytes: &[u8]) -> Result<Vec<String>, EngineError> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .map_err(|_| EngineError::PackZipUnreadable)?;
    let mut formats: Vec<String> = Vec::new();
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|_| EngineError::PackZipUnreadable)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry
            .name()
            .map_err(|_| EngineError::PackZipUnreadable)?
            .to_string();
        let extension = pack_extension(&name);
        if MODULE_EXTENSIONS.contains(&extension.as_str()) && !formats.contains(&extension) {
            formats.push(extension);
        }
    }
    Ok(formats)
}

/// Upload or replace the starter pack before Round 1 opens. The bytes stay in the
/// local content store. The UI receives the opaque pack id and the hash, never
/// the bytes or an absolute path.
pub fn upload_pack(
    db: &Db,
    store: &BlobStore,
    event_id: &str,
    filename: &str,
    bytes: &[u8],
    now: i64,
) -> Result<PackOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    let settings = parse_settings(&event)?;
    let pack_type = settings.pack_type();
    if pack_type == PackType::None {
        return Err(EngineError::PackNotUsed);
    }
    if bytes.is_empty() {
        return Err(EngineError::File(FileError::Empty));
    }
    if bytes.len() as u64 > swap_files::DEFAULT_MAX_SIZE {
        return Err(EngineError::File(FileError::TooLarge {
            size: bytes.len() as u64,
            max: swap_files::DEFAULT_MAX_SIZE,
        }));
    }
    let extension = pack_extension(filename);
    if !pack_extensions(pack_type).contains(&extension.as_str()) {
        return Err(EngineError::PackTypeRejected { extension });
    }
    // D-087: the template starter file sets the one track format. A samples
    // or reference pack leaves the saved file types in place.
    let track_format = if pack_type == PackType::TemplateSamples {
        if extension == "zip" {
            let formats = zip_module_formats(bytes)?;
            if formats.is_empty() {
                return Err(EngineError::PackNoModule);
            }
            if formats.len() > 1 {
                return Err(EngineError::PackTwoFormats {
                    first: formats[0].clone(),
                    second: formats[1].clone(),
                });
            }
            formats.into_iter().next()
        } else {
            Some(extension.clone())
        }
    } else {
        None
    };
    if let Some(pack) = PackRepo::get_for_event(db.conn(), event_id)?
        && let Some(locked_at) = pack.locked_at
    {
        return Err(EngineError::PackLocked { locked_at });
    }
    if event.state != EventState::Draft {
        return Err(EngineError::PackSeedRoundOpen);
    }
    let blob = store.store(bytes)?;
    let id = format!("p{}", &blob.sha256[..16]);
    let transaction = begin(db)?;
    PackRepo::delete_for_event(&transaction, event_id)?;
    let mut updated = settings;
    updated.track_format = track_format.clone();
    EventRepo::set_setup(
        &transaction,
        event_id,
        &event.name,
        &serde_json::to_string(&updated)?,
        now,
    )?;
    PackRepo::insert(
        &transaction,
        &PackRecord {
            id: id.clone(),
            event_id: event_id.to_string(),
            filename: filename.to_string(),
            sha256: blob.sha256.clone(),
            size: blob.size,
            storage_path: blob.relative_path.clone(),
            created_at: now,
            locked_at: None,
        },
    )?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Pack uploaded",
        Some(&id),
        &serde_json::json!({
            "filename": filename,
            "sha256": blob.sha256,
            "size": blob.size,
            "trackFormat": track_format,
        })
        .to_string(),
    )?;
    commit(transaction)?;
    Ok(PackOutcome {
        id,
        sha256: blob.sha256,
        size: blob.size,
        track_format,
    })
}

/// The pack that the event uses. A no-pack event has none, even when an old
/// upload is still stored (D-044).
pub(crate) fn event_pack(
    conn: &Connection,
    event_id: &str,
) -> Result<Option<PackRecord>, EngineError> {
    let event = EventRepo::get(conn, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if parse_settings(&event)?.pack_type() == PackType::None {
        return Ok(None);
    }
    Ok(PackRepo::get_for_event(conn, event_id)?)
}

/// The file formats that a seed may use, as one phrase: `.it`, `.it or .xm`,
/// or `.it, .xm, or .mod`.
fn format_list(extensions: &[String]) -> String {
    match extensions {
        [] => "a tracker module".to_string(),
        [only] => format!(".{only}"),
        [first, second] => format!(".{first} or .{second}"),
        rest => {
            let (last, earlier) = rest.split_last().expect("the list has a last item");
            let earlier = earlier
                .iter()
                .map(|extension| format!(".{extension}"))
                .collect::<Vec<_>>()
                .join(", ");
            format!("{earlier}, or .{last}")
        }
    }
}

/// The caption of the pack DM. A first-timer reads the job in order: open the
/// zip, make a track, export it in one named format, send that file. A
/// reference track asks for its style, not its audio. The seed deadline is
/// only a future action while it is in the future.
pub(crate) fn pack_caption(
    pack_type: PackType,
    filename: &str,
    deadline_at: i64,
    now: i64,
    extensions: &[String],
) -> String {
    let send = if deadline_at > now {
        format!("Send the file here before <t:{deadline_at}:f>, not the zip.")
    } else {
        "Send the file here, not the zip. The seed deadline has passed. The host reviews late seeds."
            .to_string()
    };
    pack_steps(pack_type, filename, extensions, &send)
}

/// The pack caption for a person a host adds mid-event (MSW-260). The steps
/// are the same as a signup reads; step 3 waits for the track the host gives
/// them, so nothing asks them for a seed.
pub(crate) fn fill_in_pack_caption(
    pack_type: PackType,
    filename: &str,
    extensions: &[String],
) -> String {
    pack_steps(
        pack_type,
        filename,
        extensions,
        "Send the file here, not the zip, when your track arrives.",
    )
}

/// The pack message that the setup review previews, before a seed deadline
/// exists. The same builder as the delivered pack, so the preview cannot drift.
pub fn pack_preview(pack_type: PackType, filename: &str, extensions: &[String]) -> Option<String> {
    if pack_type == PackType::None {
        return None;
    }
    Some(pack_steps(
        pack_type,
        filename,
        extensions,
        "Send the file here before the seed deadline, not the zip.",
    ))
}

/// The three pack steps. Every pack type reads the same order: get the
/// material, make one or two minutes, export it once and send that file, never
/// the zip. The caller owns the send sentence: a signup sends a seed, a person
/// a host adds waits for a track (MSW-260).
fn pack_steps(pack_type: PackType, filename: &str, extensions: &[String], send: &str) -> String {
    let formats = format_list(extensions);
    let tracker = "Use a computer with a tracker (free: OpenMPT). Get OpenMPT at openmpt.org. A tracker is a music app that edits these files.";
    let length = "Make one or two minutes of music. An unfinished idea is fine.";
    let name_rule = crate::copy::NAME_RULE;
    match pack_type {
        PackType::ReferenceTrack => format!(
            "Reference track {filename}. {tracker}\n1. Listen to the reference track. Do not use its audio.\n2. Make one or two minutes of music in its style. An unfinished idea is fine.\n3. Export it as {formats}. {send}\n{name_rule}"
        ),
        PackType::SamplesOnly => format!(
            "Starter pack {filename}. {tracker}\n1. Make a new song in OpenMPT, then load the samples into its instrument list.\n2. {length}\n3. Export it as {formats}. {send}\n{name_rule}"
        ),
        PackType::None => send.to_string(),
        PackType::TemplateSamples => {
            let template = if pack_extension(filename) == "zip" {
                "Open the zip and load the template in OpenMPT."
            } else {
                "Load the template module in OpenMPT."
            };
            format!(
                "Starter pack {filename}. {tracker}\n1. {template}\n2. {length}\n3. Export it as {formats}. {send}\n{name_rule}"
            )
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedOpenOutcome {
    pub deadline_at: i64,
    pub pack_id: Option<String>,
    pub effects: Vec<Effect>,
}

/// Open Round 1, the seed round. The host must upload the required pack and
/// set the seed deadline before this action. The event moves from Draft to
/// Signup.
pub fn open_seed_round(
    db: &Db,
    event_id: &str,
    deadline_at: i64,
    channel_id: Option<&str>,
    now: i64,
) -> Result<SeedOpenOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_state(&event, EventState::Draft, "seed round open", "draft")?;
    let settings = parse_settings(&event)?;
    if deadline_at <= now {
        return Err(EngineError::SeedRoundNotOpen);
    }
    let pack = event_pack(db.conn(), event_id)?;
    if settings.requires_pack() && pack.is_none() {
        return Err(EngineError::PackRequired);
    }

    let transaction = begin_transition(db, event_id)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if current.state != EventState::Draft {
        return Err(EngineError::WrongEventState {
            action: "seed round open",
            state: current.state,
            expected: "draft",
        });
    }
    if let Some(existing) = RoundRepo::get(&transaction, event_id, 1)?
        && existing.status == RoundStatus::Open
    {
        return Err(EngineError::SeedRoundNotOpen);
    }
    RoundRepo::insert(
        &transaction,
        &EventRoundRecord {
            event_id: event_id.to_string(),
            round_no: 1,
            kind: RoundKind::Seed,
            status: RoundStatus::Open,
            opened_at: Some(now),
            closed_at: None,
            deadline_at: Some(deadline_at),
            original_deadline_at: Some(deadline_at),
            final_round: false,
            deadline_moves: 0,
        },
    )?;
    if let Some(pack) = &pack {
        PackRepo::lock(&transaction, event_id, now)?;
        let participants = ParticipantRepo::list_for_event(&transaction, event_id)?;
        for participant in participants.iter().filter(|participant| {
            matches!(
                participant.membership,
                Membership::SignedUp | Membership::Seeded
            )
        }) {
            enqueue_pending(
                &transaction,
                event_id,
                &PendingDelivery::Pack {
                    user_id: participant.user_id.clone(),
                    filename: pack.filename.clone(),
                    sha256: pack.sha256.clone(),
                    caption: pack_caption(
                        settings.pack_type(),
                        &pack.filename,
                        deadline_at,
                        now,
                        &settings.track_extensions(),
                    ),
                },
                now,
            )?;
        }
    }
    EventRepo::set_state(&transaction, event_id, EventState::Signup, now)?;
    EventRepo::set_seed_round_closed_at(&transaction, event_id, None)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        if settings.mode == Mode::Async {
            "Seed intake opened"
        } else {
            "Seed round opened"
        },
        None,
        &serde_json::json!({
            "round": 1,
            "deadlineAt": deadline_at,
            "packId": pack.as_ref().map(|pack| pack.id.clone()),
        })
        .to_string(),
    )?;
    let mut effects = Vec::new();
    if let Some(channel_id) = channel_id.filter(|channel| !channel.trim().is_empty()) {
        let pack_line = pack
            .as_ref()
            .map(|pack| format!(" Pack: {}.", pack.filename))
            .unwrap_or_default();
        let instruction = match (settings.pack_type(), pack.is_some()) {
            (PackType::None, _) | (_, false) => {
                "Run /swap join in this server. Then make one track and send it to the bot in a direct message"
            }
            (PackType::TemplateSamples, true) => {
                "Run /swap join in this server. The bot sends your starter pack in a DM. Make one track from the pack and send it to the bot in a direct message"
            }
            (PackType::SamplesOnly, true) => {
                "Run /swap join in this server. The bot sends the starter samples in a DM. Make one track with them and send it to the bot in a direct message"
            }
            (PackType::ReferenceTrack, true) => {
                "Run /swap join in this server. The bot sends the reference track in a DM. Make one track in its style and send it to the bot in a direct message"
            }
        };
        let audio_line = if settings.pack_type() == PackType::ReferenceTrack && pack.is_some() {
            " Do not use its audio."
        } else {
            ""
        };
        let format_line = match settings.track_extensions().as_slice() {
            [only] => format!(" Use {}.", format_phrase(only)),
            _ => String::new(),
        };
        let opening = if settings.mode == Mode::Async {
            "Seed intake is open."
        } else {
            "Round 1 is open."
        };
        effects.push(Effect::Channel {
            channel_id: channel_id.to_string(),
            content: format!(
                "{opening} {instruction}{format_line} before <t:{deadline_at}:f>.{audio_line}{pack_line}"
            ),
        });
        for effect in &effects {
            enqueue_effect(&transaction, event_id, effect, now)?;
        }
    }
    commit(transaction)?;
    status_post::refresh_quietly(db, event_id, channel_id, now);
    Ok(SeedOpenOutcome {
        deadline_at,
        pack_id: pack.map(|pack| pack.id),
        effects,
    })
}

/// Extend the seed deadline while Round 1 is open.
pub fn extend_seed_deadline(
    db: &Db,
    event_id: &str,
    deadline_at: i64,
    now: i64,
) -> Result<i64, EngineError> {
    let event = load_event(db, event_id)?;
    require_state(&event, EventState::Signup, "seed deadline move", "signup")?;
    if deadline_at <= now {
        return Err(EngineError::SeedRoundNotOpen);
    }
    let transaction = begin(db)?;
    let round = RoundRepo::get(&transaction, event_id, 1)?.ok_or(EngineError::SeedRoundNotOpen)?;
    if round.status != RoundStatus::Open || round.kind != RoundKind::Seed {
        return Err(EngineError::SeedRoundClosed);
    }
    RoundRepo::set_deadline(&transaction, event_id, 1, deadline_at)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Seed deadline moved",
        None,
        &serde_json::json!({ "oldDeadlineAt": round.deadline_at, "newDeadlineAt": deadline_at })
            .to_string(),
    )?;
    // MSW-298: every seed DM froze the old deadline, and a pack that is
    // already in the outbox carries the old caption. The people who joined
    // hear the new one in their own DM, so no participant keeps a stale time.
    let participants = ParticipantRepo::list_for_event(&transaction, event_id)?;
    for participant in participants.iter().filter(|participant| {
        matches!(
            participant.membership,
            Membership::SignedUp | Membership::Seeded | Membership::Active
        ) && participant.role == Role::Participant
    }) {
        let seeded = matches!(
            participant.membership,
            Membership::Seeded | Membership::Active
        );
        enqueue_effect(
            &transaction,
            event_id,
            &Effect::Dm {
                user_id: participant.user_id.clone(),
                content: if seeded {
                    format!(
                        "The seed deadline moved to <t:{deadline_at}:f>. Your seed is in; you can send a new file before then."
                    )
                } else {
                    format!(
                        "The seed deadline moved. Send one track file in this DM before <t:{deadline_at}:f>."
                    )
                },
            },
            now,
        )?;
    }
    commit(transaction)?;
    Ok(deadline_at)
}

/// Reopen Round 1 before the schedule starts. Draft plans are void. Existing
/// seeds stay. The host sets a new deadline.
pub fn reopen_seed_round(
    db: &Db,
    event_id: &str,
    deadline_at: i64,
    now: i64,
) -> Result<(), EngineError> {
    let event = load_event(db, event_id)?;
    let settings = parse_settings(&event)?;
    require_state(
        &event,
        EventState::ScheduleReview,
        "seed round reopen",
        "schedule review",
    )?;
    if deadline_at <= now {
        return Err(EngineError::SeedRoundNotOpen);
    }
    if !AssignmentRepo::list_active(db.conn(), event_id)?.is_empty() {
        return Err(EngineError::RoundNotResolved { round: 1 });
    }
    let transaction = begin_transition(db, event_id)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if current.state != EventState::ScheduleReview {
        return Err(EngineError::WrongEventState {
            action: "seed round reopen",
            state: current.state,
            expected: "schedule review",
        });
    }
    if let Some(plan) = PlanRepo::latest(&transaction, event_id)? {
        PlanRepo::void(&transaction, event_id, plan.version, now)?;
    }
    let participants = ParticipantRepo::list_for_event(&transaction, event_id)?;
    for mut participant in participants {
        if participant.membership != Membership::Active {
            continue;
        }
        participant.membership = if participant.role == Role::FillIn {
            Membership::SignedUp
        } else {
            Membership::Seeded
        };
        participant.updated_at = now;
        ParticipantRepo::upsert(&transaction, &participant)?;
    }
    let round = RoundRepo::get(&transaction, event_id, 1)?.ok_or(EngineError::SeedRoundNotOpen)?;
    if round.status == RoundStatus::Closed {
        RoundRepo::set_status(&transaction, event_id, 1, RoundStatus::Open, now)?;
    }
    RoundRepo::set_deadline(&transaction, event_id, 1, deadline_at)?;
    EventRepo::set_state(&transaction, event_id, EventState::Signup, now)?;
    EventRepo::set_seed_round_closed_at(&transaction, event_id, None)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        if settings.mode == Mode::Async {
            "Seed intake reopened"
        } else {
            "Seed round reopened"
        },
        None,
        &serde_json::json!({ "oldDeadlineAt": round.deadline_at, "newDeadlineAt": deadline_at })
            .to_string(),
    )?;
    commit(transaction)?;
    Ok(())
}

/// The host adds a person with a seed file on their behalf. This works in
/// Draft, in an open seed round, and before an async queue starts. It does not
/// use the participant join path, so the audit names the host.
pub fn add_seeded_person_as(
    db: &Db,
    store: &BlobStore,
    preparer: &dyn DeliveryPreparer,
    request: &JoinRequest<'_>,
    now: i64,
) -> Result<JoinOutcome, EngineError> {
    if crate::blocks::is_blocked(db.conn(), request.event_id, request.user_id)? {
        return Err(EngineError::Blocked);
    }
    let event = load_event(db, request.event_id)?;
    let settings = parse_settings(&event)?;
    let paused_signup = event.state == EventState::Paused
        && MetaRepo::get(db.conn(), &pause_key(request.event_id))?
            .and_then(|raw| serde_json::from_str::<PauseRecord>(&raw).ok())
            .is_some_and(|record| record.previous_state == EventState::Signup);
    let allowed = match event.state {
        EventState::Draft | EventState::Signup => true,
        EventState::ScheduleReview => settings.mode == crate::settings::Mode::Async,
        EventState::Paused => paused_signup,
        _ => false,
    };
    if !allowed {
        return Err(EngineError::WrongEventState {
            action: "add a seeded person",
            state: event.state,
            expected: "draft, signup, schedule review for a queue event, or a paused signup",
        });
    }
    if event.state == EventState::Signup {
        let round =
            RoundRepo::get(db.conn(), request.event_id, 1)?.ok_or(EngineError::SeedRoundNotOpen)?;
        if round.status != RoundStatus::Open {
            return Err(EngineError::SeedRoundClosed);
        }
    }
    let existing = ParticipantRepo::get(db.conn(), request.event_id, request.user_id)?;
    if let Some(existing) = &existing {
        match existing.membership {
            Membership::Left | Membership::Removed => return Err(EngineError::ParticipantLeft),
            // A signed-up person may receive a host-added seed before joining
            // closes. A seeded or active person already has one.
            Membership::SignedUp => {}
            _ => return Err(EngineError::AlreadySeeded),
        }
    }
    let tracks = TrackRepo::list_for_event(db.conn(), request.event_id)?;
    if tracks.iter().any(|track| track.owner_id == request.user_id) {
        return Err(EngineError::AlreadySeeded);
    }
    require_track_format(&settings, request.filename)?;
    let validated = settings
        .file_policy()
        .validate(request.filename, request.bytes)?;
    let guard = NameGuard::for_sender(std::iter::once(request.display_name));
    let prepared = preparer.prepare(request.bytes, validated.kind, &validated.extension, &guard)?;
    let original_blob = store.store(request.bytes)?;
    let delivery_blob = if prepared.delivery == request.bytes {
        original_blob.clone()
    } else {
        store.store(&prepared.delivery)?
    };
    store_facts(db, request.event_id, &delivery_blob, &prepared, now)?;
    let pending: Vec<String> = LateSeedRepo::list_pending(db.conn(), request.event_id)?
        .into_iter()
        .map(|seed| seed.track_code)
        .collect();
    let secret_hex = EventRepo::secret_hex(db.conn(), request.event_id)?;
    let code = unique_track_code(&tracks, &pending, event.seed, secret_hex.as_deref());
    let mut file = file_record(
        request.event_id,
        &code,
        1,
        request.user_id,
        &validated,
        StoredVersion {
            delivery: &delivery_blob,
            original: &original_blob,
            prepared: &prepared,
        },
        now,
    );
    file.source = "host_added".to_string();
    let membership = if settings.mode == crate::settings::Mode::Async {
        Membership::Active
    } else {
        Membership::Seeded
    };
    let next = match event.state {
        EventState::Draft => "Joining has not opened yet.",
        EventState::ScheduleReview => "The host starts the queue when the intake is ready.",
        _ if settings.mode == crate::settings::Mode::Async => {
            "The host closes joining, then the queue starts."
        }
        _ => "The host closes joining, builds the schedule, and opens Round 2.",
    };
    let can_change = crate::preferences::picks_tracks(&settings)
        && request.max_handoffs > crate::preferences::minimum_tracks(&settings);
    let cap = if crate::preferences::picks_tracks(&settings) {
        crate::delivery::change_limit_line(request.max_handoffs, can_change)
    } else {
        "The host sets how many tracks you claim. A claim is one track you take when it is offered."
            .to_string()
    };
    let receipt = format!(
        "The host added you to {}. Your seed is in for track {code}. {next}\n{cap}\n{}\n{}\n{}",
        event.name,
        crate::copy::NAME_RULE,
        crate::copy::join_rules(settings.schedule_visibility.as_deref() == Some("Open")),
        crate::copy::second_account_rule()
    );
    let transaction = begin(db)?;
    ParticipantRepo::upsert(
        &transaction,
        &ParticipantRecord {
            event_id: request.event_id.to_string(),
            user_id: request.user_id.to_string(),
            display_name: request.display_name.to_string(),
            role: Role::Participant,
            membership,
            // A signed-up person keeps the timezone, readiness, cap, and join
            // time that they already chose. Only a new row takes the defaults.
            readiness: existing
                .as_ref()
                .map(|person| person.readiness)
                .unwrap_or(Readiness::Ready),
            timezone: existing
                .as_ref()
                .map(|person| person.timezone.clone())
                .unwrap_or_else(|| request.timezone.to_string()),
            max_handoffs: existing
                .as_ref()
                .map(|person| person.max_handoffs)
                .unwrap_or(request.max_handoffs),
            created_at: existing
                .as_ref()
                .map(|person| person.created_at)
                .unwrap_or(now),
            updated_at: now,
        },
    )?;
    TrackRepo::insert(
        &transaction,
        &TrackRecord {
            event_id: request.event_id.to_string(),
            code: code.clone(),
            owner_id: request.user_id.to_string(),
            state: TrackState::Seeded,
            created_at: now,
        },
    )?;
    FileRepo::insert(&transaction, &file)?;
    AuditRepo::insert(
        &transaction,
        request.event_id,
        now,
        "Host",
        "Seed added for participant",
        Some(request.display_name),
        &serde_json::json!({
            "participantId": request.user_id,
            "trackCode": code,
            "sha256": delivery_blob.sha256,
            "onBehalf": true,
        })
        .to_string(),
    )?;
    enqueue_effect(
        &transaction,
        request.event_id,
        &Effect::Dm {
            user_id: request.user_id.to_string(),
            content: receipt,
        },
        now,
    )?;
    if let Some(pack) = event_pack(&transaction, request.event_id)? {
        let deadline = RoundRepo::get(&transaction, request.event_id, 1)?
            .and_then(|round| round.deadline_at)
            .unwrap_or(now);
        let caption = if deadline > now {
            pack_caption(
                settings.pack_type(),
                &pack.filename,
                deadline,
                now,
                &settings.track_extensions(),
            )
        } else {
            format!(
                "Starter pack {}. The host opens joining later.",
                pack.filename
            )
        };
        enqueue_pending(
            &transaction,
            request.event_id,
            &PendingDelivery::Pack {
                user_id: request.user_id.to_string(),
                filename: pack.filename.clone(),
                sha256: pack.sha256.clone(),
                caption,
            },
            now,
        )?;
    }
    commit(transaction)?;
    status_post::refresh_quietly(db, request.event_id, None, now);
    Ok(JoinOutcome {
        track_code: code,
        sha256: delivery_blob.sha256,
        original_sha256: original_blob.sha256,
        effects: Vec::new(),
        held: false,
        late_seed_id: None,
        replaced: false,
    })
}

pub fn join_with_seed(
    db: &Db,
    store: &BlobStore,
    preparer: &dyn DeliveryPreparer,
    request: &JoinRequest<'_>,
    now: i64,
) -> Result<JoinOutcome, EngineError> {
    join_with_seed_from(db, store, preparer, request, &[], now)
}

/// The seed intake with the names that the message gave for its author. The
/// scrub guards them with the display name of the request (D-108).
pub fn join_with_seed_from(
    db: &Db,
    store: &BlobStore,
    preparer: &dyn DeliveryPreparer,
    request: &JoinRequest<'_>,
    sender_names: &[&str],
    now: i64,
) -> Result<JoinOutcome, EngineError> {
    // D-110: a blocked person stores no seed. The check comes first, so the
    // file is never prepared or written.
    if crate::blocks::is_blocked(db.conn(), request.event_id, request.user_id)? {
        return Err(EngineError::Blocked);
    }
    let event = load_event(db, request.event_id)?;
    let settings = parse_settings(&event)?;
    // An active async event with late seeds on holds a new seed for the host
    // (D-044, MSW-091).
    let async_late = takes_async_late_seeds(&event, &settings);
    // D-055: a pause freezes the clock, not the seed round. A seed still
    // arrives while the paused event was in signup.
    let paused_signup = event.state == EventState::Paused
        && MetaRepo::get(db.conn(), &pause_key(request.event_id))?
            .and_then(|raw| serde_json::from_str::<PauseRecord>(&raw).ok())
            .is_some_and(|record| record.previous_state == EventState::Signup);
    if !async_late && event.state != EventState::Signup && !paused_signup {
        require_state(&event, EventState::Signup, "joining", "signup")?;
    }
    require_track_format(&settings, request.filename)?;
    let validated = settings
        .file_policy()
        .validate(request.filename, request.bytes)?;
    let mut seed_deadline = None;
    let late = if async_late {
        true
    } else {
        let round =
            RoundRepo::get(db.conn(), request.event_id, 1)?.ok_or(EngineError::SeedRoundNotOpen)?;
        if round.status != RoundStatus::Open {
            return Err(EngineError::SeedRoundClosed);
        }
        seed_deadline = round.deadline_at;
        now > round.deadline_at.ok_or(EngineError::SeedRoundNotOpen)?
    };
    let secret_hex = EventRepo::secret_hex(db.conn(), request.event_id)?;

    let existing = ParticipantRepo::get(db.conn(), request.event_id, request.user_id)?;
    if let Some(existing) = &existing
        && matches!(existing.membership, Membership::Left | Membership::Removed)
    {
        return Err(EngineError::ParticipantLeft);
    }

    let tracks = TrackRepo::list_for_event(db.conn(), request.event_id)?;
    let owned = tracks
        .iter()
        .find(|track| track.owner_id == request.user_id)
        .cloned();
    if owned.is_some() && late {
        return Err(EngineError::SeedRoundClosed);
    }
    if async_late && existing.is_some() {
        return Err(EngineError::AlreadySeeded);
    }

    let guard = NameGuard::for_sender(
        std::iter::once(request.display_name).chain(sender_names.iter().copied()),
    );
    let prepared = preparer.prepare(request.bytes, validated.kind, &validated.extension, &guard)?;
    let original_blob = store.store(request.bytes)?;
    let delivery_blob = if prepared.delivery == request.bytes {
        original_blob.clone()
    } else {
        store.store(&prepared.delivery)?
    };
    store_facts(db, request.event_id, &delivery_blob, &prepared, now)?;

    if let Some(track) = owned {
        let file = file_record(
            request.event_id,
            &track.code,
            1,
            request.user_id,
            &validated,
            StoredVersion {
                delivery: &delivery_blob,
                original: &original_blob,
                prepared: &prepared,
            },
            now,
        );
        let receipt = Effect::Dm {
            user_id: request.user_id.to_string(),
            content: format!(
                "Seed replaced for track {}. The newest file before the seed deadline counts.",
                track.code
            ),
        };
        let transaction = begin(db)?;
        let current = EventRepo::get(&transaction, request.event_id)?
            .ok_or_else(|| EngineError::EventNotFound(request.event_id.to_string()))?;
        if current.state != EventState::Signup {
            return Err(EngineError::WrongEventState {
                action: "seed replacement",
                state: current.state,
                expected: "signup",
            });
        }
        let current_round = RoundRepo::get(&transaction, request.event_id, 1)?
            .ok_or(EngineError::SeedRoundNotOpen)?;
        if current_round.status != RoundStatus::Open
            || current_round
                .deadline_at
                .is_some_and(|deadline| now > deadline)
        {
            return Err(EngineError::SeedRoundClosed);
        }
        if !FileRepo::replace_v1(&transaction, request.event_id, &track.code, &file)? {
            return Err(EngineError::NoFile(track.code.clone()));
        }
        AuditRepo::insert(
            &transaction,
            request.event_id,
            now,
            "Participant",
            "Seed replaced",
            Some(&track.code),
            &serde_json::json!({ "userId": request.user_id, "sha256": original_blob.sha256 })
                .to_string(),
        )?;
        enqueue_effect(&transaction, request.event_id, &receipt, now)?;
        commit(transaction)?;
        status_post::refresh_quietly(db, request.event_id, None, now);
        return Ok(JoinOutcome {
            track_code: track.code,
            sha256: delivery_blob.sha256,
            original_sha256: original_blob.sha256,
            effects: vec![receipt],
            held: false,
            late_seed_id: None,
            replaced: true,
        });
    }

    let pending: Vec<String> = LateSeedRepo::list_pending(db.conn(), request.event_id)?
        .into_iter()
        .map(|seed| seed.track_code)
        .collect();
    let code = unique_track_code(&tracks, &pending, event.seed, secret_hex.as_deref());
    let file = file_record(
        request.event_id,
        &code,
        1,
        request.user_id,
        &validated,
        StoredVersion {
            delivery: &delivery_blob,
            original: &original_blob,
            prepared: &prepared,
        },
        now,
    );

    if late {
        let late_id = format!(
            "l{}",
            &swap_files::sha256_hex(format!("msw-late-seed:{now}:{}", request.user_id).as_bytes())
                [..16]
        );
        let arrived = if async_late {
            "after the event started"
        } else {
            "after the deadline"
        };
        let receipt = Effect::Dm {
            user_id: request.user_id.to_string(),
            content: format!(
                "Your seed for track {code} arrived {arrived}. The host must approve it. You will get a message when the host decides."
            ),
        };
        let transaction = begin(db)?;
        let current = EventRepo::get(&transaction, request.event_id)?
            .ok_or_else(|| EngineError::EventNotFound(request.event_id.to_string()))?;
        if !takes_async_late_seeds(&current, &settings) {
            if current.state != EventState::Signup {
                return Err(EngineError::WrongEventState {
                    action: "late seed",
                    state: current.state,
                    expected: "signup",
                });
            }
            let current_round = RoundRepo::get(&transaction, request.event_id, 1)?
                .ok_or(EngineError::SeedRoundNotOpen)?;
            if current_round.status != RoundStatus::Open {
                return Err(EngineError::SeedRoundClosed);
            }
        }
        LateSeedRepo::insert(
            &transaction,
            &LateSeedRecord {
                id: late_id.clone(),
                event_id: request.event_id.to_string(),
                user_id: request.user_id.to_string(),
                display_name: request.display_name.to_string(),
                timezone: request.timezone.to_string(),
                max_handoffs: request.max_handoffs,
                track_code: code.clone(),
                filename: request.filename.to_string(),
                sha256: delivery_blob.sha256.clone(),
                original_sha256: original_blob.sha256.clone(),
                size: delivery_blob.size,
                extension: validated.extension.clone(),
                storage_path: delivery_blob.relative_path.clone(),
                original_storage_path: Some(original_blob.relative_path.clone()),
                audio_verified: prepared.audio_verified,
                scrub_summary_json: prepared.scrub_summary_json.clone(),
                status: "pending".to_string(),
                created_at: now,
                decided_at: None,
            },
        )?;
        AuditRepo::insert(
            &transaction,
            request.event_id,
            now,
            "Participant",
            "Late seed held",
            Some(&code),
            &serde_json::json!({ "userId": request.user_id, "lateSeedId": late_id }).to_string(),
        )?;
        crate::cohost_card::open_cards(
            &transaction,
            request.event_id,
            &late_id,
            &crate::cohost_card::CardDecision::LateSeed {
                late_seed_id: late_id.clone(),
                track_code: code.clone(),
            },
            now,
        )?;
        enqueue_effect(&transaction, request.event_id, &receipt, now)?;
        commit(transaction)?;
        status_post::refresh_quietly(db, request.event_id, None, now);
        return Ok(JoinOutcome {
            track_code: code,
            sha256: delivery_blob.sha256,
            original_sha256: original_blob.sha256,
            effects: vec![receipt],
            held: true,
            late_seed_id: Some(late_id),
            replaced: false,
        });
    }

    let participant = ParticipantRecord {
        event_id: request.event_id.to_string(),
        user_id: request.user_id.to_string(),
        display_name: request.display_name.to_string(),
        role: Role::Participant,
        membership: Membership::Seeded,
        readiness: Readiness::Ready,
        timezone: request.timezone.to_string(),
        max_handoffs: request.max_handoffs,
        created_at: now,
        updated_at: now,
    };
    let track = TrackRecord {
        event_id: request.event_id.to_string(),
        code: code.clone(),
        owner_id: request.user_id.to_string(),
        state: TrackState::Seeded,
        created_at: now,
    };
    // A person who joins by sending a file never read the join DM. The
    // receipt carries the rules, the name rule, the cap, and the deadline
    // (MSW-299): the seed-by-file path is a real way in, not a shortcut.
    let can_change = crate::preferences::picks_tracks(&settings)
        && request.max_handoffs > crate::preferences::minimum_tracks(&settings);
    let cap = if !crate::preferences::picks_tracks(&settings) {
        "The host sets how many tracks you claim. A claim is one track you take when it is offered."
            .to_string()
    } else {
        crate::delivery::change_limit_line(request.max_handoffs, can_change)
    };
    let replace_due = seed_deadline
        .map(|at| format!(" before <t:{at}:f>"))
        .unwrap_or_else(|| " before the seed deadline".to_string());
    let open_schedule = settings.schedule_visibility.as_deref() == Some("Open");
    let receipt = Effect::Dm {
        user_id: request.user_id.to_string(),
        content: format!(
            "Seed received for track {code}. To replace it, send a new file here{replace_due}.\nThe host closes joining, then you get a track to edit.\n{cap}\n{}\n{}\n{}",
            crate::copy::NAME_RULE,
            crate::copy::join_rules(open_schedule),
            crate::copy::second_account_rule()
        ),
    };
    let transaction = begin(db)?;
    let current = EventRepo::get(&transaction, request.event_id)?
        .ok_or_else(|| EngineError::EventNotFound(request.event_id.to_string()))?;
    if current.state != EventState::Signup {
        return Err(EngineError::WrongEventState {
            action: "seed intake",
            state: current.state,
            expected: "signup",
        });
    }
    let current_round =
        RoundRepo::get(&transaction, request.event_id, 1)?.ok_or(EngineError::SeedRoundNotOpen)?;
    if current_round.status != RoundStatus::Open
        || current_round
            .deadline_at
            .is_some_and(|deadline| now > deadline)
    {
        return Err(EngineError::SeedRoundClosed);
    }
    ParticipantRepo::upsert(&transaction, &participant)?;
    TrackRepo::insert(&transaction, &track)?;
    FileRepo::insert(&transaction, &file)?;
    enqueue_effect(&transaction, request.event_id, &receipt, now)?;
    commit(transaction)?;
    status_post::refresh_quietly(db, request.event_id, None, now);

    Ok(JoinOutcome {
        track_code: code,
        sha256: delivery_blob.sha256,
        original_sha256: original_blob.sha256,
        effects: vec![receipt],
        held: false,
        late_seed_id: None,
        replaced: false,
    })
}

pub fn lock_roster(db: &Db, event_id: &str, now: i64) -> Result<LockOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_state(
        &event,
        EventState::Signup,
        "lock the participants",
        "signup",
    )?;
    let transaction = begin_transition(db, event_id)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if current.state != EventState::Signup {
        return Err(EngineError::WrongEventState {
            action: "lock the participants",
            state: current.state,
            expected: "signup",
        });
    }
    let participants = ParticipantRepo::list_for_event(&transaction, event_id)?;
    if participants.is_empty() {
        return Err(EngineError::NoParticipants);
    }
    let tracks = TrackRepo::list_for_event(&transaction, event_id)?;
    if tracks.is_empty() {
        return Err(EngineError::NoSeededTracks);
    }
    let pending = LateSeedRepo::list_pending(&transaction, event_id)?.len();
    if pending > 0 {
        return Err(EngineError::LateSeedsPending { count: pending });
    }

    let mut active = 0;
    let mut fill_ins = 0;
    for mut participant in participants {
        if !matches!(
            participant.membership,
            Membership::SignedUp | Membership::Seeded
        ) {
            continue;
        }
        let has_track = tracks
            .iter()
            .any(|track| track.owner_id == participant.user_id);
        if has_track {
            participant.membership = Membership::Active;
            participant.role = Role::Participant;
            active += 1;
        } else {
            participant.membership = Membership::Active;
            participant.role = Role::FillIn;
            fill_ins += 1;
            // MSW-302: a signup with no seed becomes a fill-in here. It gets
            // one DM, so the role is not silent and the pack's seed ask ends.
            enqueue_effect(
                &transaction,
                event_id,
                &Effect::Dm {
                    user_id: participant.user_id.clone(),
                    content: crate::copy::fill_in_notice().to_string(),
                },
                now,
            )?;
        }
        participant.updated_at = now;
        ParticipantRepo::upsert(&transaction, &participant)?;
    }

    if active == 0 {
        return Err(EngineError::NoSeededTracks);
    }
    let settings = parse_settings(&current)?;
    let minimum = settings.seed_min.max(2);
    if (active as u32) < minimum {
        return Err(EngineError::SeedMinimum {
            seeds: active,
            minimum,
        });
    }
    if let Some(round) = RoundRepo::get(&transaction, event_id, 1)?
        && round.status == RoundStatus::Open
    {
        RoundRepo::set_status(&transaction, event_id, 1, RoundStatus::Closed, now)?;
    }
    EventRepo::set_seed_round_closed_at(&transaction, event_id, Some(now))?;
    EventRepo::set_state(&transaction, event_id, EventState::ScheduleReview, now)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        if settings.mode == Mode::Async {
            "Seed intake closed and participants fixed"
        } else {
            "Seed round closed and participants fixed"
        },
        None,
        &serde_json::json!({ "active": active, "fillIns": fill_ins }).to_string(),
    )?;
    commit(transaction)?;
    status_post::refresh_quietly(db, event_id, None, now);
    Ok(LockOutcome { active, fill_ins })
}

pub fn pending_late_seeds(db: &Db, event_id: &str) -> Result<Vec<LateSeedRecord>, EngineError> {
    Ok(LateSeedRepo::list_pending(db.conn(), event_id)?)
}

/// True when an active async event takes late seeds for host review.
fn takes_async_late_seeds(event: &EventRecord, settings: &EventSettings) -> bool {
    settings.mode == Mode::Async
        && settings.async_late_seeds == Some(true)
        && event.state == EventState::Active
}

/// The host review of one held seed (MSW-091). `reason_code` is one of
/// `signup_closed`, `not_active`, `late_seeds_off`, `no_participants`,
/// `already_seeded`, or `capacity_full`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LateSeedFeasibility {
    pub allowed: bool,
    pub reason_code: Option<&'static str>,
    pub reason: Option<&'static str>,
    /// The event claim cap, when the event has one. The screen shows it with
    /// the quota so the host can read "cap plus one allowance".
    pub claim_cap: Option<u32>,
    /// The claims of the late joiner in a capped async event: the claim cap
    /// plus one.
    pub late_joiner_quota: Option<u32>,
    /// The minimum number of other people who edit the late track in a
    /// capped async event.
    pub track_min_editors: Option<u32>,
}

pub fn late_seed_feasibility(
    db: &Db,
    event_id: &str,
    late_seed_id: &str,
    now: i64,
) -> Result<LateSeedFeasibility, EngineError> {
    late_seed_feasibility_on(db.conn(), event_id, late_seed_id, now)
}

fn late_seed_feasibility_on(
    conn: &Connection,
    event_id: &str,
    late_seed_id: &str,
    now: i64,
) -> Result<LateSeedFeasibility, EngineError> {
    let event = EventRepo::get(conn, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    let settings = parse_settings(&event)?;
    let seed = LateSeedRepo::get(conn, event_id, late_seed_id)?
        .ok_or_else(|| EngineError::LateSeedNotFound(late_seed_id.to_string()))?;
    if seed.status != "pending" {
        return Err(EngineError::LateSeedNotPending);
    }
    let refuse = |code: &'static str, reason: &'static str| LateSeedFeasibility {
        allowed: false,
        reason_code: Some(code),
        reason: Some(reason),
        claim_cap: settings.async_claims_per_participant,
        late_joiner_quota: None,
        track_min_editors: None,
    };
    if settings.mode == Mode::Classic || event.state == EventState::Signup {
        return Ok(if event.state == EventState::Signup {
            LateSeedFeasibility {
                allowed: true,
                reason_code: None,
                reason: None,
                claim_cap: settings.async_claims_per_participant,
                late_joiner_quota: None,
                track_min_editors: None,
            }
        } else {
            refuse("signup_closed", "The seed round is closed.")
        });
    }
    if event.state != EventState::Active {
        return Ok(refuse("not_active", "The async event is not active."));
    }
    if settings.async_late_seeds != Some(true) {
        return Ok(refuse(
            "late_seeds_off",
            "Late seeds are off for this event.",
        ));
    }
    let participants = ParticipantRepo::list_for_event(conn, event_id)?;
    let active: Vec<&ParticipantRecord> = participants
        .iter()
        .filter(|participant| {
            participant.membership == Membership::Active && participant.role == Role::Participant
        })
        .collect();
    if active.is_empty() {
        return Ok(refuse(
            "no_participants",
            "The event has no other participants.",
        ));
    }
    if TrackRepo::list_for_event(conn, event_id)?
        .iter()
        .any(|track| track.owner_id == seed.user_id)
    {
        return Ok(refuse("already_seeded", "The person already has a seed."));
    }
    let Some(cap) = settings.async_claims_per_participant else {
        return Ok(LateSeedFeasibility {
            allowed: true,
            reason_code: None,
            reason: None,
            claim_cap: None,
            late_joiner_quota: None,
            track_min_editors: None,
        });
    };
    // The late track needs `minimum` editors. Count the people who can still
    // claim: ready, not in cooldown, and below their claim quota. A person
    // who joined late has one more claim (D-044).
    let minimum = cap.min(active.len() as u32);
    let locked_at = EventRepo::seed_round_closed_at(conn, event_id)?.unwrap_or(i64::MAX);
    let seen = SeenRepo::list_for_event(conn, event_id)?;
    let cooldown: HashMap<String, i64> = ExpiryStateRepo::list_for_event(conn, event_id)?
        .into_iter()
        .filter_map(|state| {
            state
                .cooldown_until
                .map(|until| (state.participant_id, until))
        })
        .collect();
    let editors = active
        .iter()
        .filter(|participant| {
            let quota = cap + u32::from(participant.created_at > locked_at);
            let claims = seen
                .iter()
                .filter(|pair| pair.participant_id == participant.user_id)
                .count() as u32;
            participant.readiness == Readiness::Ready
                && cooldown
                    .get(&participant.user_id)
                    .is_none_or(|until| *until <= now)
                && claims < quota
        })
        .count() as u32;
    if editors < minimum {
        return Ok(LateSeedFeasibility {
            late_joiner_quota: Some(cap + 1),
            track_min_editors: Some(minimum),
            ..refuse(
                "capacity_full",
                if editors == 0 {
                    "No participant can claim another track (claim cap reached)."
                } else {
                    "Too few participants can claim another track (claim cap reached)."
                },
            )
        });
    }
    Ok(LateSeedFeasibility {
        allowed: true,
        reason_code: None,
        reason: None,
        claim_cap: Some(cap),
        late_joiner_quota: Some(cap + 1),
        track_min_editors: Some(minimum),
    })
}

/// Accept a held seed. In the seed round it becomes a normal v1 seed. In an
/// active async event the person joins the queue with one extra claim, and
/// the track gets a minimum editor quota (MSW-091).
pub fn accept_late_seed(
    db: &Db,
    event_id: &str,
    late_seed_id: &str,
    now: i64,
) -> Result<LateSeedRecord, EngineError> {
    accept_late_seed_as(db, event_id, late_seed_id, now, &crate::cohost::Actor::Host)
}

pub fn accept_late_seed_as(
    db: &Db,
    event_id: &str,
    late_seed_id: &str,
    now: i64,
    actor: &crate::cohost::Actor,
) -> Result<LateSeedRecord, EngineError> {
    let transaction = begin(db)?;
    require_actor(&transaction, event_id, actor, now)?;
    // Read the event in the write transaction: a reveal or a pause can land
    // while the host dialog is open.
    let event = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    let settings = parse_settings(&event)?;
    let async_active = takes_async_late_seeds(&event, &settings);
    if !async_active {
        require_state(&event, EventState::Signup, "late seed accept", "signup")?;
        let round =
            RoundRepo::get(&transaction, event_id, 1)?.ok_or(EngineError::SeedRoundNotOpen)?;
        if round.status != RoundStatus::Open {
            return Err(EngineError::SeedRoundClosed);
        }
    }
    let feasibility = late_seed_feasibility_on(&transaction, event_id, late_seed_id, now)?;
    if !feasibility.allowed {
        return Err(EngineError::LateSeedInfeasible(
            feasibility.reason.unwrap_or_default().to_string(),
        ));
    }
    let seed = LateSeedRepo::get(&transaction, event_id, late_seed_id)?
        .ok_or_else(|| EngineError::LateSeedNotFound(late_seed_id.to_string()))?;
    let tracks = TrackRepo::list_for_event(&transaction, event_id)?;
    if tracks.iter().any(|track| track.owner_id == seed.user_id)
        || tracks.iter().any(|track| track.code == seed.track_code)
    {
        return Err(EngineError::AlreadySeeded);
    }
    ParticipantRepo::upsert(
        &transaction,
        &ParticipantRecord {
            event_id: event_id.to_string(),
            user_id: seed.user_id.clone(),
            display_name: seed.display_name.clone(),
            role: Role::Participant,
            membership: if async_active {
                Membership::Active
            } else {
                Membership::Seeded
            },
            readiness: Readiness::Ready,
            timezone: seed.timezone.clone(),
            max_handoffs: feasibility.late_joiner_quota.unwrap_or(seed.max_handoffs),
            created_at: now,
            updated_at: now,
        },
    )?;
    TrackRepo::insert(
        &transaction,
        &TrackRecord {
            event_id: event_id.to_string(),
            code: seed.track_code.clone(),
            owner_id: seed.user_id.clone(),
            state: TrackState::Seeded,
            created_at: now,
        },
    )?;
    FileRepo::insert(
        &transaction,
        &FileRecord {
            id: format!("{event_id}:{}:1", seed.track_code),
            event_id: event_id.to_string(),
            track_code: seed.track_code.clone(),
            version: 1,
            holder_id: seed.user_id.clone(),
            sha256: seed.sha256.clone(),
            size: seed.size,
            extension: seed.extension.clone(),
            storage_path: seed.storage_path.clone(),
            original_sha256: Some(seed.original_sha256.clone()),
            original_storage_path: seed.original_storage_path.clone(),
            audio_verified: seed.audio_verified,
            scrub_summary_json: seed.scrub_summary_json.clone(),
            created_at: now,
            source: "participant".to_string(),
            basis_version: None,
            extra_material: false,
        },
    )?;
    LateSeedRepo::set_status(&transaction, event_id, late_seed_id, "accepted", now)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        &actor.label(),
        "Late seed accepted",
        Some(&seed.track_code),
        &with_actor(
            serde_json::json!({ "lateSeedId": late_seed_id, "userId": seed.user_id }),
            actor,
        ),
    )?;
    let lead = if actor.is_cohost() {
        "Your late seed for track"
    } else {
        "The host accepted your late seed for track"
    };
    let max = seed.max_handoffs;
    let can_change = crate::preferences::picks_tracks(&settings)
        && max > crate::preferences::minimum_tracks(&settings);
    let cap = if !crate::preferences::picks_tracks(&settings) {
        "The host sets how many tracks you claim. A claim is one track you take when it is offered."
            .to_string()
    } else {
        crate::delivery::change_limit_line(max, can_change)
    };
    let rules = crate::copy::join_rules(settings.schedule_visibility.as_deref() == Some("Open"));
    enqueue_effect(
        &transaction,
        event_id,
        &Effect::Dm {
            user_id: seed.user_id.clone(),
            content: match (
                async_active,
                feasibility.late_joiner_quota,
                feasibility.track_min_editors,
            ) {
                (true, Some(claims), Some(editors)) => format!(
                    "{} {}. You're in. You can claim {}. Your track needs {}.\n{cap}\n{}\n{rules}\n{}",
                    lead,
                    seed.track_code,
                    plural(claims, "track"),
                    plural(editors, "editor"),
                    crate::copy::NAME_RULE,
                    crate::copy::second_account_rule(),
                ),
                _ => format!(
                    "{} {}. You're in. The host builds the schedule and opens Round 2.\n{cap}\n{}\n{rules}\n{}",
                    lead,
                    seed.track_code,
                    crate::copy::NAME_RULE,
                    crate::copy::second_account_rule(),
                ),
            },
        },
        now,
    )?;
    commit(transaction)?;
    Ok(seed)
}

pub fn reject_late_seed(
    db: &Db,
    event_id: &str,
    late_seed_id: &str,
    reason: &str,
    now: i64,
) -> Result<(), EngineError> {
    reject_late_seed_as(
        db,
        event_id,
        late_seed_id,
        reason,
        now,
        &crate::cohost::Actor::Host,
    )
}

pub fn reject_late_seed_as(
    db: &Db,
    event_id: &str,
    late_seed_id: &str,
    reason: &str,
    now: i64,
    actor: &crate::cohost::Actor,
) -> Result<(), EngineError> {
    let event = load_event(db, event_id)?;
    let async_active = takes_async_late_seeds(&event, &parse_settings(&event)?);
    if !async_active {
        require_state(&event, EventState::Signup, "late seed reject", "signup")?;
    }
    let transaction = begin(db)?;
    require_actor(&transaction, event_id, actor, now)?;
    let seed = LateSeedRepo::get(&transaction, event_id, late_seed_id)?
        .ok_or_else(|| EngineError::LateSeedNotFound(late_seed_id.to_string()))?;
    if seed.status != "pending" {
        return Err(EngineError::LateSeedNotPending);
    }
    LateSeedRepo::set_status(&transaction, event_id, late_seed_id, "rejected", now)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        &actor.label(),
        "Late seed rejected",
        Some(&seed.track_code),
        &with_actor(
            serde_json::json!({ "lateSeedId": late_seed_id, "reason": reason }),
            actor,
        ),
    )?;
    enqueue_effect(
        &transaction,
        event_id,
        &Effect::Dm {
            user_id: seed.user_id.clone(),
            content: if async_active {
                if actor.is_cohost() {
                    "Your seed was not added. You do not need to do anything more.".to_string()
                } else {
                    "The host could not add your seed. You do not need to do anything more."
                        .to_string()
                }
            } else {
                crate::copy::SEED_NOT_ADDED.to_string()
            },
        },
        now,
    )?;
    commit(transaction)?;
    Ok(())
}

pub fn list_availability(db: &Db, event_id: &str) -> Result<Vec<AvailabilityRecord>, EngineError> {
    Ok(AvailabilityRepo::list_for_event(db.conn(), event_id)?)
}

pub fn add_availability(
    db: &Db,
    event_id: &str,
    participant_id: &str,
    starts_at: i64,
    ends_at: i64,
    note: Option<&str>,
    now: i64,
) -> Result<AvailabilityRecord, EngineError> {
    let event = load_event(db, event_id)?;
    if !matches!(
        event.state,
        EventState::Draft | EventState::Signup | EventState::ScheduleReview
    ) {
        return Err(EngineError::WrongEventState {
            action: "availability",
            state: event.state,
            expected: "draft, signup, or schedule review",
        });
    }
    if starts_at >= ends_at {
        return Err(EngineError::InvalidAvailability);
    }
    if ParticipantRepo::get(db.conn(), event_id, participant_id)?.is_none() {
        return Err(EngineError::ParticipantNotFound(participant_id.to_string()));
    }
    let id = format!(
        "av{}",
        &swap_files::sha256_hex(
            format!("msw-availability:{event_id}:{participant_id}:{starts_at}:{ends_at}:{now}")
                .as_bytes()
        )[..16]
    );
    let range = AvailabilityRecord {
        id,
        event_id: event_id.to_string(),
        participant_id: participant_id.to_string(),
        starts_at,
        ends_at,
        kind: "away".to_string(),
        note: note.map(str::to_string),
        created_at: now,
    };
    let transaction = begin(db)?;
    AvailabilityRepo::insert(&transaction, &range)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Availability added",
        Some(participant_id),
        &serde_json::json!({
            "startsAt": starts_at,
            "endsAt": ends_at,
            "note": note,
        })
        .to_string(),
    )?;
    commit(transaction)?;
    Ok(range)
}

pub fn remove_availability(db: &Db, event_id: &str, id: &str, now: i64) -> Result<(), EngineError> {
    let event = load_event(db, event_id)?;
    if !matches!(
        event.state,
        EventState::Draft | EventState::Signup | EventState::ScheduleReview
    ) {
        return Err(EngineError::WrongEventState {
            action: "availability",
            state: event.state,
            expected: "draft, signup, or schedule review",
        });
    }
    let transaction = begin(db)?;
    if !AvailabilityRepo::delete(&transaction, event_id, id)? {
        return Err(EngineError::InvalidAvailability);
    }
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Availability removed",
        Some(id),
        "{}",
    )?;
    commit(transaction)?;
    Ok(())
}

pub fn generate_schedule(
    db: &Db,
    event_id: &str,
    now: i64,
) -> Result<ScheduleOutcome, EngineError> {
    generate_schedule_internal(
        db,
        event_id,
        now,
        None,
        None,
        ("Schedule generated", serde_json::json!({})),
    )
}

/// Merge or re-split groups before the event starts.
///
/// The repair runs only when the current plan has a group below the soft
/// minimum or a size difference larger than one. A routine plan generation
/// does not merge groups.
pub fn repair_group_schedule(
    db: &Db,
    event_id: &str,
    now: i64,
) -> Result<GroupRepairOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_state(
        &event,
        EventState::ScheduleReview,
        "group repair",
        "schedule review",
    )?;
    let plan = PlanRepo::latest(db.conn(), event_id)?.ok_or(EngineError::NoPlan)?;
    let settings: EventSettings = serde_json::from_str(&plan.settings_json).unwrap_or_default();
    let participants = ParticipantRepo::list_for_event(db.conn(), event_id)?;
    let active = participants
        .iter()
        .filter(|participant| {
            participant.membership == Membership::Active
                && participant.role == Role::Participant
                && participant.readiness == Readiness::Ready
        })
        .count();
    if active == 0 {
        return Err(EngineError::NoParticipants);
    }
    let count = settings
        .group_count
        .unwrap_or(1)
        .clamp(1, swap_core::MAX_GROUP_COUNT);
    let previous_sizes = swap_core::group_sizes(active, count, settings.group_size.unwrap_or(0));
    if previous_sizes.len() <= 1 {
        return Err(EngineError::GroupRepairNotNeeded);
    }
    let smallest = previous_sizes.iter().copied().min().unwrap_or(0);
    let largest = previous_sizes.iter().copied().max().unwrap_or(0);
    if smallest >= swap_core::MIN_GROUP_SIZE && largest.saturating_sub(smallest) <= 1 {
        return Err(EngineError::GroupRepairNotNeeded);
    }
    let next_count = if smallest < swap_core::MIN_GROUP_SIZE {
        count.saturating_sub(1).max(1)
    } else {
        count
    };
    let sizes = swap_core::group_sizes(active, next_count, 0);
    let schedule = generate_schedule_internal(
        db,
        event_id,
        now,
        Some((next_count, 0)),
        Some("group repair"),
        (
            "Groups repaired",
            serde_json::json!({ "from": previous_sizes, "to": sizes }),
        ),
    )?;
    Ok(GroupRepairOutcome {
        version: schedule.version,
        commitment: schedule.commitment,
        previous_sizes,
        sizes,
    })
}

fn generate_schedule_internal(
    db: &Db,
    event_id: &str,
    now: i64,
    group_override: Option<(u32, u32)>,
    plan_reason: Option<&str>,
    (audit_action, mut audit_detail): (&str, serde_json::Value),
) -> Result<ScheduleOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_state(
        &event,
        EventState::ScheduleReview,
        "schedule generation",
        "schedule review",
    )?;
    if parse_settings(&event)?.mode != Mode::Classic {
        return Err(EngineError::WrongEventState {
            action: "classic scheduling",
            state: event.state,
            expected: "classic mode",
        });
    }
    let settings = parse_settings(&event)?;
    let participants = ParticipantRepo::list_for_event(db.conn(), event_id)?;
    let active: Vec<&ParticipantRecord> = participants
        .iter()
        .filter(|participant| {
            participant.membership == Membership::Active
                && participant.role == Role::Participant
                && participant.readiness == Readiness::Ready
        })
        .collect();
    if active.is_empty() {
        return Err(EngineError::NoParticipants);
    }
    let active_ids: Vec<&str> = active
        .iter()
        .map(|participant| participant.user_id.as_str())
        .collect();
    // D-051: the seed of a person who left or was removed before the roster
    // lock keeps circulating. That track has no owner in the roster.
    let departed_ids: Vec<&str> = participants
        .iter()
        .filter(|participant| {
            matches!(
                participant.membership,
                Membership::Left | Membership::Removed
            ) && participant.role == Role::Participant
        })
        .map(|participant| participant.user_id.as_str())
        .collect();
    let tracks: Vec<TrackRecord> = TrackRepo::list_for_event(db.conn(), event_id)?
        .into_iter()
        .filter(|track| {
            active_ids.contains(&track.owner_id.as_str())
                || departed_ids.contains(&track.owner_id.as_str())
        })
        .collect();
    let free_tracks: Vec<TrackCode> = tracks
        .iter()
        .filter(|track| departed_ids.contains(&track.owner_id.as_str()))
        .map(|track| TrackCode::new(track.code.clone()))
        .collect();
    if tracks.len() - free_tracks.len() != active.len() {
        return Err(EngineError::NoSeededTracks);
    }
    let max_rounds = active.len().saturating_sub(1) as u32;
    if max_rounds == 0 {
        return Err(EngineError::NoRounds);
    }
    let rounds = settings.rounds.unwrap_or(max_rounds);
    if rounds == 0 || rounds > max_rounds {
        return Err(EngineError::Schedule(
            swap_core::ScheduleError::TooManyRounds {
                requested: rounds,
                max: max_rounds,
            },
        ));
    }
    let flexible = settings.handoff_policy.as_deref() == Some("Flexible");
    if !flexible {
        for participant in &active {
            if participant.max_handoffs > 0 && participant.max_handoffs < rounds {
                return Err(EngineError::InsufficientHandoffs {
                    participant: participant.display_name.clone(),
                    allowed: participant.max_handoffs,
                    required: rounds,
                });
            }
        }
    }
    let availability = AvailabilityRepo::list_for_event(db.conn(), event_id)?;
    let mut blocked = HashSet::new();
    let mut cursor = now;
    for index in 0..rounds {
        let duration = if index + 1 == rounds {
            settings.final_round_window_secs
        } else {
            settings.round_window_secs
        };
        let window_start = cursor;
        let window_end = cursor.saturating_add(duration);
        cursor = window_end;
        for participant in &active {
            let away = availability.iter().any(|range| {
                range.participant_id == participant.user_id
                    && range.starts_at < window_end
                    && range.ends_at > window_start
            });
            if away {
                blocked.insert((participant.user_id.clone(), index));
            }
        }
    }
    if !flexible && !blocked.is_empty() {
        return Err(EngineError::AvailabilityBlocksStrict {
            count: blocked.len(),
        });
    }
    let mut settings = settings;
    if let Some((count, size)) = group_override {
        let sizes = swap_core::group_sizes(active.len(), count, size);
        settings.group_count = Some(sizes.len() as u32);
        settings.group_size = Some(sizes.iter().copied().max().unwrap_or(0));
        settings.group_mode = Some("Manual".to_string());
    } else if settings.mode == Mode::Classic {
        match settings.group_mode.as_deref().unwrap_or("Lookup") {
            "Manual" => {
                let count = settings
                    .group_count
                    .unwrap_or(1)
                    .clamp(1, swap_core::MAX_GROUP_COUNT);
                let size = settings.group_size.unwrap_or(0);
                let sizes = swap_core::group_sizes(active.len(), count, size);
                settings.group_count = Some(sizes.len() as u32);
                settings.group_size = Some(sizes.iter().copied().max().unwrap_or(0));
            }
            "Single group" => {
                settings.group_count = Some(1);
                settings.group_size = Some(active.len() as u32);
            }
            _ => {
                let shape = swap_core::suggest_groups(active.len());
                settings.group_count = Some(shape.count);
                settings.group_size = Some(shape.size);
            }
        }
    }

    let people: Vec<ParticipantId> = active
        .iter()
        .map(|participant| ParticipantId::new(participant.user_id.clone()))
        .collect();
    let specs: Vec<TrackSpec> = tracks
        .iter()
        .map(|track| TrackSpec {
            code: TrackCode::new(track.code.clone()),
            owner: ParticipantId::new(track.owner_id.clone()),
        })
        .collect();
    // MSW-267: every pair that the seen ledger holds is a hard planning
    // constraint, exactly like an own track.
    let seen: Vec<(ParticipantId, TrackCode)> = SeenRepo::list_for_event(db.conn(), event_id)?
        .into_iter()
        .map(|pair| {
            (
                ParticipantId::new(pair.participant_id),
                TrackCode::new(pair.track_code),
            )
        })
        .collect();
    let strategy = match settings.scheduler.as_deref() {
        Some(value) => swap_core::ScheduleStrategy::parse(value).ok_or(SettingsError::Scheduler)?,
        None => swap_core::ScheduleStrategy::default(),
    };
    let version = PlanRepo::next_version(db.conn(), event_id)?;
    let round_model = EventRepo::round_model(db.conn(), event_id)?;
    let secret_hex = EventRepo::secret_hex(db.conn(), event_id)?;
    let plan_seed = if round_model == 1 {
        seed_from_secret(secret_hex.as_deref(), version)
    } else {
        event.seed.wrapping_add(u64::from(version - 1))
    };
    let levels = settings.levels();
    let grouped_plan = settings.mode == Mode::Classic
        && (settings.group_count.unwrap_or(1) > 1 || !levels.is_empty());
    if grouped_plan && !free_tracks.is_empty() {
        return Err(EngineError::PlanInvalid(
            "a group plan cannot carry a seed whose owner left; use a single group".to_string(),
        ));
    }
    let (mut assignments, fallback) = if grouped_plan {
        let mut grouped: Vec<&ParticipantRecord> = active.clone();
        grouped.sort_by(|left, right| {
            left.display_name
                .cmp(&right.display_name)
                .then_with(|| left.user_id.cmp(&right.user_id))
        });
        let group_people: Vec<ParticipantId> = grouped
            .iter()
            .map(|participant| ParticipantId::new(participant.user_id.clone()))
            .collect();
        let group_specs: Vec<TrackSpec> = tracks
            .iter()
            .map(|track| TrackSpec {
                code: TrackCode::new(track.code.clone()),
                owner: ParticipantId::new(track.owner_id.clone()),
            })
            .collect();
        let group_sizes = swap_core::group_sizes(
            grouped.len(),
            settings.group_count.unwrap_or(1),
            settings.group_size.unwrap_or(0),
        );
        let cadence = if settings.swap_cadence.as_deref() == Some("Exhausted") {
            let largest = group_sizes.iter().copied().max().unwrap_or(1);
            largest.saturating_sub(1).max(1)
        } else {
            swap_core::default_cadence(rounds)
        };
        // MSW-071: a nested shape carries the level conflict before the lock.
        let group_plan = if levels.is_empty() {
            swap_core::group_schedule_with_seen(
                &group_people,
                &group_specs,
                &group_sizes,
                &seen,
                rounds,
                cadence,
                plan_seed,
                settings.rotation(),
            )
        } else {
            swap_core::nested_group_schedule_with_seen(
                &group_people,
                &group_specs,
                &levels,
                &seen,
                rounds,
                cadence,
                plan_seed,
            )
        };
        let group_plan = match group_plan {
            Ok(plan) => plan,
            Err(swap_core::GroupScheduleError::Infeasible { round, .. }) => {
                return Err(infeasible_plan(round, rounds, &active, &tracks, &seen));
            }
            Err(error) => return Err(error.into()),
        };
        let fallback = group_plan.phases.iter().any(|phase| phase.global_pool);
        (group_plan.assignments, fallback)
    } else {
        let schedule = match Schedule::generate_with_seen(
            &people,
            &specs,
            &free_tracks,
            &seen,
            rounds,
            plan_seed,
            strategy,
        ) {
            Ok(schedule) => schedule,
            Err(swap_core::ScheduleError::Infeasible { round }) if free_tracks.is_empty() => {
                return Err(infeasible_plan(round, rounds, &active, &tracks, &seen));
            }
            Err(error) => return Err(error.into()),
        };
        (schedule.assignments, schedule.fallback)
    };

    let mut gaps = 0u32;
    if flexible {
        let caps: HashMap<String, u32> = active
            .iter()
            .map(|participant| {
                (
                    participant.user_id.clone(),
                    if participant.max_handoffs == 0 {
                        rounds
                    } else {
                        participant.max_handoffs.min(rounds)
                    },
                )
            })
            .collect();
        let mut used: HashMap<String, u32> = HashMap::new();
        assignments.retain(|assignment| {
            let used_count = used.entry(assignment.participant.0.clone()).or_insert(0);
            let cap = caps
                .get(&assignment.participant.0)
                .copied()
                .unwrap_or(rounds);
            if *used_count >= cap {
                false
            } else {
                *used_count += 1;
                true
            }
        });
        gaps = crate::counts::plan_gaps(rounds, active.len(), assignments.len());
    }
    if !blocked.is_empty() {
        let before = assignments.len();
        assignments.retain(|assignment| {
            !blocked.contains(&(assignment.participant.0.clone(), assignment.round))
        });
        gaps = gaps.saturating_add((before - assignments.len()) as u32);
    }

    // MSW-267: the last gate. Every planner path ends here, and no plan with a
    // seen pair is stored.
    if let Some(assignment) = assignments
        .iter()
        .find(|assignment| is_seen(&seen, &assignment.participant, &assignment.track))
    {
        return Err(infeasible_plan(
            assignment.round,
            rounds,
            &active,
            &tracks,
            &seen,
        ));
    }

    let settings_json = serde_json::to_string(&settings)?;
    let planned: Vec<PlanAssignmentRecord> = assignments
        .iter()
        .map(|assignment| PlanAssignmentRecord {
            event_id: event_id.to_string(),
            plan_version: version,
            round: assignment.round,
            track_code: assignment.track.0.clone(),
            participant_id: assignment.participant.0.clone(),
        })
        .collect();
    let pack = event_pack(db.conn(), event_id)?;
    let nonce = random_hex_128()?;
    let seed_owners: Vec<(String, String)> = tracks
        .iter()
        .map(|track| (track.code.clone(), track.owner_id.clone()))
        .collect();
    let (commitment, recipe) = if round_model == 1 {
        let secret = secret_hex.as_deref().unwrap_or("legacy");
        (
            plan_commitment_v2(&CommitmentInputs {
                event_id,
                plan_version: version,
                total_rounds: rounds + 1,
                exchange_rounds: rounds,
                secret_hex: secret,
                nonce: &nonce,
                pack_id: pack.as_ref().map(|pack| pack.id.as_str()),
                settings_json: &settings_json,
                seed_owners: &seed_owners,
                assignments: &planned,
            }),
            "v2",
        )
    } else {
        let plan = PlanRecord {
            event_id: event_id.to_string(),
            version,
            seed: plan_seed,
            rounds,
            settings_json: settings_json.clone(),
            commitment: String::new(),
            committed_at: now,
            reason: plan_reason.map(str::to_string),
        };
        (plan_commitment(&plan, &planned), "v1")
    };
    let plan = PlanRecord {
        event_id: event_id.to_string(),
        version,
        seed: plan_seed,
        rounds,
        settings_json,
        commitment: commitment.clone(),
        committed_at: now,
        reason: plan_reason.map(str::to_string),
    };

    let transaction = begin(db)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if current.state != EventState::ScheduleReview {
        return Err(EngineError::WrongEventState {
            action: "schedule generation",
            state: current.state,
            expected: "schedule review",
        });
    }
    PlanRepo::insert(&transaction, &plan)?;
    PlanRepo::set_commitment_meta(
        &transaction,
        event_id,
        version,
        &nonce,
        pack.as_ref().map(|pack| pack.id.as_str()),
        recipe,
    )?;
    if round_model == 1 {
        for (track_code, owner_id) in &seed_owners {
            SeedOwnerRepo::insert(&transaction, event_id, version, track_code, owner_id)?;
        }
    }
    for assignment in &planned {
        PlanRepo::insert_assignment(&transaction, assignment)?;
    }
    audit_detail["rounds"] = serde_json::json!(rounds);
    audit_detail["commitment"] = serde_json::json!(commitment);
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        audit_action,
        Some(&format!("Plan v{version}")),
        &audit_detail.to_string(),
    )?;
    commit(transaction)?;

    Ok(ScheduleOutcome {
        version,
        rounds,
        commitment,
        fallback,
        gaps,
        assignments: planned,
    })
}

type PlanRoster = (
    std::collections::BTreeSet<String>,
    std::collections::BTreeMap<String, String>,
    std::collections::BTreeMap<String, String>,
    std::collections::BTreeSet<String>,
);

fn plan_roster(conn: &Connection, event_id: &str) -> Result<PlanRoster, EngineError> {
    let participants = ParticipantRepo::list_for_event(conn, event_id)?;
    let active = participants
        .iter()
        .filter(|participant| {
            participant.membership == Membership::Active
                && participant.role == Role::Participant
                && participant.readiness == Readiness::Ready
        })
        .map(|participant| participant.user_id.clone())
        .collect::<std::collections::BTreeSet<_>>();
    let names = participants
        .iter()
        .map(|participant| {
            (
                participant.user_id.clone(),
                participant.display_name.clone(),
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    // D-051: a person who left or was removed keeps their planned rows as
    // gaps, and their seed keeps circulating. The plan can still name them.
    let departed = participants
        .iter()
        .filter(|participant| {
            matches!(
                participant.membership,
                Membership::Left | Membership::Removed
            )
        })
        .map(|participant| participant.user_id.clone())
        .collect::<std::collections::BTreeSet<_>>();
    let owners = TrackRepo::list_for_event(conn, event_id)?
        .into_iter()
        .map(|track| (track.code, track.owner_id))
        .collect::<std::collections::BTreeMap<_, _>>();
    Ok((active, owners, names, departed))
}

fn swapped_assignments(
    assignments: &[PlanAssignmentRecord],
    round: u32,
    track_code: &str,
    participant_id: &str,
) -> Result<Vec<PlanAssignmentRecord>, EngineError> {
    let target = assignments
        .iter()
        .find(|assignment| assignment.round == round && assignment.track_code == track_code)
        .cloned()
        .ok_or_else(|| EngineError::PlanCellNotFound {
            round,
            track: track_code.to_string(),
        })?;
    if target.participant_id == participant_id {
        return Err(EngineError::PlanNoChange);
    }
    let incoming = assignments
        .iter()
        .find(|assignment| assignment.round == round && assignment.participant_id == participant_id)
        .cloned()
        .ok_or(EngineError::PlanParticipantNotInRound)?;
    let displaced = target.participant_id;
    let mut swapped = assignments.to_vec();
    for assignment in &mut swapped {
        if assignment.round == round
            && assignment.track_code == track_code
            && assignment.participant_id == displaced
        {
            assignment.participant_id = participant_id.to_string();
        } else if assignment.round == round
            && assignment.track_code == incoming.track_code
            && assignment.participant_id == participant_id
        {
            assignment.participant_id = displaced.clone();
        }
    }
    Ok(swapped)
}

/// The planner found no complete round. When the first exchange round has a
/// verified Hall certificate, name its blocking tracks and eligible people
/// (MSW-107); otherwise keep the planner error.
///
/// MSW-267: the certificate counts the seen ledger, so the people it names are
/// the people who can still take the track without a repeat.
fn infeasible_plan(
    round: u32,
    rounds: u32,
    active: &[&ParticipantRecord],
    tracks: &[TrackRecord],
    seen: &[(ParticipantId, TrackCode)],
) -> EngineError {
    let ids = active
        .iter()
        .map(|participant| participant.user_id.clone())
        .collect::<std::collections::BTreeSet<_>>();
    let names = active
        .iter()
        .map(|participant| {
            (
                participant.user_id.clone(),
                participant.display_name.clone(),
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    let owners = tracks
        .iter()
        .map(|track| (track.code.clone(), track.owner_id.clone()))
        .collect::<std::collections::BTreeMap<_, _>>();
    if let Some(block) = seen_conflict(round, rounds, active, tracks, seen) {
        return EngineError::PlanBlocked(block);
    }
    match crate::plan_check::check_before_lock(&crate::plan_check::LockInput {
        assignments: &[],
        rounds: 1,
        active: &ids,
        owners: &owners,
        names: &names,
        departed: &std::collections::BTreeSet::new(),
        allow_gaps: false,
        accept_gaps: false,
        levels: &[],
    }) {
        Err(block) if !block.tracks.is_empty() => EngineError::PlanBlocked(block),
        _ => EngineError::Schedule(swap_core::ScheduleError::Infeasible { round }),
    }
}

fn is_seen(seen: &[(ParticipantId, TrackCode)], person: &ParticipantId, track: &TrackCode) -> bool {
    seen.iter()
        .any(|(other_person, other_track)| other_person == person && other_track == track)
}

/// The smallest conflict that the seen ledger causes (MSW-267).
///
/// A track needs one different holder in each round, and no holder may be the
/// owner or a person who already worked the track. When a track has fewer
/// eligible holders than rounds, the event cannot complete and fewer rounds
/// fix it. Otherwise a Hall set of tracks with too few eligible people names
/// the tracks and the people; a fill-in or a smaller roster fixes it.
fn seen_conflict(
    round: u32,
    rounds: u32,
    active: &[&ParticipantRecord],
    tracks: &[TrackRecord],
    seen: &[(ParticipantId, TrackCode)],
) -> Option<crate::plan_check::PlanBlock> {
    // The classic plan gives one track to each person. With free tracks the
    // shape differs, and this certificate does not apply.
    if seen.is_empty() || active.is_empty() || tracks.len() != active.len() {
        return None;
    }
    let eligible: Vec<Vec<usize>> = tracks
        .iter()
        .map(|track| {
            active
                .iter()
                .enumerate()
                .filter(|(_, participant)| {
                    participant.user_id != track.owner_id
                        && !is_seen(
                            seen,
                            &ParticipantId::new(participant.user_id.clone()),
                            &TrackCode::new(track.code.clone()),
                        )
                })
                .map(|(index, _)| index)
                .collect()
        })
        .collect();
    let name_of = |index: usize| active[index].display_name.clone();
    // One exchange round needs every track and every person. Hall's theorem
    // names the tracks that can go only to too few people.
    let mut track_of_person: Vec<Option<usize>> = vec![None; active.len()];
    fn augment(
        track: usize,
        eligible: &[Vec<usize>],
        visited: &mut [bool],
        track_of_person: &mut [Option<usize>],
    ) -> bool {
        for &person in &eligible[track] {
            if visited[person] {
                continue;
            }
            visited[person] = true;
            let free = match track_of_person[person] {
                None => true,
                Some(other) => augment(other, eligible, visited, track_of_person),
            };
            if free {
                track_of_person[person] = Some(track);
                return true;
            }
        }
        false
    }
    let mut unmatched = Vec::new();
    for track in 0..tracks.len() {
        let mut visited = vec![false; active.len()];
        if !augment(track, &eligible, &mut visited, &mut track_of_person) {
            unmatched.push(track);
        }
    }
    if unmatched.is_empty() {
        // A track needs one different holder in each round, so a track with
        // fewer eligible holders than rounds can never finish the event. Fewer
        // rounds is the smallest fix.
        for (index, track) in tracks.iter().enumerate() {
            if eligible[index].len() < rounds as usize {
                let mut people: Vec<String> = eligible[index]
                    .iter()
                    .map(|&person| name_of(person))
                    .collect();
                people.sort();
                return Some(crate::plan_check::PlanBlock {
                    round_no: round + 2,
                    reason: format!(
                        "track {} needs {rounds} different people, but only {} can still take it. Use fewer rounds or add a fill-in",
                        track.code,
                        eligible[index].len()
                    ),
                    tracks: vec![track.code.clone()],
                    eligible: people,
                    holes: Vec::new(),
                });
            }
        }
        return None;
    }
    let mut reached_tracks = unmatched;
    let mut reached_people: Vec<usize> = Vec::new();
    let mut next = 0;
    while next < reached_tracks.len() {
        let track = reached_tracks[next];
        next += 1;
        for &person in &eligible[track] {
            if reached_people.contains(&person) {
                continue;
            }
            reached_people.push(person);
            if let Some(other) = track_of_person[person]
                && !reached_tracks.contains(&other)
            {
                reached_tracks.push(other);
            }
        }
    }
    let mut blocking: Vec<String> = reached_tracks
        .iter()
        .map(|&track| tracks[track].code.clone())
        .collect();
    blocking.sort();
    let mut people: Vec<String> = reached_people
        .iter()
        .map(|&person| name_of(person))
        .collect();
    people.sort();
    let reason = if blocking.len() == 1 {
        format!(
            "track {} has too few people who have not worked it. Add a fill-in, remove a person, or use a different claim cap",
            blocking[0]
        )
    } else {
        "the tracks below have too few people who have not worked them. Add a fill-in, remove a person, or use a different claim cap".to_string()
    };
    Some(crate::plan_check::PlanBlock {
        round_no: round + 2,
        reason,
        tracks: blocking,
        eligible: people,
        holes: Vec::new(),
    })
}

fn validate_plan_assignments(
    assignments: &[PlanAssignmentRecord],
    rounds: u32,
    active: &std::collections::BTreeSet<String>,
    owners: &std::collections::BTreeMap<String, String>,
    departed: &std::collections::BTreeSet<String>,
    allow_gaps: bool,
) -> Result<(), EngineError> {
    let known = |user_id: &String| active.contains(user_id) || departed.contains(user_id);
    let active_tracks = owners
        .iter()
        .filter(|(_, owner)| active.contains(*owner))
        .map(|(track, _)| track.clone())
        .collect::<std::collections::BTreeSet<_>>();
    if active.is_empty() || active_tracks.is_empty() {
        return Err(EngineError::NoParticipants);
    }
    let mut pairs = std::collections::BTreeSet::new();
    for assignment in assignments {
        let owner = owners
            .get(&assignment.track_code)
            .ok_or_else(|| EngineError::TrackNotFound(assignment.track_code.clone()))?;
        if !known(&assignment.participant_id) {
            return Err(EngineError::PlanInvalid(format!(
                "{} is not active and ready",
                assignment.participant_id
            )));
        }
        if !known(owner) {
            return Err(EngineError::PlanInvalid(format!(
                "track {} belongs to an inactive participant",
                assignment.track_code
            )));
        }
        if owner == &assignment.participant_id {
            return Err(EngineError::PlanOwnTrack {
                participant: assignment.participant_id.clone(),
                track: assignment.track_code.clone(),
            });
        }
        if !pairs.insert((
            assignment.participant_id.clone(),
            assignment.track_code.clone(),
        )) {
            return Err(EngineError::PlanRepeat {
                participant: assignment.participant_id.clone(),
                track: assignment.track_code.clone(),
            });
        }
    }
    if !allow_gaps && !departed.is_empty() {
        // A leave (D-051) leaves gaps and can leave one track more than
        // people. Every active person still works once in each round.
        for round in 0..rounds {
            let people = assignments
                .iter()
                .filter(|assignment| assignment.round == round)
                .map(|assignment| assignment.participant_id.as_str())
                .collect::<Vec<_>>();
            let distinct = people
                .iter()
                .copied()
                .collect::<std::collections::BTreeSet<_>>();
            if distinct.len() != people.len() {
                return Err(EngineError::PlanInvalid(format!(
                    "round {round} gives one person two tracks"
                )));
            }
            if !active
                .iter()
                .all(|person| distinct.contains(person.as_str()))
            {
                return Err(EngineError::PlanInvalid(format!(
                    "round {round} is missing an active person"
                )));
            }
        }
    } else if !allow_gaps {
        for round in 0..rounds {
            let people = assignments
                .iter()
                .filter(|assignment| assignment.round == round)
                .map(|assignment| assignment.participant_id.as_str())
                .collect::<std::collections::BTreeSet<_>>();
            let tracks = assignments
                .iter()
                .filter(|assignment| assignment.round == round)
                .map(|assignment| assignment.track_code.as_str())
                .collect::<std::collections::BTreeSet<_>>();
            if people.len() != active.len() || tracks.len() != active_tracks.len() {
                return Err(EngineError::PlanInvalid(format!(
                    "round {round} does not cover every active person and track"
                )));
            }
            if !active.iter().all(|person| people.contains(person.as_str())) {
                return Err(EngineError::PlanInvalid(format!(
                    "round {round} is missing an active person"
                )));
            }
            if !active_tracks
                .iter()
                .all(|track| tracks.contains(track.as_str()))
            {
                return Err(EngineError::PlanInvalid(format!(
                    "round {round} is missing an active track"
                )));
            }
        }
    }
    Ok(())
}

/// List the people in this round who can take the track without breaking a
/// rule. The list is empty when no single-cell swap is valid.
pub fn plan_edit_candidates(
    db: &Db,
    event_id: &str,
    round: u32,
    track_code: &str,
) -> Result<Vec<PlanEditCandidate>, EngineError> {
    let event = load_event(db, event_id)?;
    require_state(
        &event,
        EventState::ScheduleReview,
        "schedule edit",
        "schedule review",
    )?;
    let plan = PlanRepo::latest(db.conn(), event_id)?.ok_or(EngineError::NoPlan)?;
    if round >= plan.rounds {
        return Err(EngineError::RoundOutOfRange {
            round,
            rounds: plan.rounds,
        });
    }
    let assignments = PlanRepo::list_assignments(db.conn(), event_id, plan.version)?;
    let (active, owners, names, departed) = plan_roster(db.conn(), event_id)?;
    let allow_gaps = parse_settings(&event)?.handoff_policy.as_deref() == Some("Flexible");
    validate_plan_assignments(
        &assignments,
        plan.rounds,
        &active,
        &owners,
        &departed,
        allow_gaps,
    )?;
    let target = assignments
        .iter()
        .find(|assignment| assignment.round == round && assignment.track_code == track_code)
        .ok_or_else(|| EngineError::PlanCellNotFound {
            round,
            track: track_code.to_string(),
        })?;
    let mut candidates = Vec::new();
    for assignment in assignments.iter().filter(|assignment| {
        assignment.round == round && assignment.participant_id != target.participant_id
    }) {
        let swapped =
            swapped_assignments(&assignments, round, track_code, &assignment.participant_id)?;
        if validate_plan_assignments(
            &swapped,
            plan.rounds,
            &active,
            &owners,
            &departed,
            allow_gaps,
        )
        .is_ok()
        {
            candidates.push(PlanEditCandidate {
                participant_id: assignment.participant_id.clone(),
                participant_name: names
                    .get(&assignment.participant_id)
                    .cloned()
                    .unwrap_or_else(|| assignment.participant_id.clone()),
                current_track: assignment.track_code.clone(),
            });
        }
    }
    candidates.sort_by(|left, right| left.participant_name.cmp(&right.participant_name));
    Ok(candidates)
}

/// Change one assignment before the event starts.
///
/// The incoming participant and the current holder swap their tracks in this
/// round. The whole plan is validated and a new plan version with a new
/// commitment is written. The old version stays in the database.
pub fn edit_plan_assignment(
    db: &Db,
    event_id: &str,
    round: u32,
    track_code: &str,
    participant_id: &str,
    expected_version: u32,
    now: i64,
) -> Result<ScheduleOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_state(
        &event,
        EventState::ScheduleReview,
        "schedule edit",
        "schedule review",
    )?;
    let plan = PlanRepo::latest(db.conn(), event_id)?.ok_or(EngineError::NoPlan)?;
    if plan.version != expected_version {
        return Err(EngineError::PlanChanged);
    }
    if round >= plan.rounds {
        return Err(EngineError::RoundOutOfRange {
            round,
            rounds: plan.rounds,
        });
    }
    let assignments = PlanRepo::list_assignments(db.conn(), event_id, plan.version)?;
    let (active, owners, _, departed) = plan_roster(db.conn(), event_id)?;
    let allow_gaps = parse_settings(&event)?.handoff_policy.as_deref() == Some("Flexible");
    validate_plan_assignments(
        &assignments,
        plan.rounds,
        &active,
        &owners,
        &departed,
        allow_gaps,
    )?;
    let target = assignments
        .iter()
        .find(|assignment| assignment.round == round && assignment.track_code == track_code)
        .cloned()
        .ok_or_else(|| EngineError::PlanCellNotFound {
            round,
            track: track_code.to_string(),
        })?;
    let displaced = target.participant_id.clone();
    let mut assignments = swapped_assignments(&assignments, round, track_code, participant_id)?;
    validate_plan_assignments(
        &assignments,
        plan.rounds,
        &active,
        &owners,
        &departed,
        allow_gaps,
    )?;

    let version = plan.version + 1;
    for assignment in &mut assignments {
        assignment.plan_version = version;
    }
    let round_model = EventRepo::round_model(db.conn(), event_id)?;
    let secret_hex = EventRepo::secret_hex(db.conn(), event_id)?;
    let pack = event_pack(db.conn(), event_id)?;
    let nonce = random_hex_128()?;
    let seed_owners = if round_model == 1 {
        SeedOwnerRepo::list(db.conn(), event_id, plan.version)?
    } else {
        Vec::new()
    };
    let (commitment, recipe) = if round_model == 1 {
        (
            plan_commitment_v2(&CommitmentInputs {
                event_id,
                plan_version: version,
                total_rounds: plan.rounds + 1,
                exchange_rounds: plan.rounds,
                secret_hex: secret_hex.as_deref().unwrap_or("legacy"),
                nonce: &nonce,
                pack_id: pack.as_ref().map(|pack| pack.id.as_str()),
                settings_json: &plan.settings_json,
                seed_owners: &seed_owners,
                assignments: &assignments,
            }),
            "v2",
        )
    } else {
        let next = PlanRecord {
            event_id: event_id.to_string(),
            version,
            seed: plan.seed,
            rounds: plan.rounds,
            settings_json: plan.settings_json.clone(),
            commitment: String::new(),
            committed_at: now,
            reason: Some("manual edit".to_string()),
        };
        (plan_commitment(&next, &assignments), "v1")
    };
    let mut next = PlanRecord {
        event_id: event_id.to_string(),
        version,
        seed: plan.seed,
        rounds: plan.rounds,
        settings_json: plan.settings_json.clone(),
        commitment: commitment.clone(),
        committed_at: now,
        reason: Some("manual edit".to_string()),
    };
    next.commitment = commitment.clone();

    let transaction = begin(db)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if current.state != EventState::ScheduleReview {
        return Err(EngineError::WrongEventState {
            action: "schedule edit",
            state: current.state,
            expected: "schedule review",
        });
    }
    if PlanRepo::latest(&transaction, event_id)?.map(|latest| latest.version) != Some(plan.version)
    {
        return Err(EngineError::PlanChanged);
    }
    PlanRepo::insert(&transaction, &next)?;
    PlanRepo::set_commitment_meta(
        &transaction,
        event_id,
        version,
        &nonce,
        pack.as_ref().map(|pack| pack.id.as_str()),
        recipe,
    )?;
    if round_model == 1 {
        for (track_code, owner_id) in &seed_owners {
            SeedOwnerRepo::insert(&transaction, event_id, version, track_code, owner_id)?;
        }
    }
    for assignment in &assignments {
        PlanRepo::insert_assignment(&transaction, assignment)?;
    }
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Schedule edited",
        Some(&format!("Plan v{version}")),
        &serde_json::json!({
            "round": round,
            "trackCode": track_code,
            "from": displaced,
            "to": participant_id,
            "commitment": commitment
        })
        .to_string(),
    )?;
    commit(transaction)?;

    Ok(ScheduleOutcome {
        version,
        rounds: plan.rounds,
        commitment,
        fallback: false,
        gaps: 0,
        assignments,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyOutcome {
    pub recipe: String,
    pub commitment: String,
    /// The full SHA-256 of `canonical`.
    pub sha256: String,
    /// The canonical recipe text. The reveal publishes it as `verify.txt`, so
    /// `sha256sum verify.txt` recomputes the seal.
    pub canonical: String,
    pub verified: bool,
}

/// The recipe name and the canonical text of the stored plan.
fn commitment_canonical(
    conn: &Connection,
    event_id: &str,
    plan: &PlanRecord,
    assignments: &[PlanAssignmentRecord],
) -> Result<(String, String), EngineError> {
    let meta =
        PlanRepo::commitment_meta(conn, event_id, plan.version)?.ok_or(EngineError::NoPlan)?;
    let canonical = if meta.recipe == "v2" {
        let secret = EventRepo::secret_hex(conn, event_id)?.unwrap_or_default();
        let owners = SeedOwnerRepo::list(conn, event_id, plan.version)?;
        plan_canonical_text_v2(&CommitmentInputs {
            event_id,
            plan_version: plan.version,
            total_rounds: plan.rounds + 1,
            exchange_rounds: plan.rounds,
            secret_hex: &secret,
            nonce: meta.nonce.as_deref().unwrap_or_default(),
            pack_id: meta.pack_id.as_deref(),
            settings_json: &plan.settings_json,
            seed_owners: &owners,
            assignments,
        })
    } else {
        plan_canonical_text(plan, assignments)
    };
    Ok((meta.recipe, canonical))
}

/// v2 publishes the first 32 hex characters; v1 publishes the full digest.
fn commitment_of(recipe: &str, sha256: &str) -> String {
    if recipe == "v2" {
        sha256[..32].to_string()
    } else {
        sha256.to_string()
    }
}

fn verify_plan_commitment(
    conn: &Connection,
    event_id: &str,
    plan: &PlanRecord,
    assignments: &[PlanAssignmentRecord],
) -> Result<(), EngineError> {
    let (recipe, canonical) = commitment_canonical(conn, event_id, plan, assignments)?;
    if commitment_of(&recipe, &swap_files::sha256_hex(canonical.as_bytes())) != plan.commitment {
        return Err(EngineError::CommitmentMismatch);
    }
    Ok(())
}

/// Recompute the commitment from stored rows. The host and any participant can
/// run this after the reveal.
pub fn verify_commitment(db: &Db, event_id: &str) -> Result<VerifyOutcome, EngineError> {
    let plan = PlanRepo::latest(db.conn(), event_id)?.ok_or(EngineError::NoPlan)?;
    let assignments = PlanRepo::list_assignments(db.conn(), event_id, plan.version)?;
    let (recipe, canonical) = commitment_canonical(db.conn(), event_id, &plan, &assignments)?;
    let sha256 = swap_files::sha256_hex(canonical.as_bytes());
    let verified = commitment_of(&recipe, &sha256) == plan.commitment;
    Ok(VerifyOutcome {
        recipe,
        commitment: plan.commitment,
        sha256,
        canonical,
        verified,
    })
}

/// Run the independent plan check on the latest plan without locking it
/// (MSW-107). `None` means that no plan exists or that the check passes. The
/// host planner shows the block before the host tries to lock.
pub fn plan_lock_check(
    db: &Db,
    event_id: &str,
) -> Result<Option<crate::plan_check::PlanBlock>, EngineError> {
    let event = load_event(db, event_id)?;
    let Some(plan) = PlanRepo::latest(db.conn(), event_id)? else {
        return Ok(None);
    };
    let assignments = PlanRepo::list_assignments(db.conn(), event_id, plan.version)?;
    let (active, owners, names, departed) = plan_roster(db.conn(), event_id)?;
    let settings = parse_settings(&event)?;
    let levels = settings.levels();
    Ok(
        crate::plan_check::check_before_lock(&crate::plan_check::LockInput {
            assignments: &assignments,
            rounds: plan.rounds,
            active: &active,
            owners: &owners,
            names: &names,
            departed: &departed,
            allow_gaps: settings.handoff_policy.as_deref() == Some("Flexible"),
            accept_gaps: false,
            levels: &levels,
        })
        .err(),
    )
}

/// How a person checks `verify.txt` against the published seal code. A
/// participant post never says "commitment" (the participant copy guard).
fn seal_check(recipe: &str) -> &'static str {
    if recipe == "v2" {
        "The first 32 characters of the result must match the seal code."
    } else {
        "The result must match the seal code."
    }
}

/// The text next to `verify.txt` in the reveal post and the verify DM.
pub(crate) fn seal_caption(recipe: &str, commitment: &str) -> String {
    format!(
        "Schedule seal code: `{commitment}`. To check it, run `sha256sum verify.txt`. {}",
        seal_check(recipe)
    )
}

pub fn start_event(db: &Db, event_id: &str, now: i64) -> Result<StartOutcome, EngineError> {
    start_event_inner(db, event_id, None, now, false)
}

/// Lock the schedule and start the event after the host confirmed that the
/// empty cells stay empty (MSW-217). The audit entry names the empty cells.
pub fn start_event_accepting_gaps(
    db: &Db,
    event_id: &str,
    channel_id: Option<&str>,
    now: i64,
) -> Result<StartOutcome, EngineError> {
    start_event_inner(db, event_id, channel_id, now, true)
}

/// Start the event and publish the plan commitment in the announcement
/// channel. The state change and the outbound message commit together.
pub fn start_event_with_channel(
    db: &Db,
    event_id: &str,
    channel_id: Option<&str>,
    now: i64,
) -> Result<StartOutcome, EngineError> {
    start_event_inner(db, event_id, channel_id, now, false)
}

fn start_event_inner(
    db: &Db,
    event_id: &str,
    channel_id: Option<&str>,
    now: i64,
    accept_gaps: bool,
) -> Result<StartOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_state(
        &event,
        EventState::ScheduleReview,
        "event start",
        "schedule review",
    )?;
    let transaction = begin_transition(db, event_id)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if current.state != EventState::ScheduleReview {
        return Err(EngineError::WrongEventState {
            action: "event start",
            state: current.state,
            expected: "schedule review",
        });
    }
    let plan = PlanRepo::latest(&transaction, event_id)?.ok_or(EngineError::NoPlan)?;
    if EventRepo::round_model(&transaction, event_id)? == 1 {
        let seed_round =
            RoundRepo::get(&transaction, event_id, 1)?.ok_or(EngineError::SeedRoundNotOpen)?;
        if seed_round.status != RoundStatus::Closed {
            return Err(EngineError::SeedRoundNotOpen);
        }
    }
    let assignments = PlanRepo::list_assignments(&transaction, event_id, plan.version)?;
    let (active, owners, names, departed) = plan_roster(&transaction, event_id)?;
    let settings = parse_settings(&event)?;
    // MSW-107: the untrusted planner proposes; the independent checker decides.
    // MSW-217: empty cells need an explicit host confirmation.
    let levels = settings.levels();
    let lock_input = crate::plan_check::LockInput {
        assignments: &assignments,
        rounds: plan.rounds,
        active: &active,
        owners: &owners,
        names: &names,
        departed: &departed,
        allow_gaps: settings.handoff_policy.as_deref() == Some("Flexible"),
        accept_gaps,
        levels: &levels,
    };
    crate::plan_check::check_before_lock(&lock_input).map_err(EngineError::PlanBlocked)?;
    let accepted_holes = if accept_gaps {
        crate::plan_check::find_holes(&lock_input)
    } else {
        Vec::new()
    };
    validate_plan_assignments(
        &assignments,
        plan.rounds,
        &active,
        &owners,
        &departed,
        settings.handoff_policy.as_deref() == Some("Flexible") || accept_gaps,
    )?;
    verify_plan_commitment(&transaction, event_id, &plan, &assignments)?;
    let mut cursor = now;
    for index in 0..plan.rounds {
        let final_round = index + 1 == plan.rounds;
        cursor += if final_round {
            settings.final_round_window_secs
        } else {
            settings.round_window_secs
        };
        let round_no = index + 2;
        if RoundRepo::get(&transaction, event_id, round_no)?.is_none() {
            RoundRepo::insert(
                &transaction,
                &EventRoundRecord {
                    event_id: event_id.to_string(),
                    round_no,
                    kind: RoundKind::Exchange,
                    status: RoundStatus::Planned,
                    opened_at: None,
                    closed_at: None,
                    deadline_at: Some(cursor),
                    original_deadline_at: Some(cursor),
                    final_round,
                    deadline_moves: 0,
                },
            )?;
        }
    }
    EventRepo::set_reveal_at(&transaction, event_id, Some(cursor))?;
    let next = current.state.transition_to(EventState::Active)?;
    EventRepo::set_state(&transaction, event_id, next, now)?;
    let effect = channel_id
        .filter(|channel_id| !channel_id.trim().is_empty())
        .map(|channel_id| Effect::Channel {
            channel_id: channel_id.to_string(),
            content: format!(
                "{} is ready. The schedule is locked and the first round opens next. Tracks to edit then arrive in your DMs. Proof code: {} (check it after the reveal).",
                event.name, plan.commitment
            ),
        });
    if let Some(effect) = &effect {
        enqueue_effect(&transaction, event_id, effect, now)?;
    }
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Event started",
        Some(&format!("Plan v{}", plan.version)),
        &serde_json::json!({
            "commitment": plan.commitment,
            "announced": effect.is_some(),
            "acceptedHoles": accepted_holes
                .iter()
                .map(|hole| format!("R{:02} {}", hole.round_no, hole.track_code))
                .collect::<Vec<_>>(),
        })
        .to_string(),
    )?;
    commit(transaction)?;
    status_post::refresh_quietly(db, event_id, channel_id, now);
    Ok(StartOutcome {
        plan_version: plan.version,
        commitment: plan.commitment,
        effects: effect.into_iter().collect(),
    })
}

/// Open the async queue. The start freezes the claim and edit windows
/// (D-033) and sends the first wave, so no participant waits for the daily
/// release.
pub fn start_async_event(
    db: &Db,
    event_id: &str,
    now: i64,
) -> Result<AsyncWaveOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_state(
        &event,
        EventState::ScheduleReview,
        "async event start",
        "schedule review",
    )?;
    if parse_settings(&event)?.mode != Mode::Async {
        return Err(EngineError::NotAsyncMode);
    }
    let settings = parse_settings(&event)?;
    let participants = ParticipantRepo::list_for_event(db.conn(), event_id)?;
    let people = participants
        .iter()
        .filter(|participant| {
            participant.membership == Membership::Active && participant.role == Role::Participant
        })
        .count();
    let tracks = TrackRepo::list_for_event(db.conn(), event_id)?.len();
    if people != tracks
        || settings
            .async_expected_songs
            .is_some_and(|expected| expected as usize != tracks)
    {
        return Err(EngineError::AsyncTargetMismatch {
            people,
            tracks,
            expected: settings.async_expected_songs,
        });
    }
    if let Some(claims) = settings.async_claims_per_participant
        && claims as usize >= tracks
    {
        return Err(EngineError::AsyncClaimTarget { claims, tracks });
    }
    let transaction = begin_transition(db, event_id)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if current.state != EventState::ScheduleReview {
        return Err(EngineError::WrongEventState {
            action: "async event start",
            state: current.state,
            expected: "schedule review",
        });
    }
    EventRepo::set_state(&transaction, event_id, EventState::Active, now)?;
    MetaRepo::remove(&transaction, &async_release_stop_key(event_id))?;
    let wave = dispatch_async_wave_in(&transaction, event_id, now, "Host")?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Event started",
        None,
        &serde_json::json!({ "mode": "async", "offers": wave.offers }).to_string(),
    )?;
    commit(transaction)?;
    Ok(wave)
}

/// Stop the async queue. The host keeps the event active, but the queue sends
/// no further offers until a new start. Open offers and claimed turns finish
/// (D-033).
pub fn stop_async_event(db: &Db, event_id: &str, now: i64) -> Result<(), EngineError> {
    let event = load_event(db, event_id)?;
    require_state(&event, EventState::Active, "async queue stop", "active")?;
    if parse_settings(&event)?.mode != Mode::Async {
        return Err(EngineError::NotAsyncMode);
    }
    let transaction = begin_transition(db, event_id)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if current.state != EventState::Active {
        return Err(EngineError::WrongEventState {
            action: "async queue stop",
            state: current.state,
            expected: "active",
        });
    }
    MetaRepo::set(&transaction, &async_release_stop_key(event_id), "1")?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Async queue stopped",
        None,
        "{}",
    )?;
    commit(transaction)?;
    Ok(())
}

fn async_release_stop_key(event_id: &str) -> String {
    format!("async-stop:{event_id}")
}

fn async_queue_stopped(conn: &Connection, event_id: &str) -> Result<bool, EngineError> {
    Ok(MetaRepo::get(conn, &async_release_stop_key(event_id))?.is_some())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsyncGap {
    pub track_code: String,
    pub participant_id: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsyncCoverage {
    pub tracks: usize,
    pub participants: usize,
    pub exposed_pairs: usize,
    pub possible_pairs: usize,
    /// Pairs with an offer that is still open. Exposed, offered, and gaps
    /// cover every possible pair, so a screen can add them up.
    pub offered_pairs: usize,
    pub claimed_handoffs: usize,
    pub target_handoffs: usize,
    /// Seen pairs whose turn ended without a submitted edit: a claimed
    /// deadline miss, a claim-then-skip, or a leave (MSW-280).
    pub missed_edits: usize,
    /// Claims a person can still take. Every queue line reads this number.
    pub waiting_claims: usize,
    pub gaps: Vec<AsyncGap>,
}

/// Coverage and gaps for the async queue. A pair is exposed when the seen
/// ledger has a claim or a claimed miss. Expired offers and pre-claim skips
/// are gaps. Full pair coverage is T*(P-1) when nobody touches their own
/// track.
pub fn set_participant_ready(
    db: &Db,
    event_id: &str,
    user_id: &str,
    ready: bool,
    now: i64,
) -> Result<(), EngineError> {
    let event = load_event(db, event_id)?;
    require_open_event(&event, "ready")?;
    let transaction = begin(db)?;
    let mut participant = ParticipantRepo::get(&transaction, event_id, user_id)?
        .ok_or_else(|| EngineError::ParticipantNotFound(user_id.to_string()))?;
    participant.readiness = if ready {
        Readiness::Ready
    } else {
        Readiness::Paused
    };
    participant.updated_at = now;
    ParticipantRepo::upsert(&transaction, &participant)?;
    if ready {
        let reset = ExpiryStateRepo::reset(&transaction, event_id, user_id)?;
        AuditRepo::insert(
            &transaction,
            event_id,
            now,
            "Participant",
            "Participant ready",
            Some(user_id),
            &serde_json::json!({ "expiryStrikesReset": reset }).to_string(),
        )?;
        if reset {
            AuditRepo::insert(
                &transaction,
                event_id,
                now,
                "Participant",
                "Expiry state reset",
                Some(user_id),
                "{}",
            )?;
        }
    } else {
        AuditRepo::insert(
            &transaction,
            event_id,
            now,
            "Participant",
            "Participant paused",
            Some(user_id),
            "{}",
        )?;
    }
    commit(transaction)?;
    status_post::refresh_quietly(db, event_id, None, now);
    Ok(())
}

pub fn async_coverage(db: &Db, event_id: &str) -> Result<AsyncCoverage, EngineError> {
    let event = load_event(db, event_id)?;
    if parse_settings(&event)?.mode != Mode::Async {
        return Err(EngineError::NotAsyncMode);
    }
    let settings = parse_settings(&event)?;
    let participants: Vec<ParticipantRecord> =
        ParticipantRepo::list_for_event(db.conn(), event_id)?
            .into_iter()
            .filter(|participant| {
                participant.membership == Membership::Active
                    && participant.role == Role::Participant
            })
            .collect();
    let tracks = TrackRepo::list_for_event(db.conn(), event_id)?;
    let seen = SeenRepo::list_for_event(db.conn(), event_id)?;
    let assignments = AssignmentRepo::list_for_event(db.conn(), event_id)?;
    let target_claims =
        crate::counts::claim_cap(settings.async_claims_per_participant, tracks.len());
    let seen_per_person = claims_by_person(&seen);
    let mut gaps = Vec::new();
    for track in &tracks {
        for participant in &participants {
            if track.owner_id == participant.user_id {
                continue;
            }
            if seen.iter().any(|pair| {
                pair.track_code == track.code && pair.participant_id == participant.user_id
            }) {
                continue;
            }
            let latest = assignments
                .iter()
                .filter(|assignment| {
                    assignment.track_code == track.code
                        && assignment.participant_id == participant.user_id
                })
                .max_by_key(|assignment| assignment.updated_at);
            if latest.is_some_and(|assignment| {
                matches!(
                    assignment.status,
                    AssignmentStatus::Offered
                        | AssignmentStatus::Claimed
                        | AssignmentStatus::Overdue
                )
            }) {
                continue;
            }
            let reason = match latest.map(|assignment| assignment.status) {
                Some(AssignmentStatus::Expired) => "expired",
                Some(AssignmentStatus::SkippedBeforeClaim) => "skipped before claim",
                _ => {
                    if seen_per_person
                        .get(participant.user_id.as_str())
                        .copied()
                        .unwrap_or(0)
                        >= target_claims
                    {
                        "claim cap"
                    } else {
                        "not offered"
                    }
                }
            };
            gaps.push(AsyncGap {
                track_code: track.code.clone(),
                participant_id: participant.user_id.clone(),
                reason: reason.to_string(),
            });
        }
    }
    let offered_pairs = assignments
        .iter()
        .filter(|assignment| assignment.status == AssignmentStatus::Offered)
        .map(|assignment| {
            (
                assignment.track_code.as_str(),
                assignment.participant_id.as_str(),
            )
        })
        .collect::<HashSet<_>>()
        .len();
    let claims = crate::counts::claims(&seen);
    // Measured from the same pairs the gaps enumerate, so a leaver moves both
    // the waiting line and the gap line (MSW-285).
    let possible_pairs = gaps.len() + claims + offered_pairs;
    Ok(AsyncCoverage {
        tracks: tracks.len(),
        participants: participants.len(),
        exposed_pairs: claims,
        possible_pairs,
        offered_pairs,
        claimed_handoffs: claims,
        target_handoffs: participants.len().saturating_mul(target_claims),
        missed_edits: assignments
            .iter()
            .filter(|assignment| assignment.status == AssignmentStatus::SkippedAfterClaim)
            .map(|assignment| {
                (
                    assignment.track_code.as_str(),
                    assignment.participant_id.as_str(),
                )
            })
            .collect::<HashSet<_>>()
            .len(),
        waiting_claims: crate::counts::waiting_claims(
            &participants,
            &seen,
            target_claims,
            offered_pairs,
        ),
        gaps,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AsyncRelease {
    pub next_wave: u32,
    pub next_at: i64,
}

fn async_release_parts(settings: &EventSettings) -> (u32, u32) {
    settings
        .async_release_time
        .as_deref()
        .and_then(|value| {
            let hour = value.get(..2)?.parse::<u32>().ok()?;
            let minute = value.get(3..)?.parse::<u32>().ok()?;
            Some((hour, minute))
        })
        .unwrap_or((18, 0))
}

/// The two daily wave labels for a screen, from the one release setting and
/// the one wave offset. `next_async_release` uses the same settings.
pub fn async_release_wall_times(settings: &EventSettings) -> (String, String) {
    let (hour, minute) = async_release_parts(settings);
    let minutes_in_day = 24 * 60;
    let first = i64::from(hour) * 60 + i64::from(minute);
    let offset = settings.async_wave_offset_secs / 60;
    let second = (first + offset).rem_euclid(minutes_in_day);
    let label = |total: i64| format!("{:02}:{:02}", total / 60, total % 60);
    (label(first), label(second))
}

fn release_zone(settings: &EventSettings) -> Tz {
    settings
        .host_timezone
        .as_deref()
        .and_then(|zone| zone.parse::<Tz>().ok())
        .unwrap_or(chrono_tz::UTC)
}

/// The UTC instant of one local wall-clock time (D-042).
///
/// A time in a spring-forward gap moves forward to the first valid local time.
/// A time in a fall-back overlap uses the earlier offset.
fn local_release_instant(date: NaiveDate, hour: u32, minute: u32, zone: Tz) -> i64 {
    let naive = date.and_hms_opt(hour, minute, 0).unwrap_or_else(|| {
        // A hand-edited settings row can hold an impossible time. Use the
        // documented default instead of panicking.
        date.and_hms_opt(18, 0, 0)
            .expect("18:00 is always a valid wall-clock time")
    });
    match zone.from_local_datetime(&naive) {
        chrono::LocalResult::Single(value) => value.timestamp(),
        chrono::LocalResult::Ambiguous(earliest, _) => earliest.timestamp(),
        chrono::LocalResult::None => {
            // The wall-clock time is inside a spring-forward gap. Move the
            // time forward by the width of the gap, which keeps the minute.
            for step in 1..=180 {
                let shifted = naive + ChronoDuration::minutes(step);
                match zone.from_local_datetime(&shifted) {
                    chrono::LocalResult::Single(first_valid) => {
                        let before = first_valid - ChronoDuration::minutes(1);
                        let width = i64::from(
                            first_valid.offset().fix().local_minus_utc()
                                - before.offset().fix().local_minus_utc(),
                        );
                        let adjusted = naive + ChronoDuration::seconds(width);
                        return match zone.from_local_datetime(&adjusted) {
                            chrono::LocalResult::Single(value) => value.timestamp(),
                            chrono::LocalResult::Ambiguous(earliest, _) => earliest.timestamp(),
                            chrono::LocalResult::None => first_valid.timestamp(),
                        };
                    }
                    chrono::LocalResult::Ambiguous(earliest, _) => return earliest.timestamp(),
                    chrono::LocalResult::None => {}
                }
            }
            naive.and_utc().timestamp()
        }
    }
}

/// The first wave of the release day that contains `now`, and that local day.
fn async_release_anchor(settings: &EventSettings, now: i64) -> (i64, NaiveDate) {
    let (hour, minute) = async_release_parts(settings);
    let zone = release_zone(settings);
    let local_now = Utc
        .timestamp_opt(now, 0)
        .single()
        .unwrap_or_else(|| Utc.timestamp_opt(0, 0).unwrap())
        .with_timezone(&zone);
    let date = local_now.date_naive();
    (local_release_instant(date, hour, minute, zone), date)
}

/// The next release wave after `now`, with the local date that names its
/// wave key (MSW-113).
fn next_release_after(settings: &EventSettings, now: i64) -> (u32, i64, NaiveDate) {
    let (first, date) = async_release_anchor(settings, now);
    let second = first + settings.async_wave_offset_secs;
    if now < first {
        (1, first, date)
    } else if now < second {
        (2, second, date)
    } else {
        let (hour, minute) = async_release_parts(settings);
        let tomorrow = date.succ_opt().unwrap_or(date);
        (
            1,
            local_release_instant(tomorrow, hour, minute, release_zone(settings)),
            tomorrow,
        )
    }
}

/// The next release wave at or after `now`. A pause that starts exactly on a
/// release instant still owes that wave.
fn release_at_or_after(settings: &EventSettings, now: i64) -> (u32, i64, NaiveDate) {
    let (first, date) = async_release_anchor(settings, now);
    let second = first + settings.async_wave_offset_secs;
    if now <= first {
        (1, first, date)
    } else if now <= second {
        (2, second, date)
    } else {
        let (hour, minute) = async_release_parts(settings);
        let tomorrow = date.succ_opt().unwrap_or(date);
        (
            1,
            local_release_instant(tomorrow, hour, minute, release_zone(settings)),
            tomorrow,
        )
    }
}

fn release_meta_key(event_id: &str, wave: u32, date: &str) -> String {
    format!("async-release:{event_id}:{date}:{wave}")
}

pub fn next_async_release(db: &Db, event_id: &str, now: i64) -> Result<AsyncRelease, EngineError> {
    let event = load_event(db, event_id)?;
    let settings = parse_settings(&event)?;
    if settings.mode != Mode::Async {
        return Err(EngineError::NotAsyncMode);
    }
    // A paused release keeps its moved wall time until the next tick sends it.
    if let Some(pending) = paused_release(db, event_id)? {
        return Ok(AsyncRelease {
            next_wave: pending.wave,
            next_at: pending.at,
        });
    }
    let (next_wave, next_at, _) = next_release_after(&settings, now);
    Ok(AsyncRelease { next_wave, next_at })
}

/// One release wave that the pause moved forward. The record survives until
/// the wave is sent, so a restart still sends it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct PausedRelease {
    wave: u32,
    at: i64,
    /// The local day that names the wave key, as `YYYY-MM-DD`.
    date: String,
}

fn paused_release(db: &Db, event_id: &str) -> Result<Option<PausedRelease>, EngineError> {
    let Some(raw) = MetaRepo::get(db.conn(), &pause_release_key(event_id))? else {
        return Ok(None);
    };
    Ok(Some(serde_json::from_str(&raw)?))
}

/// Dispatch the release wave that is due now. The host can call this from the
/// periodic worker. It never sends the same wave twice for one local day.
pub fn dispatch_async_release(
    db: &Db,
    event_id: &str,
    now: i64,
) -> Result<AsyncWaveOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    let settings = parse_settings(&event)?;
    if settings.mode != Mode::Async {
        return Err(EngineError::NotAsyncMode);
    }
    // A moved release keeps its own wave and its own day key. It never
    // dispatches before the moved wall time (MSW-113).
    if let Some(pending) = paused_release(db, event_id)? {
        if now < pending.at {
            return Ok(AsyncWaveOutcome {
                offers: 0,
                effects: Vec::new(),
                skips: Vec::new(),
            });
        }
        require_state(&event, EventState::Active, "async release", "active")?;
        let key = release_meta_key(event_id, pending.wave, &pending.date);
        let outcome = dispatch_release_wave(db, event_id, now, pending.wave, &key)?;
        MetaRepo::remove(db.conn(), &pause_release_key(event_id))?;
        return Ok(outcome.unwrap_or_default());
    }
    let (first, date) = async_release_anchor(&settings, now);
    let second = first + settings.async_wave_offset_secs;
    let wave = if now >= second {
        2
    } else if now >= first {
        1
    } else {
        return Ok(AsyncWaveOutcome {
            offers: 0,
            effects: Vec::new(),
            skips: Vec::new(),
        });
    };
    let key = release_meta_key(event_id, wave, &date.format("%Y-%m-%d").to_string());
    require_state(&event, EventState::Active, "async release", "active")?;
    Ok(dispatch_release_wave(db, event_id, now, wave, &key)?.unwrap_or_default())
}

/// Send one release wave and record its day key in the same transaction.
/// `None` means the wave already went out.
fn dispatch_release_wave(
    db: &Db,
    event_id: &str,
    now: i64,
    wave: u32,
    key: &str,
) -> Result<Option<AsyncWaveOutcome>, EngineError> {
    // The wave, the wave mark, and the audit commit together, so a failure
    // cannot send a wave twice or lose its mark.
    let transaction = begin(db)?;
    if MetaRepo::get(&transaction, key)?.is_some() {
        return Ok(None);
    }
    // A stopped queue sends no wave. The check reads the stop mark after
    // BEGIN IMMEDIATE, so a stop that commits first wins (MSW-279).
    if async_queue_stopped(&transaction, event_id)? {
        return Ok(None);
    }
    let sent = dispatch_async_wave_in(&transaction, event_id, now, "worker").and_then(|outcome| {
        MetaRepo::set(&transaction, key, "1")?;
        AuditRepo::insert(
            &transaction,
            event_id,
            now,
            "worker",
            "Async release batch",
            Some(&format!("Batch {}", wave)),
            &serde_json::json!({ "wave": wave, "offers": outcome.offers }).to_string(),
        )?;
        Ok(outcome)
    });
    match sent {
        Ok(outcome) => {
            commit(transaction)?;
            Ok(Some(outcome))
        }
        Err(error) => {
            // The wave rolls back and runs again at the next tick. The host
            // log gets one entry for each failed wave (MSW-147).
            drop(transaction);
            record_failed_wave(db, event_id, key, wave, &error, now)?;
            Err(error)
        }
    }
}

fn record_failed_wave(
    db: &Db,
    event_id: &str,
    key: &str,
    wave: u32,
    error: &EngineError,
    now: i64,
) -> Result<(), EngineError> {
    let failed_key = format!("{key}:failed");
    let transaction = begin(db)?;
    if MetaRepo::get(&transaction, &failed_key)?.is_some() {
        return Ok(());
    }
    MetaRepo::set(&transaction, &failed_key, "1")?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "worker",
        "Async release batch failed",
        Some(&format!("Batch {}", wave)),
        &serde_json::json!({ "wave": wave, "error": error.to_string() }).to_string(),
    )?;
    commit(transaction)
}

pub fn dispatch_async_wave(
    db: &Db,
    event_id: &str,
    now: i64,
) -> Result<AsyncWaveOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_open_event(&event, "async dispatch")?;
    if parse_settings(&event)?.mode != Mode::Async {
        return Err(EngineError::NotAsyncMode);
    }
    let transaction = begin(db)?;
    if async_queue_stopped(&transaction, event_id)? {
        return Err(EngineError::AsyncQueueStopped);
    }
    let outcome = dispatch_async_wave_in(&transaction, event_id, now, "Host")?;
    commit(transaction)?;
    Ok(outcome)
}

/// How many offers a batch sent now would make. The preview runs the real
/// batch in a transaction and rolls it back, so the count is the count of the
/// batch, never a guess (D-079), and nothing changes. A stopped queue sends no
/// batch, so its preview is 0. The host's next call reads it: a call to send a
/// batch that sends nothing is a dead end.
pub fn async_wave_preview(db: &Db, event_id: &str, now: i64) -> Result<usize, EngineError> {
    let event = load_event(db, event_id)?;
    require_state(&event, EventState::Active, "async batch preview", "active")?;
    if parse_settings(&event)?.mode != Mode::Async {
        return Err(EngineError::NotAsyncMode);
    }
    // Deferred: the mission poll reads this, and a read must not wait for the
    // write lock before it writes the rows that it rolls back.
    let transaction = Transaction::new_unchecked(db.conn(), TransactionBehavior::Deferred)
        .map_err(DbError::from)?;
    if async_queue_stopped(&transaction, event_id)? {
        return Ok(0);
    }
    let offers = dispatch_async_wave_in(&transaction, event_id, now, "preview")?.offers;
    transaction.rollback().map_err(DbError::from)?;
    Ok(offers)
}

/// The readiness pass of an async wave: who can receive an offer now, and
/// why each other person waits.
struct ReadinessPass<'a> {
    conn: &'a Connection,
    event_id: &'a str,
    now: i64,
    participants: &'a [ParticipantRecord],
    states: &'a HashMap<&'a str, &'a ExpiryStateRecord>,
    claims: &'a HashMap<&'a str, usize>,
    settings: &'a EventSettings,
    locked_at: i64,
}

impl<'a> ReadinessPass<'a> {
    fn run(&self) -> Result<(Vec<&'a ParticipantRecord>, Vec<AsyncSkip>), EngineError> {
        let mut ready: Vec<&ParticipantRecord> = Vec::new();
        let mut skips: Vec<AsyncSkip> = Vec::new();
        for participant in self.participants {
            if participant.membership != Membership::Active
                || participant.readiness != Readiness::Ready
            {
                continue;
            }
            if crate::blocks::is_blocked(self.conn, self.event_id, &participant.user_id)? {
                skips.push(AsyncSkip {
                    participant_id: participant.user_id.clone(),
                    reason: "the person is on the block list".to_string(),
                });
                continue;
            }
            if let Some(until) = self
                .states
                .get(participant.user_id.as_str())
                .and_then(|state| state.cooldown_until)
                && until > self.now
            {
                skips.push(AsyncSkip {
                    participant_id: participant.user_id.clone(),
                    reason: format!(
                        "the expiry cooldown runs until {until}; the queue waits {}",
                        human_duration(until - self.now)
                    ),
                });
                continue;
            }
            // REQ-ASYNC-004: the claim cap is a hard limit (MSW-153). A person
            // who joined with a late seed has one more claim (MSW-091).
            if let Some(cap) = self
                .settings
                .async_claims_per_participant
                .map(|cap| cap + u32::from(participant.created_at > self.locked_at))
                && self
                    .claims
                    .get(participant.user_id.as_str())
                    .copied()
                    .unwrap_or(0)
                    >= cap as usize
            {
                skips.push(AsyncSkip {
                    participant_id: participant.user_id.clone(),
                    reason: format!("the claim cap of {cap} is reached"),
                });
                // Tell the participant once, not at every wave.
                let told = format!("claim-cap-dm:{}:{}", self.event_id, participant.user_id);
                if MetaRepo::get(self.conn, &told)?.is_none() {
                    MetaRepo::set(self.conn, &told, "1")?;
                    enqueue_effect(
                        self.conn,
                        self.event_id,
                        &Effect::Dm {
                            user_id: participant.user_id.clone(),
                            content: format!(
                                "You have no claims left in this event: you took all {cap} tracks you can get. No more tracks come to you. You do not need to do anything until the reveal."
                            ),
                        },
                        self.now,
                    )?;
                }
                continue;
            }
            ready.push(participant);
        }
        Ok((ready, skips))
    }
}

/// One async wave inside the caller's write transaction. Every input is read
/// here, after BEGIN IMMEDIATE, so a pause, a leave, or an expiry that
/// another writer commits first is visible to the wave (MSW-156).
fn dispatch_async_wave_in(
    conn: &Connection,
    event_id: &str,
    now: i64,
    actor: &str,
) -> Result<AsyncWaveOutcome, EngineError> {
    let event = EventRepo::get(conn, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if event.state != EventState::Active {
        return Err(EngineError::WrongEventState {
            action: "async dispatch",
            state: event.state,
            expected: "active",
        });
    }
    let settings = parse_settings(&event)?;
    if settings.mode != Mode::Async {
        return Err(EngineError::NotAsyncMode);
    }
    let participants = ParticipantRepo::list_for_event(conn, event_id)?;
    // A person or a track that came after the roster lock is late (MSW-091).
    let locked_at = EventRepo::seed_round_closed_at(conn, event_id)?.unwrap_or(i64::MAX);
    let expiry_states = ExpiryStateRepo::list_for_event(conn, event_id)?;
    let state_by_person: HashMap<&str, &ExpiryStateRecord> = expiry_states
        .iter()
        .map(|state| (state.participant_id.as_str(), state))
        .collect();
    let seen_pairs = SeenRepo::list_for_event(conn, event_id)?;
    let claims = claims_by_person(&seen_pairs);
    let (ready, mut skips) = ReadinessPass {
        conn,
        event_id,
        now,
        participants: &participants,
        states: &state_by_person,
        claims: &claims,
        settings: &settings,
        locked_at,
    }
    .run()?;
    if ready.is_empty() {
        return Ok(AsyncWaveOutcome {
            offers: 0,
            effects: Vec::new(),
            skips,
        });
    }
    let assignments = AssignmentRepo::list_for_event(conn, event_id)?;
    let active = AssignmentRepo::list_active(conn, event_id)?;
    let active_people: HashSet<&str> = active
        .iter()
        .map(|assignment| assignment.participant_id.as_str())
        .collect();
    let active_tracks: HashSet<&str> = active
        .iter()
        .map(|assignment| assignment.track_code.as_str())
        .collect();
    let seen: HashSet<(&str, &str)> = seen_pairs
        .iter()
        .map(|pair| (pair.track_code.as_str(), pair.participant_id.as_str()))
        .collect();
    let expired_pairs = ExpiredPairRepo::list_for_event(conn, event_id)?;
    let expired: HashMap<(&str, &str), &ExpiredPairRecord> = expired_pairs
        .iter()
        .map(|pair| {
            (
                (pair.track_code.as_str(), pair.participant_id.as_str()),
                pair,
            )
        })
        .collect();
    let tracks: Vec<TrackRecord> = TrackRepo::list_for_event(conn, event_id)?
        .into_iter()
        .filter(|track| {
            !matches!(track.state, TrackState::Final | TrackState::Retired)
                && !active_tracks.contains(track.code.as_str())
        })
        .collect();

    let mut holders: HashMap<&str, HashSet<&str>> = HashMap::new();
    for track in &tracks {
        holders
            .entry(track.code.as_str())
            .or_default()
            .insert(track.owner_id.as_str());
    }
    for assignment in &assignments {
        if assignment.claimed_at.is_some()
            || matches!(
                assignment.status,
                AssignmentStatus::Claimed | AssignmentStatus::Submitted | AssignmentStatus::Overdue
            )
        {
            holders
                .entry(assignment.track_code.as_str())
                .or_default()
                .insert(assignment.participant_id.as_str());
        }
    }
    let mut pair_counts: HashMap<(&str, &str), u32> = HashMap::new();
    for set in holders.values() {
        let mut people: Vec<&str> = set.iter().copied().collect();
        people.sort_unstable();
        for left in 0..people.len() {
            for right in (left + 1)..people.len() {
                *pair_counts
                    .entry(ordered_pair(people[left], people[right]))
                    .or_default() += 1;
            }
        }
    }

    let ready_people: Vec<ParticipantId> = ready
        .iter()
        .filter(|participant| !active_people.contains(participant.user_id.as_str()))
        .map(|participant| ParticipantId::new(participant.user_id.clone()))
        .collect();
    let pair_meetings = |participant: &str, track: &str| -> u32 {
        let mut meetings = 0u32;
        if let Some(people) = holders.get(track) {
            for other in people {
                if *other == participant {
                    continue;
                }
                meetings += pair_counts
                    .get(&ordered_pair(participant, other))
                    .copied()
                    .unwrap_or(0);
            }
        }
        meetings
    };
    // A late track in a capped event goes first until it has its minimum
    // editors (MSW-091). A late track is one that joined after the roster
    // lock.
    let below_minimum: HashSet<&str> = match settings.async_claims_per_participant {
        Some(cap) => {
            let minimum = (cap as usize).min(participants.len().saturating_sub(1));
            tracks
                .iter()
                .filter(|track| track.created_at > locked_at)
                .filter(|track| {
                    seen_pairs
                        .iter()
                        .filter(|pair| pair.track_code == track.code)
                        .count()
                        < minimum
                })
                .map(|track| track.code.as_str())
                .collect()
        }
        None => HashSet::new(),
    };
    // The base options exclude every expired pair. The re-offer setting can
    // add a pair back: after the pair cooldown, or as a last resort when no
    // other person can take the track (MSW-085).
    let mut base: BTreeMap<ParticipantId, Vec<AsyncCandidate>> = BTreeMap::new();
    for participant in &ready_people {
        let mut options = Vec::new();
        for track in &tracks {
            if track.owner_id == participant.0
                || seen.contains(&(track.code.as_str(), participant.0.as_str()))
                || expired.contains_key(&(track.code.as_str(), participant.0.as_str()))
            {
                continue;
            }
            options.push(AsyncCandidate {
                track: TrackCode::new(track.code.clone()),
                pair_meetings: pair_meetings(&participant.0, track.code.as_str()),
                below_minimum: below_minimum.contains(track.code.as_str()),
            });
        }
        if !options.is_empty() {
            base.insert(participant.clone(), options);
        }
    }
    let tracks_with_candidate: HashSet<String> = base
        .values()
        .flat_map(|options| options.iter().map(|candidate| candidate.track.0.clone()))
        .collect();
    let mut offer_reasons: HashMap<(String, String), &'static str> = HashMap::new();
    let mut candidates = base;
    for participant in &ready_people {
        let mut options = candidates.get(participant).cloned().unwrap_or_default();
        for track in &tracks {
            if track.owner_id == participant.0
                || seen.contains(&(track.code.as_str(), participant.0.as_str()))
            {
                continue;
            }
            let Some(pair) = expired.get(&(track.code.as_str(), participant.0.as_str())) else {
                continue;
            };
            let (allowed, reason) = match settings.reoffer_after_expiry {
                ReofferAfterExpiry::Never => (false, "the re-offer rule is never"),
                ReofferAfterExpiry::AfterCooldown => {
                    let host_waiting = pair.last_assignment_id.as_deref().is_some_and(|id| {
                        HostDecisionRepo::open_for_assignment(conn, id, "expiry")
                            .ok()
                            .flatten()
                            .is_some()
                    });
                    (
                        !host_waiting && pair.cooldown_until.is_none_or(|until| until <= now),
                        "re-offer after the cooldown",
                    )
                }
                ReofferAfterExpiry::LastResort => (
                    !tracks_with_candidate.contains(&track.code),
                    "re-offer as a last resort",
                ),
                ReofferAfterExpiry::HostDecides => (false, "the host decides the re-offer"),
            };
            if !allowed
                || options
                    .iter()
                    .any(|candidate| candidate.track.0 == track.code)
            {
                continue;
            }
            options.push(AsyncCandidate {
                track: TrackCode::new(track.code.clone()),
                pair_meetings: pair_meetings(&participant.0, track.code.as_str()),
                below_minimum: below_minimum.contains(track.code.as_str()),
            });
            offer_reasons.insert((participant.0.clone(), track.code.clone()), reason);
        }
        if !options.is_empty() {
            candidates.insert(participant.clone(), options);
        }
    }

    let choices = choose_async_offers(
        &ready_people,
        &candidates,
        event.seed.wrapping_add(now as u64),
    );
    let chosen: HashSet<&str> = choices
        .iter()
        .map(|choice| choice.participant.0.as_str())
        .collect();
    for participant in &ready_people {
        if !chosen.contains(participant.0.as_str()) {
            skips.push(AsyncSkip {
                participant_id: participant.0.clone(),
                reason: format!(
                    "no eligible track under the re-offer rule {:?}",
                    settings.reoffer_after_expiry
                ),
            });
        }
    }
    if choices.is_empty() {
        return Ok(AsyncWaveOutcome {
            offers: 0,
            effects: Vec::new(),
            skips,
        });
    }
    let round = assignments
        .iter()
        .map(|assignment| assignment.round)
        .max()
        .map(|round| round + 1)
        .unwrap_or(0);
    let mut effects = Vec::with_capacity(choices.len());
    for choice in &choices {
        let id = assignment_id(event_id, round, &choice.track.0);
        let due_at = now + settings.claim_window_secs;
        if let Err(error) = insert_offer(
            conn,
            &AssignmentRecord {
                id: id.clone(),
                event_id: event_id.to_string(),
                track_code: choice.track.0.clone(),
                participant_id: choice.participant.0.clone(),
                round,
                status: AssignmentStatus::Offered,
                offered_at: now,
                claimed_at: None,
                due_at: Some(due_at),
                submitted_at: None,
                created_at: now,
                updated_at: now,
                extension_secs: 0,
                claim_deadline_at: Some(due_at),
                late_by_host: false,
            },
        ) {
            if matches!(error, EngineError::SeenPairOffer { .. }) {
                AuditRepo::insert(
                    conn,
                    event_id,
                    now,
                    "worker",
                    "Async empty spot skipped",
                    Some(&choice.track.0),
                    &serde_json::json!({
                        "round": round,
                        "trackCode": choice.track.0,
                        "participantId": choice.participant.0,
                        "reason": "the seen ledger already has this pair",
                    })
                    .to_string(),
                )?;
                continue;
            }
            return Err(error);
        }
        let reason = offer_reasons
            .get(&(choice.participant.0.clone(), choice.track.0.clone()))
            .copied()
            .unwrap_or("eligible track");
        AuditRepo::insert(
            conn,
            event_id,
            now,
            "worker",
            "Async offer",
            Some(&choice.track.0),
            &serde_json::json!({
                "round": round,
                "trackCode": choice.track.0,
                "participantId": choice.participant.0,
                "reason": reason,
            })
            .to_string(),
        )?;
        move_track(conn, event_id, &choice.track.0, TrackState::Offered)?;
        let effect = Effect::Offer {
            user_id: choice.participant.0.clone(),
            event_id: event_id.to_string(),
            assignment_id: id,
            track_code: choice.track.0.clone(),
            due_at,
            claim_window_secs: settings.claim_window_secs,
        };
        enqueue_effect(conn, event_id, &effect, now)?;
        effects.push(effect);
    }
    AuditRepo::insert(
        conn,
        event_id,
        now,
        actor,
        "Async batch sent",
        None,
        &serde_json::json!({
            "offers": effects.len(),
            "round": round,
            "reason": if actor == "Host" {
                "The host sent a batch of async offers."
            } else {
                "The bot sent a batch of async offers."
            },
            "skips": skips.iter().map(|skip| serde_json::json!({
                "participantId": skip.participant_id,
                "reason": skip.reason,
            })).collect::<Vec<_>>(),
        })
        .to_string(),
    )?;
    Ok(AsyncWaveOutcome {
        offers: effects.len(),
        effects,
        skips,
    })
}

/// The claims of each participant: every seen pair, so a claim, a
/// submission, and a skip after a claim count. A pre-claim skip and an
/// expired offer do not. The dispatch cap and the coverage report share it.
fn claims_by_person(seen: &[swap_db::SeenPairRecord]) -> HashMap<&str, usize> {
    let mut claims: HashMap<&str, usize> = HashMap::new();
    for pair in seen {
        *claims.entry(pair.participant_id.as_str()).or_default() += 1;
    }
    claims
}

fn ordered_pair<'a>(left: &'a str, right: &'a str) -> (&'a str, &'a str) {
    if left <= right {
        (left, right)
    } else {
        (right, left)
    }
}

pub fn open_round(
    db: &Db,
    event_id: &str,
    round: u32,
    now: i64,
) -> Result<OpenRoundOutcome, EngineError> {
    open_round_as(db, event_id, round, now, &crate::cohost::Actor::Host)
}

pub fn open_round_as(
    db: &Db,
    event_id: &str,
    round: u32,
    now: i64,
    actor: &crate::cohost::Actor,
) -> Result<OpenRoundOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_state(&event, EventState::Active, "round open", "active")?;
    let plan = PlanRepo::latest(db.conn(), event_id)?.ok_or(EngineError::NoPlan)?;
    if round >= plan.rounds {
        return Err(EngineError::RoundOutOfRange {
            round,
            rounds: plan.rounds,
        });
    }
    let assignments = AssignmentRepo::list_for_event(db.conn(), event_id)?;
    if assignments
        .iter()
        .any(|assignment| assignment.round == round)
        || RoundRepo::get(db.conn(), event_id, round + 2)?
            .is_some_and(|row| row.opened_at.is_some())
    {
        return Err(EngineError::RoundAlreadyOpened { round });
    }
    for previous in 0..round {
        // A round can open with only gaps after a leave (D-051). The round
        // row then shows that the round opened.
        let opened = RoundRepo::get(db.conn(), event_id, previous + 2)?
            .is_some_and(|row| row.opened_at.is_some());
        if !opened
            && !assignments
                .iter()
                .any(|assignment| assignment.round == previous)
        {
            return Err(EngineError::RoundOutOfOrder {
                expected: previous,
                requested: round,
            });
        }
    }
    let active_assignments = AssignmentRepo::list_active(db.conn(), event_id)?;
    if let Some(active) = active_assignments.first() {
        return Err(EngineError::RoundNotResolved {
            round: active.round,
        });
    }
    // MSW-213: a round closes only when every turn in it is resolved. The
    // next round is the one control that closes this one, so it refuses while
    // a turn still has a submission to make or a person to appoint. A turn
    // that no person can take is stranded, and opening passes it unchanged
    // (MSW-253): the host never meets an irreversible confirm as the only
    // way forward.
    let settings = parse_settings(&event)?;
    let planned = PlanRepo::list_assignments(db.conn(), event_id, plan.version)?;
    let for_round: Vec<&PlanAssignmentRecord> = planned
        .iter()
        .filter(|assignment| assignment.round == round)
        .collect();

    let round_no = round + 2;
    let final_round = round + 1 == plan.rounds;
    let deadline_at = if final_round {
        now + settings.final_round_window_secs
    } else {
        now + settings.round_window_secs
    };
    if for_round.is_empty() {
        // A flexible plan can cap every person below the event length. The
        // later round then has no cells (participation.feature, REQ-SCHED-012).
        // It still opens, with zero offers, so the host can finish the plan
        // and reveal. Strict plans, and flexible plans with an available
        // person, must not pass an empty round.
        if settings.handoff_policy.as_deref() != Some("Flexible") {
            return Err(EngineError::RoundOutOfRange {
                round,
                rounds: plan.rounds,
            });
        }
        let participants = ParticipantRepo::list_for_event(db.conn(), event_id)?;
        let availability = AvailabilityRepo::list_for_event(db.conn(), event_id)?;
        let capacity_remains = participants.iter().any(|participant| {
            if participant.role != Role::Participant
                || participant.membership != Membership::Active
                || participant.readiness != Readiness::Ready
            {
                return false;
            }
            // A planned turn at or after this round is remaining capacity.
            let planned_turns = planned.iter().any(|assignment| {
                assignment.participant_id == participant.user_id && assignment.round >= round
            });
            if !planned_turns {
                return false;
            }
            let away = availability.iter().any(|range| {
                range.participant_id == participant.user_id
                    && range.starts_at < deadline_at
                    && range.ends_at > now
            });
            !away
        });
        if capacity_remains {
            return Err(EngineError::RoundOutOfRange {
                round,
                rounds: plan.rounds,
            });
        }
    }
    let remaining_claim = (deadline_at - now).max(1);

    let mut effects = Vec::with_capacity(for_round.len());
    let transaction = begin(db)?;
    require_actor(&transaction, event_id, actor, now)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if current.state != EventState::Active {
        return Err(EngineError::WrongEventState {
            action: "round open",
            state: current.state,
            expected: "active",
        });
    }
    if let Some(active) = AssignmentRepo::list_active(&transaction, event_id)?.first() {
        return Err(EngineError::RoundNotResolved {
            round: active.round,
        });
    }
    if EventRepo::round_model(&transaction, event_id)? == 1 {
        let seed_round =
            RoundRepo::get(&transaction, event_id, 1)?.ok_or(EngineError::SeedRoundNotOpen)?;
        if seed_round.status != RoundStatus::Closed {
            return Err(EngineError::SeedRoundNotOpen);
        }
    }
    for previous in 0..round {
        pass_stranded_round(&transaction, event_id, previous, &settings, now)?;
    }
    RoundRepo::close_open_rounds(&transaction, event_id, now)?;
    crate::fill_in_chain::on_round_open(&transaction, event_id, now)?;
    if !RoundRepo::plan_to_open(&transaction, event_id, round_no, now, deadline_at)? {
        RoundRepo::insert(
            &transaction,
            &EventRoundRecord {
                event_id: event_id.to_string(),
                round_no,
                kind: RoundKind::Exchange,
                status: RoundStatus::Open,
                opened_at: Some(now),
                closed_at: None,
                deadline_at: Some(deadline_at),
                original_deadline_at: Some(deadline_at),
                final_round,
                deadline_moves: 0,
            },
        )?;
    }
    let participants = ParticipantRepo::list_for_event(&transaction, event_id)?;
    let seeded: HashSet<String> = TrackRepo::list_for_event(&transaction, event_id)?
        .into_iter()
        .map(|track| track.owner_id)
        .collect();
    let worked = AssignmentRepo::list_for_event(&transaction, event_id)?;
    for planned_assignment in &for_round {
        let participant = participants
            .iter()
            .find(|participant| participant.user_id == planned_assignment.participant_id)
            .ok_or_else(|| {
                EngineError::ParticipantNotFound(planned_assignment.participant_id.clone())
            })?;
        // D-052: the round opens for every person who can take a track. The
        // cell of a person who cannot take one becomes a hole. The plan does
        // not change, and the pair does not become seen.
        let hole = round_hole_reason(
            participant.membership,
            participant.readiness,
            seeded.contains(&participant.user_id),
            planned_turns_worked(&worked, event_id, &participant.user_id, round),
            participant.max_handoffs,
        );
        if let Some(reason) = hole {
            audit_planned_turn_skipped(
                &transaction,
                event_id,
                round_no,
                planned_assignment,
                reason,
                now,
                actor,
            )?;
            // D-051: the planned turn of a person who left stays a gap with no
            // assignment row. Every other hole records a row, so the fill-in
            // flow has a cell to fill.
            if reason != HoleReason::Left {
                open_hole(&transaction, event_id, round, planned_assignment, now)?;
            }
            continue;
        }
        let linked_seen = crate::links::has_seen(
            &transaction,
            event_id,
            &planned_assignment.track_code,
            &planned_assignment.participant_id,
        )?;
        let linked_own = crate::links::owns_track(
            &transaction,
            event_id,
            &planned_assignment.track_code,
            &planned_assignment.participant_id,
        )?;
        let blocked =
            crate::blocks::is_blocked(&transaction, event_id, &planned_assignment.participant_id)?;
        if linked_seen || linked_own || blocked {
            // D-051/MSW-080: an upgraded event can already have this pair in
            // the seen ledger. D-058: a link can make the pair a repeat or an
            // own track after the plan was committed. D-110: a block keeps the
            // person out. The cell becomes a gap; the round still opens.
            let reason = if blocked {
                "the person is on the block list"
            } else if linked_own {
                "a linked account seeded this track"
            } else {
                "the seen ledger already has this pair"
            };
            AuditRepo::insert(
                &transaction,
                event_id,
                now,
                &actor.label(),
                "Planned turn skipped",
                Some(&format!("R{round_no}")),
                &with_actor(
                    serde_json::json!({
                        "round": round_no,
                        "trackCode": planned_assignment.track_code,
                        "reason": reason,
                    }),
                    actor,
                ),
            )?;
            enqueue_effect(
                &transaction,
                event_id,
                &Effect::HostAlert {
                    key: format!(
                        "notice:plan-gap:{}:{}:{}",
                        event_id, round_no, planned_assignment.track_code
                    ),
                    content: if blocked {
                        "A planned turn is an empty spot because the person is on the block list. Open the host app to fill the slot.".to_string()
                    } else if linked_own {
                        "A planned turn is an empty spot because a linked account seeded the track. Open the host app to fill the slot.".to_string()
                    } else {
                        "A planned turn is an empty spot because the person already saw the track. Open the host app to fill the slot.".to_string()
                    },
                },
                now,
            )?;
            continue;
        }
        let id = assignment_id(event_id, round, &planned_assignment.track_code);
        insert_offer(
            &transaction,
            &AssignmentRecord {
                id: id.clone(),
                event_id: event_id.to_string(),
                track_code: planned_assignment.track_code.clone(),
                participant_id: planned_assignment.participant_id.clone(),
                round,
                status: AssignmentStatus::Offered,
                offered_at: now,
                claimed_at: None,
                due_at: Some(deadline_at),
                submitted_at: None,
                created_at: now,
                updated_at: now,
                extension_secs: 0,
                claim_deadline_at: Some(deadline_at),
                late_by_host: false,
            },
        )?;
        move_track(
            &transaction,
            event_id,
            &planned_assignment.track_code,
            TrackState::Offered,
        )?;
        let effect = Effect::Offer {
            user_id: planned_assignment.participant_id.clone(),
            event_id: event_id.to_string(),
            assignment_id: id,
            track_code: planned_assignment.track_code.clone(),
            due_at: deadline_at,
            claim_window_secs: remaining_claim,
        };
        enqueue_effect(&transaction, event_id, &effect, now)?;
        effects.push(effect);
    }
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        &actor.label(),
        "Round opened",
        Some(&format!("R{round_no}")),
        &with_actor(
            serde_json::json!({
                "round": round_no,
                "final": final_round,
                "deadlineAt": deadline_at,
                "offers": effects.len(),
            }),
            actor,
        ),
    )?;
    crate::cohost_card::open_cards(
        &transaction,
        event_id,
        &format!("{event_id}:round:{round_no}"),
        &crate::cohost_card::CardDecision::RoundOpen {
            round_no,
            due_at: Some(deadline_at),
        },
        now,
    )?;
    commit(transaction)?;
    status_post::refresh_quietly(db, event_id, None, now);

    Ok(OpenRoundOutcome {
        round,
        offers: effects.len(),
        effects,
    })
}

/// The id of a hole row. The suffix keeps a hole apart from the planned offer
/// id, so the fill-in flow treats the cell as stranded and never as an offer.
fn hole_assignment_id(event_id: &str, index: u32, track_code: &str) -> String {
    format!("{}-hole", assignment_id(event_id, index, track_code))
}

/// True when the row records a hole. A hole is not a turn that the person
/// took, so participant surfaces do not show it (D-052).
fn is_hole_row(event_id: &str, assignment: &AssignmentRecord) -> bool {
    assignment.id == hole_assignment_id(event_id, assignment.round, &assignment.track_code)
}

/// The planned turns that a person worked in an earlier round. The claim cap
/// limits planned turns, so an extra turn or a dedicated fill-in does not
/// count toward it (D-063).
fn planned_turns_worked(
    assignments: &[AssignmentRecord],
    event_id: &str,
    user_id: &str,
    before_round: u32,
) -> u32 {
    assignments
        .iter()
        .filter(|assignment| {
            assignment.participant_id == user_id
                && assignment.round < before_round
                && assignment.status.records_seen()
                && assignment.id
                    == assignment_id(event_id, assignment.round, &assignment.track_code)
        })
        .count() as u32
}

/// D-052: record why a planned turn cannot happen. The audit entry is the
/// durable record, so the reason survives a later host restore.
fn audit_planned_turn_skipped(
    conn: &Connection,
    event_id: &str,
    round_no: u32,
    planned: &PlanAssignmentRecord,
    reason: HoleReason,
    now: i64,
    actor: &crate::cohost::Actor,
) -> Result<(), EngineError> {
    let reason_text = match reason {
        HoleReason::Left => "the participant left",
        HoleReason::Paused => "the participant is paused",
        HoleReason::NoSeed => "the participant has no seed",
        HoleReason::CapReached => "the participant reached the claim cap",
    };
    AuditRepo::insert(
        conn,
        event_id,
        now,
        &actor.label(),
        "Planned turn skipped",
        Some(&format!("R{round_no}")),
        &with_actor(
            serde_json::json!({
                "round": round_no,
                "trackCode": planned.track_code,
                "reasonCode": reason.code(),
                "reason": reason_text,
            }),
            actor,
        ),
    )?;
    Ok(())
}

/// D-052: the live row of one hole. The row records the hole and starts the
/// existing fill-in flow for the cell. The pair is not marked seen, because
/// the person never received the track.
fn open_hole(
    conn: &Connection,
    event_id: &str,
    index: u32,
    planned: &PlanAssignmentRecord,
    now: i64,
) -> Result<(), EngineError> {
    let row = AssignmentRecord {
        id: hole_assignment_id(event_id, index, &planned.track_code),
        event_id: event_id.to_string(),
        track_code: planned.track_code.clone(),
        participant_id: planned.participant_id.clone(),
        round: index,
        status: AssignmentStatus::SkippedBeforeClaim,
        // The hole is created with the round, so it sorts after older rows.
        offered_at: now,
        claimed_at: None,
        due_at: None,
        submitted_at: None,
        created_at: now,
        updated_at: now,
        extension_secs: 0,
        claim_deadline_at: None,
        late_by_host: false,
    };
    AssignmentRepo::insert(conn, &row)?;
    crate::fill_in_chain::on_slot_stranded(conn, &row, now)?;
    Ok(())
}

/// One hole in a classic round (D-052).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoundHole {
    pub round_no: u32,
    pub track_code: String,
    pub participant_id: String,
    pub reason: HoleReason,
}

/// Every hole in one round, so the mission can show one fill-in card for each
/// with the reason. The reason comes from the audit entry that the round open
/// wrote, so a later host restore does not rewrite the history of the hole.
pub fn round_holes(db: &Db, event_id: &str, round_no: u32) -> Result<Vec<RoundHole>, EngineError> {
    if round_no < 2 {
        return Ok(Vec::new());
    }
    let index = round_no - 2;
    let Some(plan) = PlanRepo::latest(db.conn(), event_id)? else {
        return Ok(Vec::new());
    };
    let planned = PlanRepo::list_assignments(db.conn(), event_id, plan.version)?;
    let mut reasons: HashMap<String, HoleReason> = HashMap::new();
    for entry in AuditRepo::list_for_event(db.conn(), event_id)? {
        if entry.action != "Planned turn skipped" {
            continue;
        }
        let detail: serde_json::Value =
            serde_json::from_str(&entry.detail_json).unwrap_or_default();
        if detail["round"].as_u64() != Some(u64::from(round_no)) {
            continue;
        }
        if let (Some(track), Some(code)) =
            (detail["trackCode"].as_str(), detail["reasonCode"].as_str())
            && let Some(reason) = HoleReason::from_code(code)
        {
            reasons.insert(track.to_string(), reason);
        }
    }
    let participants = ParticipantRepo::list_for_event(db.conn(), event_id)?;
    let seeded: HashSet<String> = TrackRepo::list_for_event(db.conn(), event_id)?
        .into_iter()
        .map(|track| track.owner_id)
        .collect();
    let worked = AssignmentRepo::list_for_event(db.conn(), event_id)?;
    let mut holes = Vec::new();
    for row in planned.iter().filter(|row| row.round == index) {
        let hole_row = AssignmentRepo::get(
            db.conn(),
            &hole_assignment_id(event_id, index, &row.track_code),
        )?;
        let is_hole = hole_row
            .is_some_and(|assignment| assignment.status == AssignmentStatus::SkippedBeforeClaim);
        let participant = participants
            .iter()
            .find(|participant| participant.user_id == row.participant_id);
        let derived = participant.and_then(|participant| {
            round_hole_reason(
                participant.membership,
                participant.readiness,
                seeded.contains(&participant.user_id),
                planned_turns_worked(&worked, event_id, &participant.user_id, index),
                participant.max_handoffs,
            )
        });
        if !is_hole && derived.is_none() {
            continue;
        }
        let Some(reason) = reasons.get(&row.track_code).copied().or(derived) else {
            continue;
        };
        holes.push(RoundHole {
            round_no,
            track_code: row.track_code.clone(),
            participant_id: row.participant_id.clone(),
            reason,
        });
    }
    Ok(holes)
}

/// The holes of one round that no assignment row carries (MSW-259). D-051
/// gives a planned turn of a person who left no row, so the fill-in card has
/// no cell to fill unless the mission names the round and the person. The
/// reason is derived, not read, so it needs no extra audit pass.
pub fn left_holes(db: &Db, event_id: &str, round_no: u32) -> Result<Vec<RoundHole>, EngineError> {
    if round_no < 2 {
        return Ok(Vec::new());
    }
    let index = round_no - 2;
    let Some(plan) = PlanRepo::latest(db.conn(), event_id)? else {
        return Ok(Vec::new());
    };
    let planned = PlanRepo::list_assignments(db.conn(), event_id, plan.version)?;
    let participants = ParticipantRepo::list_for_event(db.conn(), event_id)?;
    let assignments = AssignmentRepo::list_for_event(db.conn(), event_id)?;
    let mut holes = Vec::new();
    for row in planned.iter().filter(|row| row.round == index) {
        let Some(person) = participants
            .iter()
            .find(|person| person.user_id == row.participant_id)
        else {
            continue;
        };
        if !matches!(person.membership, Membership::Left | Membership::Removed) {
            continue;
        }
        // D-051: every other hole kind writes a row for the fill-in card to
        // fill. Only the hole left by a person who left has none.
        let carried = assignments
            .iter()
            .any(|assignment| assignment.round == index && assignment.track_code == row.track_code);
        if carried {
            continue;
        }
        holes.push(RoundHole {
            round_no,
            track_code: row.track_code.clone(),
            participant_id: row.participant_id.clone(),
            reason: HoleReason::Left,
        });
    }
    Ok(holes)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveDeadlineOutcome {
    pub round_no: u32,
    pub new_deadline: i64,
    pub moved: usize,
    pub effects: Vec<Effect>,
}

/// Move the whole deadline of the open classic round. Every offered, claimed,
/// and overdue planned assignment gets the new deadline plus its own extension,
/// and its claim deadline moves to the new round deadline. A fill-in assignment
/// keeps its own claim and edit deadlines (D-069). Overdue work returns to
/// claimed. Submitted work keeps its final status. One audit entry records the
/// move.
pub fn move_round_deadline(
    db: &Db,
    event_id: &str,
    round_no: u32,
    new_deadline: i64,
    reason: &str,
    now: i64,
) -> Result<MoveDeadlineOutcome, EngineError> {
    move_round_deadline_as(
        db,
        event_id,
        round_no,
        new_deadline,
        reason,
        now,
        &crate::cohost::Actor::Host,
    )
}

pub fn move_round_deadline_as(
    db: &Db,
    event_id: &str,
    round_no: u32,
    new_deadline: i64,
    reason: &str,
    now: i64,
    actor: &crate::cohost::Actor,
) -> Result<MoveDeadlineOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_state(&event, EventState::Active, "round deadline move", "active")?;
    if round_no < 2 {
        return Err(EngineError::RoundNotOpen { round: round_no });
    }
    let transaction = begin(db)?;
    require_actor(&transaction, event_id, actor, now)?;
    let round = RoundRepo::get(&transaction, event_id, round_no)?
        .ok_or(EngineError::RoundNotOpen { round: round_no })?;
    if round.status != RoundStatus::Open {
        return Err(EngineError::RoundNotOpen { round: round_no });
    }
    let old_deadline = round
        .deadline_at
        .ok_or(EngineError::RoundDeadlineMissing { round: round_no })?;
    if new_deadline <= now {
        return Err(EngineError::RoundDeadlineMissing { round: round_no });
    }
    if new_deadline <= old_deadline {
        return Err(EngineError::RoundDeadlineMissing { round: round_no });
    }
    RoundRepo::set_deadline(&transaction, event_id, round_no, new_deadline)?;
    let delta = new_deadline - old_deadline;
    RoundRepo::shift_planned(&transaction, event_id, round_no, delta)?;
    if let Some(reveal_at) = EventRepo::reveal_at(&transaction, event_id)? {
        EventRepo::set_reveal_at(&transaction, event_id, Some(reveal_at + delta))?;
    }
    let index = round_no - 2;
    let assignments = AssignmentRepo::list_for_event(&transaction, event_id)?;
    let mut moved = 0usize;
    let mut effects = Vec::new();
    for assignment in assignments
        .iter()
        .filter(|assignment| assignment.round == index)
    {
        if !matches!(
            assignment.status,
            AssignmentStatus::Offered | AssignmentStatus::Claimed | AssignmentStatus::Overdue
        ) {
            continue;
        }
        // A fill-in has its own claim and edit deadlines (D-069). A round
        // move never shortens or extends them.
        if is_fill_in_turn(event_id, assignment) {
            continue;
        }
        let due_at = (new_deadline + assignment.extension_secs).max(assignment.due_at.unwrap_or(0));
        AssignmentRepo::set_due_and_claim(
            &transaction,
            &assignment.id,
            due_at,
            assignment.extension_secs,
            new_deadline,
            now,
        )?;
        if assignment.status == AssignmentStatus::Overdue {
            AssignmentRepo::revert_overdue(&transaction, &assignment.id, now)?;
            if let Some(decision) =
                HostDecisionRepo::open_for_assignment(&transaction, &assignment.id, "overdue")?
            {
                HostDecisionRepo::close(&transaction, &decision.id, "addressed", now, reason)?;
            }
        }
        DeadlineRepo::ensure(&transaction, &assignment.id)?;
        DeadlineRepo::reset_reminders(&transaction, &assignment.id)?;
        moved += 1;
        // An unclaimed offer has no file to send: the person claims or skips.
        // The old card still shows the old claim time, so the DM says so.
        let action = if assignment.status == AssignmentStatus::Offered {
            "Claim it or skip it before then. The time on the earlier offer is out of date."
        } else {
            "Send the file here before then."
        };
        let opening = if actor.is_cohost() {
            format!("The deadline for Round {round_no} moved.")
        } else {
            format!("The host moved the deadline for Round {round_no}.")
        };
        effects.push(Effect::Dm {
            user_id: assignment.participant_id.clone(),
            content: format!(
                "{opening} Your track {} is now due <t:{due_at}:f>. {action}",
                assignment.track_code
            ),
        });
    }
    for effect in &effects {
        enqueue_effect(&transaction, event_id, effect, now)?;
    }
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        &actor.label(),
        "Round deadline moved",
        Some(&format!("R{round_no}")),
        &with_actor(
            serde_json::json!({
                "round": round_no,
                "oldDeadlineAt": old_deadline,
                "newDeadlineAt": new_deadline,
                "moved": moved,
                "reason": reason,
            }),
            actor,
        ),
    )?;
    commit(transaction)?;
    Ok(MoveDeadlineOutcome {
        round_no,
        new_deadline,
        moved,
        effects,
    })
}

pub fn claim(
    db: &Db,
    store: &BlobStore,
    event_id: &str,
    assignment_id: &str,
    user_id: &str,
    now: i64,
) -> Result<ClaimOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_open_event(&event, "claim")?;
    let settings = parse_settings(&event)?;
    let assignment = AssignmentRepo::get(db.conn(), assignment_id)?
        .ok_or_else(|| EngineError::AssignmentNotFound(assignment_id.to_string()))?;
    if assignment.participant_id != user_id {
        return Err(EngineError::NotAssignmentOwner);
    }
    if assignment.status != AssignmentStatus::Offered {
        return Err(EngineError::WrongAssignmentState(assignment.status));
    }
    let due_at = assignment.due_at.ok_or(EngineError::OfferExpired)?;
    let claim_deadline_at = assignment.claim_deadline_at.unwrap_or(due_at);
    if now > claim_deadline_at {
        return Err(EngineError::OfferExpired);
    }
    let chained = FillInChainRepo::active_for_assignment(db.conn(), &assignment.id)?.is_some();
    let next_due = if EventRepo::round_model(db.conn(), event_id)? == 1 {
        if is_fill_in_turn(event_id, &assignment) {
            if chained {
                // D-069: the edit window of a chain or host-list offer starts
                // at the claim.
                now + settings.fill_in_window_secs
            } else {
                // The host set this due time. A claim keeps it, even when it
                // is before the round deadline (MSW-080).
                due_at
            }
        } else {
            // A planned offer has the shared round deadline.
            RoundRepo::get(db.conn(), event_id, assignment.round + 2)?
                .and_then(|round| round.deadline_at)
                .unwrap_or(now + settings.round_window_secs)
                .max(due_at)
        }
    } else {
        now + settings.round_window_secs
    };
    let current = latest_file(db, event_id, &assignment.track_code)?;
    let filename = format!("{}.{}", assignment.track_code, current.extension);
    let caption = crate::delivery::track_file_caption(&assignment.track_code, next_due);
    let bytes = store.read(&current.sha256)?;
    let pending = PendingDelivery::File {
        user_id: user_id.to_string(),
        track_code: assignment.track_code.clone(),
        filename: filename.clone(),
        sha256: current.sha256.clone(),
        caption: caption.clone(),
    };

    let transaction = begin(db)?;
    open_event_in(&transaction, event_id, "claim")?;
    if !AssignmentRepo::claim(&transaction, assignment.id.as_str(), now, next_due, now)? {
        return Err(EngineError::WrongAssignmentState(assignment.status));
    }
    crate::fill_in_chain::on_claimed(&transaction, &assignment, now)?;
    SeenRepo::record(
        &transaction,
        event_id,
        &assignment.track_code,
        user_id,
        &assignment.id,
        "claim",
        now,
    )?;
    move_track(
        &transaction,
        event_id,
        &assignment.track_code,
        TrackState::InCustody,
    )?;
    enqueue_pending(&transaction, event_id, &pending, now)?;
    commit(transaction)?;

    let effects = vec![Effect::TrackFile {
        user_id: user_id.to_string(),
        track_code: assignment.track_code.clone(),
        filename: filename.clone(),
        bytes,
        caption,
    }];

    Ok(ClaimOutcome {
        payload: swap_core::anonymity::Participant::of(swap_core::ClaimPayload {
            assignment_id: assignment.id,
            track_code: assignment.track_code,
            filename,
        }),
        due_at: next_due,
        effects,
    })
}

pub fn submit(
    db: &Db,
    store: &BlobStore,
    preparer: &dyn DeliveryPreparer,
    request: &SubmitRequest<'_>,
    now: i64,
) -> Result<SubmitOutcome, EngineError> {
    submit_inner(db, store, preparer, request, Intake::Participant, None, now)
}

/// The host adds a file for a participant who cannot send it through Discord
/// (MSW-201). Intake, the seen ledger, and the track move match a participant
/// upload. A late add counts and marks the turn; the deadline still stands.
pub fn submit_for_participant(
    db: &Db,
    store: &BlobStore,
    preparer: &dyn DeliveryPreparer,
    request: &SubmitRequest<'_>,
    now: i64,
) -> Result<SubmitOutcome, EngineError> {
    submit_inner(db, store, preparer, request, Intake::Host, None, now)
}

/// The host imports a file that the policy refuses, with an explicit override
/// (MSW-118). Without an override the file passes policy or is refused with the
/// named rule. The override is not remembered: the next file runs policy again.
/// A corrupt file is refused even with an override.
pub fn import_for_participant(
    db: &Db,
    store: &BlobStore,
    preparer: &dyn DeliveryPreparer,
    request: &SubmitRequest<'_>,
    over: Option<&HostImportOverride>,
    now: i64,
) -> Result<SubmitOutcome, EngineError> {
    submit_inner(
        db,
        store,
        preparer,
        request,
        Intake::HostImport(over),
        None,
        now,
    )
}

pub fn submit_attachment(
    db: &Db,
    store: &BlobStore,
    preparer: &dyn DeliveryPreparer,
    request: &SubmitRequest<'_>,
    source: SubmissionSource<'_>,
    now: i64,
) -> Result<SubmitOutcome, EngineError> {
    submit_inner(
        db,
        store,
        preparer,
        request,
        Intake::Participant,
        Some(source),
        now,
    )
}

/// Who sends the file. The participant path and the host path share the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Submitter {
    Participant,
    Host,
}

/// The intake path. A host import runs the policy and can carry one explicit
/// override (MSW-118); a plain host add runs the same policy without one.
#[derive(Debug, Clone, Copy)]
enum Intake<'a> {
    Participant,
    Host,
    HostImport(Option<&'a HostImportOverride>),
}

impl<'a> Intake<'a> {
    fn submitter(&self) -> Submitter {
        match self {
            Self::Participant => Submitter::Participant,
            Self::Host | Self::HostImport(_) => Submitter::Host,
        }
    }

    fn import(&self) -> Option<Option<&'a HostImportOverride>> {
        match self {
            Self::HostImport(over) => Some(*over),
            Self::Participant | Self::Host => None,
        }
    }
}

fn submit_inner(
    db: &Db,
    store: &BlobStore,
    preparer: &dyn DeliveryPreparer,
    request: &SubmitRequest<'_>,
    intake: Intake<'_>,
    source: Option<SubmissionSource<'_>>,
    now: i64,
) -> Result<SubmitOutcome, EngineError> {
    let submitter = intake.submitter();
    let import = intake.import();
    let event = load_event(db, request.event_id)?;
    require_open_event(&event, "submission")?;
    let settings = parse_settings(&event)?;
    let assignment =
        AssignmentRepo::latest_for_participant(db.conn(), request.event_id, request.user_id)?
            .ok_or(EngineError::NoActiveAssignment)?;
    if !matches!(
        assignment.status,
        AssignmentStatus::Claimed | AssignmentStatus::Overdue | AssignmentStatus::Submitted
    ) {
        return Err(EngineError::NoActiveAssignment);
    }
    // Judge lateness by the time the participant sent the file. The bot can
    // read a file after the deadline when it was offline.
    let sent_at = source
        .as_ref()
        .and_then(|source| crate::inbound::message_sent_at(source.message_id))
        .map_or(now, |sent_at| sent_at.min(now));
    // A deadline is soft: a late file still counts while the overdue decision
    // is open (the host has not decided or chose to keep waiting) or while an
    // outage holds the deadline (D-054). A host add is accepted after the
    // deadline; the turn is marked late instead (MSW-201).
    let past_deadline = EventRepo::round_model(db.conn(), request.event_id)? == 1
        && assignment.due_at.is_some_and(|due_at| sent_at > due_at);
    if past_deadline
        && HostDecisionRepo::open_for_assignment(db.conn(), &assignment.id, "overdue")?.is_none()
        && !is_held(
            &outage_holds(db.conn(), request.event_id)?,
            assignment.due_at,
        )
        && submitter == Submitter::Participant
    {
        return Err(EngineError::DeadlinePassed);
    }
    // A turn that is already submitted was resolved; a later host add is a
    // correction, not a late turn.
    let resolved = assignment.status == AssignmentStatus::Submitted;
    let late_by_host = submitter == Submitter::Host && past_deadline && !resolved;
    let current = latest_file(db, request.event_id, &assignment.track_code)?;
    if submitter == Submitter::Host {
        let digest = swap_files::sha256_hex(request.bytes);
        let same = current
            .original_sha256
            .as_deref()
            .map_or(current.sha256.as_str(), |original| original)
            == digest;
        if same {
            return Err(EngineError::DuplicateFile);
        }
    }
    // The host import path runs the policy first and verifies the override
    // against the rule that the file actually breaks (MSW-118). A normal path
    // keeps the plain intake.
    let mut overrides = PolicyOverrides::default();
    let mut applied: Option<HostImportOverride> = None;
    if let Some(over) = import {
        let refusal = crate::host_import::evaluate(
            db,
            store,
            &settings,
            request.event_id,
            request.filename,
            request.bytes,
            &current.extension,
        )?;
        match (over, refusal) {
            (None, Some(refusal)) => {
                return Err(EngineError::HostImportRefused {
                    rule: refusal.rule.as_str(),
                    detail: refusal.detail,
                });
            }
            (Some(_), None) => return Err(EngineError::HostImportNotNeeded),
            (Some(over), Some(refusal)) if over.rule != refusal.rule => {
                return Err(EngineError::HostImportRuleMismatch {
                    named: over.rule.as_str(),
                    actual: refusal.rule.as_str(),
                });
            }
            (Some(over), Some(_)) => {
                applied = Some(*over);
                match over.rule {
                    ImportRule::SizeCap => overrides.size_cap = true,
                    ImportRule::Format => overrides.format = true,
                    ImportRule::PackCheck => {}
                }
            }
            (None, None) => {}
        }
    } else {
        require_track_format(&settings, request.filename)?;
    }
    let validated =
        settings
            .file_policy()
            .validate_with(request.filename, request.bytes, overrides)?;
    if validated.extension != current.extension && !overrides.format {
        return Err(EngineError::FormatChange {
            current: current.extension,
            submitted: validated.extension,
        });
    }

    let guard = sender_guard(
        db.conn(),
        request.event_id,
        request.user_id,
        source.map_or(&[][..], |source| source.sender_names),
    )?;
    let prepared = preparer.prepare(request.bytes, validated.kind, &validated.extension, &guard)?;
    let original_blob = store.store(request.bytes)?;
    let delivery_blob = if prepared.delivery == request.bytes {
        original_blob.clone()
    } else {
        store.store(&prepared.delivery)?
    };
    store_facts(db, request.event_id, &delivery_blob, &prepared, now)?;
    let version = FileRepo::next_version(db.conn(), request.event_id, &assignment.track_code)?;
    let file = file_record(
        request.event_id,
        &assignment.track_code,
        version,
        request.user_id,
        &validated,
        StoredVersion {
            delivery: &delivery_blob,
            original: &original_blob,
            prepared: &prepared,
        },
        now,
    );
    let late = assignment.due_at.is_some_and(|due_at| sent_at > due_at);
    let mut file = file;
    file.source = match (submitter, applied) {
        (Submitter::Participant, _) => "participant".to_string(),
        // The chain marks an overridden import, so the reveal and the
        // keepsakes can say that the host imported it (MSW-118).
        (Submitter::Host, Some(_)) => "host_import".to_string(),
        (Submitter::Host, None) => "host".to_string(),
    };
    // The host add does not use "late": the host acts after the deadline on
    // purpose, and the copy says the person can still send a newer file.
    let receipt = Effect::Dm {
        user_id: request.user_id.to_string(),
        content: match submitter {
            Submitter::Participant => crate::delivery::receipt_content(
                &assignment.track_code,
                version,
                assignment.due_at,
                late,
            ),
            Submitter::Host => {
                crate::delivery::host_added_file(&assignment.track_code, assignment.due_at)
            }
        },
    };
    let transaction = begin(db)?;
    let current = EventRepo::get(&transaction, request.event_id)?
        .ok_or_else(|| EngineError::EventNotFound(request.event_id.to_string()))?;
    if !matches!(current.state, EventState::Active | EventState::Paused) {
        return Err(EngineError::WrongEventState {
            action: "submission",
            state: current.state,
            expected: "active or paused",
        });
    }
    FileRepo::insert(&transaction, &file)?;
    if !AssignmentRepo::submit(&transaction, &assignment.id, now, now, late_by_host)? {
        return Err(EngineError::WrongAssignmentState(assignment.status));
    }
    SeenRepo::record(
        &transaction,
        request.event_id,
        &assignment.track_code,
        request.user_id,
        &assignment.id,
        "submit",
        now,
    )?;
    for kind in ["extension", "overdue"] {
        if let Some(open) =
            HostDecisionRepo::open_for_assignment(&transaction, &assignment.id, kind)?
        {
            HostDecisionRepo::close(
                &transaction,
                &open.id,
                "addressed",
                now,
                match submitter {
                    Submitter::Participant => "a submission arrived",
                    Submitter::Host => "the host added a file",
                },
            )?;
        }
    }
    if submitter == Submitter::Host {
        // The audit names the person and the track, never a path or a token.
        let name = ParticipantRepo::get(&transaction, request.event_id, request.user_id)?
            .map(|person| person.display_name)
            .unwrap_or_else(|| "a participant".to_string());
        let subject = format!("{} · track {}", name, assignment.track_code);
        match applied {
            // MSW-118: the audit records who, what, which rule, the size and
            // type, and why. The reason is the host's typed choice.
            Some(over) => {
                AuditRepo::insert(
                    &transaction,
                    request.event_id,
                    now,
                    "Host",
                    "File imported by host with override",
                    Some(&subject),
                    &serde_json::json!({
                        "userId": request.user_id,
                        "trackCode": assignment.track_code,
                        "rule": over.rule.as_str(),
                        "reason": over.reason.as_str(),
                        "size": validated.size,
                        "extension": validated.extension,
                        "late": late_by_host,
                    })
                    .to_string(),
                )?;
            }
            None => {
                AuditRepo::insert(
                    &transaction,
                    request.event_id,
                    now,
                    "Host",
                    "File added by host",
                    Some(&subject),
                    &serde_json::json!({
                        "userId": request.user_id,
                        "trackCode": assignment.track_code,
                        "late": late_by_host,
                    })
                    .to_string(),
                )?;
            }
        }
    }
    move_track(
        &transaction,
        request.event_id,
        &assignment.track_code,
        TrackState::Submitted,
    )?;
    if let Some(source) = source
        && !ProcessedAttachmentRepo::mark(
            &transaction,
            request.user_id,
            source.message_id,
            source.attachment_id,
            now,
        )?
    {
        return Err(EngineError::AttachmentAlreadyProcessed);
    }
    // The seed owner learns that the seed is finished, so a track card that
    // says "is in" never reads as their own edit (MSW-251). No name appears.
    let seed_notice = if !resolved
        && let Some(track) = TrackRepo::get(&transaction, request.event_id, &assignment.track_code)?
        && track.owner_id != request.user_id
    {
        let own_due = AssignmentRepo::latest_for_participant(
            &transaction,
            request.event_id,
            &track.owner_id,
        )?
        .filter(|turn| {
            matches!(
                turn.status,
                AssignmentStatus::Offered | AssignmentStatus::Claimed | AssignmentStatus::Overdue
            )
        })
        .and_then(|turn| turn.due_at);
        let content = match own_due {
            Some(due) => format!(
                "Someone finished editing the track you seeded. Your own edit is still due <t:{due}:f>."
            ),
            None => "Someone finished editing the track you seeded.".to_string(),
        };
        let notice = Effect::Dm {
            user_id: track.owner_id,
            content,
        };
        enqueue_effect(&transaction, request.event_id, &notice, now)?;
        Some(notice)
    } else {
        None
    };
    enqueue_effect(&transaction, request.event_id, &receipt, now)?;
    let (title_request, fallback_request) = if assignment.status != AssignmentStatus::Submitted
        && let Some(plan) = PlanRepo::latest(&transaction, request.event_id)?
        && assignment.round + 1 == plan.rounds
        && TrackTitleRepo::get(&transaction, request.event_id, &assignment.track_code)?.is_none()
    {
        let final_request = Effect::Prompt {
            user_id: request.user_id.to_string(),
            event_id: request.event_id.to_string(),
            content: format!(
                "Your edit closes track {}. Press Name the track to give it a title.",
                assignment.track_code
            ),
            action: Some(PromptAction::Title {
                track_code: assignment.track_code.clone(),
            }),
        };
        let fallback = title_fallback_holder(
            &transaction,
            request.event_id,
            &assignment.track_code,
            assignment.round,
        )?
        .map(|(user_id, _)| Effect::Prompt {
            user_id,
            event_id: request.event_id.to_string(),
            content: format!(
                "You edited track {}. If nobody names it, press Name the track.",
                assignment.track_code
            ),
            action: Some(PromptAction::Title {
                track_code: assignment.track_code.clone(),
            }),
        });
        (Some(final_request), fallback)
    } else {
        (None, None)
    };
    if let Some(effect) = &title_request {
        enqueue_effect(&transaction, request.event_id, effect, now)?;
    }
    if let Some(effect) = &fallback_request {
        enqueue_effect(&transaction, request.event_id, effect, now)?;
    }
    commit(transaction)?;

    let mut effects = vec![receipt];
    if let Some(notice) = seed_notice {
        effects.push(notice);
    }
    if let Some(effect) = title_request {
        effects.push(effect);
    }
    if let Some(effect) = fallback_request {
        effects.push(effect);
    }
    Ok(SubmitOutcome {
        version,
        sha256: delivery_blob.sha256,
        original_sha256: original_blob.sha256,
        effects,
    })
}

/// Rewind the main line of a track to an earlier good version (D-053,
/// MSW-111).
///
/// The old version is never deleted. The host marks it as wrong basis, and
/// the engine appends a new version that copies the chosen basis. The
/// discarded version stays in the chain as credited extra material (a
/// B-side). The track keeps its round, its plan cell, and every seen pair.
///
/// An active holder keeps the same turn, status, and deadline. The holder
/// receives the new basis again plus the orphaned version as optional extra
/// material. The holder is not forced to claim again or to start over. When
/// the turn is already resolved, the next planned person receives the new
/// basis when the round opens.
pub fn rewind_track(
    db: &Db,
    store: &BlobStore,
    event_id: &str,
    track_code: &str,
    basis_version: u32,
    reason: &str,
    now: i64,
) -> Result<RewindOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_open_event(&event, "rewind")?;
    let reason = reason.trim();
    if reason.is_empty() {
        return Err(EngineError::RewindReasonEmpty);
    }
    TrackRepo::get(db.conn(), event_id, track_code)?
        .ok_or_else(|| EngineError::TrackNotFound(track_code.to_string()))?;
    let files = FileRepo::list_live_for_track(db.conn(), event_id, track_code)?;
    let current = files
        .last()
        .ok_or_else(|| EngineError::NoFile(track_code.to_string()))?;
    if current.version == basis_version {
        return Err(EngineError::RewindSameBasis);
    }
    let basis = files
        .iter()
        .find(|file| file.version == basis_version && !file.extra_material)
        .ok_or_else(|| EngineError::RewindVersionNotFound {
            track: track_code.to_string(),
            version: basis_version,
        })?;
    let assignment = AssignmentRepo::list_active(db.conn(), event_id)?
        .into_iter()
        .find(|assignment| assignment.track_code == track_code);
    let holding = assignment.as_ref().filter(|assignment| {
        matches!(
            assignment.status,
            AssignmentStatus::Claimed | AssignmentStatus::Overdue
        )
    });
    let round = assignment.as_ref().map(|assignment| assignment.round);

    let mut effects = Vec::new();
    let mut basis_pending = None;
    if let Some(holder) = holding {
        let due = holder.due_at;
        let caption = match due {
            Some(due) => format!(
                "Track {track_code}. The host set a new basis. Your turn keeps its deadline <t:{due}:f>."
            ),
            None => format!("Track {track_code}. The host set a new basis."),
        };
        let basis_file = PendingDelivery::File {
            user_id: holder.participant_id.clone(),
            track_code: track_code.to_string(),
            filename: format!("{track_code}.{}", basis.extension),
            sha256: basis.sha256.clone(),
            caption: caption.clone(),
        };
        let basis_bytes = store.read(&basis.sha256)?;
        effects.push(Effect::TrackFile {
            user_id: holder.participant_id.clone(),
            track_code: track_code.to_string(),
            filename: format!("{track_code}.{}", basis.extension),
            bytes: basis_bytes,
            caption,
        });
        // The orphan is the file that this holder already has from the same
        // turn. It is optional extra material, so it does not need a second
        // outbox row: the holder never loses the file.
        let orphan_caption = format!(
            "Track {track_code}. Your earlier version is kept as extra material. Use it as a reference or ignore it."
        );
        let orphan_bytes = store.read(&current.sha256)?;
        effects.push(Effect::TrackFile {
            user_id: holder.participant_id.clone(),
            track_code: track_code.to_string(),
            filename: format!("{track_code}-extra.{}", current.extension),
            bytes: orphan_bytes,
            caption: orphan_caption,
        });
        basis_pending = Some(basis_file);
    }

    let transaction = begin(db)?;
    let current_event = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    require_open_event(&current_event, "rewind")?;
    if !FileRepo::mark_extra(&transaction, event_id, track_code, current.version)? {
        return Err(EngineError::NoFile(track_code.to_string()));
    }
    let new_version = FileRepo::next_version(&transaction, event_id, track_code)?;
    let rewind_file = FileRecord {
        id: format!("{event_id}:{track_code}:{new_version}"),
        event_id: event_id.to_string(),
        track_code: track_code.to_string(),
        version: new_version,
        holder_id: basis.holder_id.clone(),
        sha256: basis.sha256.clone(),
        size: basis.size,
        extension: basis.extension.clone(),
        storage_path: basis.storage_path.clone(),
        original_sha256: basis.original_sha256.clone(),
        original_storage_path: basis.original_storage_path.clone(),
        audio_verified: basis.audio_verified,
        scrub_summary_json: basis.scrub_summary_json.clone(),
        created_at: now,
        source: "rewind".to_string(),
        basis_version: Some(basis.version),
        extra_material: false,
    };
    FileRepo::insert(&transaction, &rewind_file)?;
    if let Some(pending) = &basis_pending {
        enqueue_pending(&transaction, event_id, pending, now)?;
    }
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Track rewound",
        Some(&format!("track {track_code}")),
        &serde_json::json!({
            "trackCode": track_code,
            "basisVersion": basis.version,
            "discardedVersion": current.version,
            "newVersion": new_version,
            "round": round,
            "holderId": holding.map(|holder| holder.participant_id.clone()),
            "reason": reason,
        })
        .to_string(),
    )?;
    commit(transaction)?;

    Ok(RewindOutcome {
        basis_version: basis.version,
        discarded_version: Some(current.version),
        new_version,
        holder_id: holding.map(|holder| holder.participant_id.clone()),
        round,
        effects,
    })
}

/// Return the participant who submitted the same track in the round before
/// the final round. That person can name the track when the final holder
/// does not. The round number gives the recipient context for the track code.
fn title_fallback_holder(
    conn: &Connection,
    event_id: &str,
    track_code: &str,
    final_round: u32,
) -> Result<Option<(String, u32)>, EngineError> {
    let assignments = AssignmentRepo::list_for_event(conn, event_id)?;
    Ok(assignments
        .into_iter()
        .filter(|assignment| {
            assignment.track_code == track_code
                && assignment.status == AssignmentStatus::Submitted
                && assignment.round < final_round
        })
        .max_by_key(|assignment| assignment.round)
        .map(|assignment| (assignment.participant_id, assignment.round)))
}

/// The DM when an offer expires and the participant has nothing to do.
fn expired_offer_text(track_code: &str) -> String {
    format!(
        "Your offer for track {track_code} expired. Nothing to do. Your next offer arrives here if there is one."
    )
}

pub fn skip(db: &Db, event_id: &str, user_id: &str, now: i64) -> Result<SkipOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_open_event(&event, "skip")?;
    let assignment = AssignmentRepo::latest_for_participant(db.conn(), event_id, user_id)?
        .ok_or(EngineError::NoActiveAssignment)?;
    if !matches!(
        assignment.status,
        AssignmentStatus::Offered | AssignmentStatus::Claimed | AssignmentStatus::Overdue
    ) {
        return Err(EngineError::WrongAssignmentState(assignment.status));
    }

    let settings = parse_settings(&event)?;
    let next_offer = match ParticipantRepo::get(db.conn(), event_id, user_id)? {
        Some(participant) if participant.membership == Membership::Active => {
            match settings
                .async_claims_per_participant
                .filter(|_| settings.mode == Mode::Async)
            {
                Some(cap) => {
                    let claims = SeenRepo::list_for_event(db.conn(), event_id)?
                        .iter()
                        .filter(|pair| pair.participant_id == user_id)
                        .count();
                    claims < cap as usize
                }
                None => true,
            }
        }
        _ => false,
    };
    let receipt = Effect::Dm {
        user_id: user_id.to_string(),
        content: crate::delivery::skip_receipt(&assignment.track_code, next_offer),
    };
    let transaction = begin(db)?;
    open_event_in(&transaction, event_id, "skip")?;
    enqueue_effect(&transaction, event_id, &receipt, now)?;
    let status = skip_in(&transaction, &assignment, "the participant skipped", now)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Participant",
        "Participant skipped",
        Some(&assignment.track_code),
        &serde_json::json!({
            "trackCode": assignment.track_code,
            "participantId": assignment.participant_id,
            "status": format!("{status:?}"),
            "reason": "The participant skipped the turn.",
        })
        .to_string(),
    )?;
    commit(transaction)?;

    let effects = vec![receipt];
    Ok(SkipOutcome { status, effects })
}

/// The host skips a turn for a participant who cannot use Discord. The audit
/// names the host; the participant gets one receipt that says so.
pub fn skip_for_participant(
    db: &Db,
    event_id: &str,
    user_id: &str,
    now: i64,
) -> Result<SkipOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_open_event(&event, "skip")?;
    let assignment = AssignmentRepo::latest_for_participant(db.conn(), event_id, user_id)?
        .ok_or(EngineError::NoActiveAssignment)?;
    if !matches!(
        assignment.status,
        AssignmentStatus::Offered | AssignmentStatus::Claimed | AssignmentStatus::Overdue
    ) {
        return Err(EngineError::WrongAssignmentState(assignment.status));
    }
    let settings = parse_settings(&event)?;
    let next_offer = match ParticipantRepo::get(db.conn(), event_id, user_id)? {
        Some(participant) if participant.membership == Membership::Active => {
            match settings
                .async_claims_per_participant
                .filter(|_| settings.mode == Mode::Async)
            {
                Some(cap) => {
                    let claims = SeenRepo::list_for_event(db.conn(), event_id)?
                        .iter()
                        .filter(|pair| pair.participant_id == user_id)
                        .count();
                    claims < cap as usize
                }
                None => true,
            }
        }
        _ => false,
    };
    let receipt = Effect::Dm {
        user_id: user_id.to_string(),
        content: if next_offer {
            format!(
                "The host skipped track {} for you. You are done with this track; your next offer arrives here if there is one.",
                assignment.track_code
            )
        } else {
            format!(
                "The host skipped track {} for you. You are done with this track.",
                assignment.track_code
            )
        },
    };
    let transaction = begin(db)?;
    open_event_in(&transaction, event_id, "skip")?;
    enqueue_effect(&transaction, event_id, &receipt, now)?;
    let status = skip_in(&transaction, &assignment, "the host skipped the turn", now)?;
    let name = ParticipantRepo::get(&transaction, event_id, user_id)?
        .map(|participant| participant.display_name)
        .unwrap_or_else(|| user_id.to_string());
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Turn skipped for participant",
        Some(&name),
        &serde_json::json!({
            "trackCode": assignment.track_code,
            "participantId": user_id,
            "status": format!("{status:?}"),
            "onBehalf": true,
            "reason": "The host skipped the turn for the participant.",
        })
        .to_string(),
    )?;
    commit(transaction)?;
    Ok(SkipOutcome {
        status,
        effects: vec![receipt],
    })
}

/// Skip one active assignment inside the caller's transaction. An offer that
/// is not claimed is not seen. A claimed or overdue track is seen, with the
/// assignment id. The track awaits its next handoff unchanged, and the fill-in
/// flow starts for the stranded slot. A skip and a leave (D-051) share this.
pub(crate) fn skip_in(
    conn: &Connection,
    assignment: &AssignmentRecord,
    reason: &str,
    now: i64,
) -> Result<AssignmentStatus, EngineError> {
    let (status, seen_reason) = match assignment.status {
        AssignmentStatus::Offered => (AssignmentStatus::SkippedBeforeClaim, None),
        AssignmentStatus::Claimed | AssignmentStatus::Overdue => (
            AssignmentStatus::SkippedAfterClaim,
            Some("skip_after_claim"),
        ),
        other => return Err(EngineError::WrongAssignmentState(other)),
    };
    let event_id = assignment.event_id.as_str();
    for kind in ["extension", "overdue"] {
        if let Some(open) = HostDecisionRepo::open_for_assignment(conn, &assignment.id, kind)? {
            HostDecisionRepo::close(conn, &open.id, "addressed", now, reason)?;
        }
    }
    AssignmentRepo::update_status(conn, &assignment.id, status, now)?;
    if let Some(seen_reason) = seen_reason {
        SeenRepo::record(
            conn,
            event_id,
            &assignment.track_code,
            &assignment.participant_id,
            &assignment.id,
            seen_reason,
            now,
        )?;
    }
    move_track(
        conn,
        event_id,
        &assignment.track_code,
        TrackState::AwaitingHandoff,
    )?;
    crate::fill_in_chain::on_slot_stranded(conn, assignment, now)?;
    Ok(status)
}

pub fn expire_offer(
    db: &Db,
    event_id: &str,
    assignment_id: &str,
    now: i64,
) -> Result<ExpireOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_open_event(&event, "offer expiry")?;
    let assignment = AssignmentRepo::get(db.conn(), assignment_id)?
        .ok_or_else(|| EngineError::AssignmentNotFound(assignment_id.to_string()))?;
    if assignment.status != AssignmentStatus::Offered {
        return Err(EngineError::WrongAssignmentState(assignment.status));
    }
    let claim_deadline_at = assignment
        .claim_deadline_at
        .or(assignment.due_at)
        .ok_or(EngineError::OfferExpired)?;
    if now < claim_deadline_at {
        return Err(EngineError::OfferNotDue);
    }

    let transaction = begin(db)?;
    open_event_in(&transaction, event_id, "offer expiry")?;
    AssignmentRepo::update_status(&transaction, &assignment.id, AssignmentStatus::Expired, now)?;
    move_track(
        &transaction,
        event_id,
        &assignment.track_code,
        TrackState::AwaitingHandoff,
    )?;
    let settings = parse_settings(&event)?;
    apply_expiry_policy(&transaction, &assignment, &settings, now)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "worker",
        "Offer expired",
        None,
        &serde_json::json!({
            "assignmentId": assignment.id,
            "trackCode": assignment.track_code,
            "participantId": assignment.participant_id,
        })
        .to_string(),
    )?;
    crate::fill_in_chain::on_slot_stranded(&transaction, &assignment, now)?;
    commit(transaction)?;

    Ok(ExpireOutcome {
        assignment_id: assignment.id,
        track_code: assignment.track_code,
    })
}

pub fn reveal(db: &Db, event_id: &str, now: i64) -> Result<RevealOutcome, EngineError> {
    reveal_with_channel(db, event_id, None, now)
}

/// How the reveal delivers the album (D-106).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AlbumDelivery {
    /// The ZIP fits the channel's upload limit, so the reveal attaches it.
    Attached,
    /// The ZIP is too large, so the reveal posts the host's link.
    Linked(String),
}

/// The words for one album delivery. The channel post and the reveal DM both
/// read this one builder, so their texts cannot drift (D-106).
#[derive(Debug, Clone, PartialEq, Eq)]
struct AlbumWords {
    /// The sentence that the reveal channel carries.
    post: String,
    /// The sentence that each reveal DM carries.
    dm: String,
}

impl AlbumDelivery {
    fn words(&self) -> AlbumWords {
        match self {
            Self::Attached => AlbumWords {
                post: "The album is attached to this post.".to_string(),
                dm: "The album is in the reveal channel.".to_string(),
            },
            Self::Linked(url) => AlbumWords {
                post: format!("The album is at {url}"),
                dm: format!("The album is at {url}"),
            },
        }
    }
}

/// The album that the host hands to the reveal: the ready ZIP, the channel
/// upload limit that the adapter reports, and the link that the host supplied
/// when the ZIP is too large (D-106).
struct RevealAlbum {
    zip: Vec<u8>,
    upload_limit: u64,
    url: Option<String>,
}

impl RevealAlbum {
    /// Attach the album when it fits, post the host's link when it does not,
    /// and refuse when it is too large and the host gave no link.
    fn delivery(&self) -> Result<AlbumDelivery, EngineError> {
        let bytes = self.zip.len() as u64;
        if bytes <= self.upload_limit {
            return Ok(AlbumDelivery::Attached);
        }
        match self.url.as_deref().map(album_link) {
            Some(Ok(url)) => Ok(AlbumDelivery::Linked(url)),
            Some(Err(error)) => Err(error),
            None => Err(EngineError::AlbumTooLarge {
                bytes,
                limit: self.upload_limit,
            }),
        }
    }
}

/// An album link is one http or https address with no spaces (D-106).
fn album_link(value: &str) -> Result<String, EngineError> {
    let url = value.trim();
    let lower = url.to_ascii_lowercase();
    let safe = !url.is_empty()
        && url.len() <= 500
        && url
            .chars()
            .all(|character| !character.is_whitespace() && !character.is_control());
    if safe && (lower.starts_with("http://") || lower.starts_with("https://")) {
        Ok(url.to_string())
    } else {
        Err(EngineError::AlbumLinkInvalid)
    }
}

pub fn reveal_with_channel(
    db: &Db,
    event_id: &str,
    reveal_channel_id: Option<&str>,
    now: i64,
) -> Result<RevealOutcome, EngineError> {
    reveal_with_album(db, event_id, reveal_channel_id, None, now)
}

/// The reveal that delivers the album (D-106). The host passes the ready ZIP,
/// the upload limit that the transport adapter reports, and the link that the
/// host supplied for an album that is too large to attach.
pub fn reveal_delivering(
    db: &Db,
    store: &BlobStore,
    event_id: &str,
    reveal_channel_id: &str,
    upload_limit: u64,
    album_url: Option<&str>,
    now: i64,
) -> Result<RevealOutcome, EngineError> {
    let zip = reveal_zip(db, store, event_id)?;
    let album = RevealAlbum {
        zip,
        upload_limit,
        url: album_url.map(str::to_string),
    };
    reveal_with_album(db, event_id, Some(reveal_channel_id), Some(album), now)
}

fn reveal_with_album(
    db: &Db,
    event_id: &str,
    reveal_channel_id: Option<&str>,
    album: Option<RevealAlbum>,
    now: i64,
) -> Result<RevealOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    match event.state {
        EventState::Active | EventState::Paused => {}
        _ => {
            return Err(EngineError::WrongEventState {
                action: "reveal",
                state: event.state,
                expected: "active or paused",
            });
        }
    }
    let transaction = begin_transition(db, event_id)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if !matches!(current.state, EventState::Active | EventState::Paused) {
        return Err(EngineError::WrongEventState {
            action: "reveal",
            state: current.state,
            expected: "active or paused",
        });
    }
    let active = AssignmentRepo::list_active(&transaction, event_id)?;
    if !active.is_empty() {
        return Err(EngineError::PendingAssignments {
            count: active.len(),
            ids: active.into_iter().map(|assignment| assignment.id).collect(),
        });
    }
    // MSW-213: the reveal names the exact turn that still needs a resolution
    // instead of a generic "resolve it in mission control". A turn that no
    // person can take is stranded, and the reveal passes it unchanged
    // (MSW-253).
    let settings = parse_settings(&current)?;
    if let Some(plan) = PlanRepo::latest(&transaction, event_id)? {
        for round in 0..plan.rounds {
            pass_stranded_round(&transaction, event_id, round, &settings, now)?;
        }
    }
    let pending = LateSeedRepo::list_pending(&transaction, event_id)?.len();
    if pending > 0 {
        return Err(EngineError::LateSeedsPending { count: pending });
    }
    let participants = ParticipantRepo::list_for_event(&transaction, event_id)?;
    let assignments = AssignmentRepo::list_for_event(&transaction, event_id)?;
    // The reveal checks the seal and publishes its canonical text (D-043).
    let mut seal = None;
    if let Some(plan) = PlanRepo::latest(&transaction, event_id)? {
        for round in 0..plan.rounds {
            let opened = RoundRepo::get(&transaction, event_id, round + 2)?
                .is_some_and(|row| row.opened_at.is_some());
            if !opened
                && !assignments
                    .iter()
                    .any(|assignment| assignment.round == round)
            {
                return Err(EngineError::PlanNotFinished { round });
            }
        }
        let planned = PlanRepo::list_assignments(&transaction, event_id, plan.version)?;
        verify_plan_commitment(&transaction, event_id, &plan, &planned)?;
        let (recipe, canonical) = commitment_canonical(&transaction, event_id, &plan, &planned)?;
        seal = Some((recipe, plan.commitment, canonical));
    }
    let participant_name = |user_id: &str| {
        participants
            .iter()
            .find(|participant| participant.user_id == user_id)
            .map(|participant| participant.display_name.clone())
            .unwrap_or_else(|| "Removed participant".to_string())
    };
    let titles = TrackTitleRepo::list_for_event(&transaction, event_id)?;
    let all_comments = TrackCommentRepo::list_for_event(&transaction, event_id)?;
    let mode = settings.mode;
    let mut tracks = Vec::new();
    for track in TrackRepo::list_for_event(&transaction, event_id)? {
        let entries = assignments
            .iter()
            .filter(|assignment| assignment.track_code == track.code)
            .filter(|assignment| {
                matches!(
                    assignment.status,
                    AssignmentStatus::Submitted
                        | AssignmentStatus::SkippedAfterClaim
                        | AssignmentStatus::SkippedBeforeClaim
                )
            })
            .map(|assignment| CreditEntry {
                round: assignment.round,
                participant_id: assignment.participant_id.clone(),
                display_name: participant_name(&assignment.participant_id),
                status: assignment.status,
                fill_in: crate::fill_in::is_fill_in_turn(event_id, assignment)
                    || participants
                        .iter()
                        .find(|participant| participant.user_id == assignment.participant_id)
                        .is_some_and(|participant| participant.role == Role::FillIn),
            })
            .collect();
        // D-053: a rewind keeps the discarded version as credited extra
        // material. The public post marks that pass as a B-side (MSW-282).
        let bside_holders = FileRepo::list_live_for_track(&transaction, event_id, &track.code)?
            .into_iter()
            .filter(|file| file.extra_material)
            .map(|file| file.holder_id)
            .collect();
        tracks.push(TrackCredits {
            title: titles
                .iter()
                .find(|title| title.track_code == track.code)
                .map(|title| title.title.clone()),
            comments: all_comments
                .iter()
                .filter(|comment| comment.track_code == track.code && comment.redacted_at.is_none())
                .map(|comment| RevealComment {
                    id: comment.id.clone(),
                    participant_id: comment.participant_id.clone(),
                    author_name: participant_name(&comment.participant_id),
                    kind: comment.kind.clone(),
                    body: comment.body.clone(),
                    created_at: comment.created_at,
                })
                .collect(),
            track_code: track.code,
            seed_owner_name: participant_name(&track.owner_id),
            seed_owner: track.owner_id,
            entries,
            bside_holders,
        });
    }
    let order = album_order(
        &tracks
            .iter()
            .map(|track| track.track_code.clone())
            .collect::<Vec<_>>(),
        event.seed,
    );
    tracks.sort_by_key(|track| {
        order
            .iter()
            .position(|code| code == &track.track_code)
            .unwrap_or(usize::MAX)
    });
    let skip_visibility = parse_settings(&event)?.skip_visibility;
    // The reveal transition mints the capability that turns host-only
    // identity into participant text (MSW-105).
    let next = current.state.transition_to(EventState::Reveal)?;
    let revealed = swap_core::Revealed::of(next).ok_or_else(|| EngineError::WrongEventState {
        action: "reveal",
        state: current.state,
        expected: "active or paused",
    })?;
    // D-106: the album is attached when its ZIP fits the server limit. A ZIP
    // that does not fit needs the host's link, and no link refuses the reveal.
    let album = album
        .map(|album| {
            let delivery = album.delivery()?;
            Ok::<_, EngineError>((album.zip, delivery))
        })
        .transpose()?;
    let words = album.as_ref().map(|(_, delivery)| delivery.words());
    let channel_note = match album.as_ref() {
        Some((_, AlbumDelivery::Linked(_))) => words.as_ref().map(|words| words.post.as_str()),
        _ => None,
    };
    let dm_note = words.as_ref().map(|words| words.dm.as_str());
    let effects = reveal_channel_id
        .filter(|channel_id| !channel_id.trim().is_empty())
        .map(|channel_id| {
            let mut effects = Vec::new();
            // The album post comes first, so the DM's "attached above" is true
            // for a reader in the channel.
            if let Some((zip, AlbumDelivery::Attached)) = &album {
                effects.push(Effect::ChannelFile {
                    channel_id: channel_id.to_string(),
                    filename: "album.zip".to_string(),
                    bytes: zip.clone(),
                    content: words
                        .as_ref()
                        .map(|words| words.post.clone())
                        .unwrap_or_default(),
                });
            }
            effects.extend(
                reveal_messages(&event.name, &tracks, skip_visibility, mode, channel_note)
                    .into_iter()
                    .map(|content| Effect::Channel {
                        channel_id: channel_id.to_string(),
                        content,
                    }),
            );
            if let Some((recipe, commitment, canonical)) = &seal {
                effects.push(Effect::ChannelFile {
                    channel_id: channel_id.to_string(),
                    filename: "verify.txt".to_string(),
                    bytes: canonical.clone().into_bytes(),
                    content: seal_caption(recipe, commitment),
                });
            }
            for participant in &participants {
                // D-107: a person who left still gets the reveal DM, because
                // they are credited in the album. Only a removal ends it.
                if participant.membership == Membership::Removed {
                    continue;
                }
                let dm = swap_core::RevealDmText::at_reveal(
                    swap_core::HostOnly::new(reveal_dm_content(
                        &event.name,
                        channel_id,
                        &tracks,
                        &participant.user_id,
                        dm_note,
                    )),
                    &revealed,
                );
                effects.push(Effect::RevealDm {
                    user_id: participant.user_id.clone(),
                    event_id: event_id.to_string(),
                    content: dm.content.clone(),
                });
            }
            effects
        })
        .unwrap_or_default();
    for decision in HostDecisionRepo::list_open(&transaction, event_id)? {
        // The reveal ends every phase: a card from an older round is stale.
        let track_code = decision
            .assignment_id
            .as_deref()
            .and_then(|id| AssignmentRepo::get(&transaction, id).ok().flatten())
            .map(|assignment| assignment.track_code);
        HostDecisionRepo::close(
            &transaction,
            &decision.id,
            "addressed",
            now,
            "the event revealed; the card is from an earlier phase",
        )?;
        AuditRepo::insert(
            &transaction,
            event_id,
            now,
            "Host",
            "Earlier-phase card closed",
            track_code.as_deref(),
            &serde_json::json!({
                "reason": "This card is from an earlier phase. The reveal closed it.",
                "kind": decision.kind,
                "assignmentId": decision.assignment_id,
            })
            .to_string(),
        )?;
    }
    EventRepo::set_state(&transaction, event_id, next, now)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Event revealed",
        None,
        &serde_json::json!({ "tracks": tracks.len() }).to_string(),
    )?;
    for (index, effect) in effects.iter().enumerate() {
        // Keep split reveal messages in order. The id remains stable per chunk.
        enqueue_effect(&transaction, event_id, effect, now + index as i64)?;
    }
    commit(transaction)?;
    if let Some(channel_id) = reveal_channel_id.filter(|channel| !channel.trim().is_empty()) {
        status_post::record_reveal_channel(db.conn(), event_id, channel_id)?;
    }
    status_post::refresh_quietly(db, event_id, reveal_channel_id, now);
    Ok(RevealOutcome { tracks, effects })
}

fn reveal_messages(
    event_name: &str,
    tracks: &[TrackCredits],
    skips: SkipVisibility,
    mode: Mode,
    album_note: Option<&str>,
) -> Vec<String> {
    const LIMIT: usize = 1_800;
    let event_name = safe_reveal_text(event_name);
    let mut messages = Vec::new();
    let mut current = format!("{event_name} — reveal");
    for track in tracks {
        // MSW-282: one pass per turn, in round order, with its round label.
        // A rewind pass is marked as a B-side.
        let editors = {
            let mut submitted = track
                .entries
                .iter()
                .filter(|entry| entry.status == AssignmentStatus::Submitted)
                .collect::<Vec<_>>();
            submitted.sort_by_key(|entry| entry.round);
            let names = submitted
                .iter()
                .map(|entry| {
                    let mut pass = format!(
                        "{} {}",
                        pass_label(mode, entry.round),
                        safe_reveal_text(&entry.display_name)
                    );
                    if entry.fill_in {
                        pass.push_str(" (stepped in)");
                    }
                    if track.bside_holders.contains(&entry.participant_id) {
                        pass.push_str(" (B-side)");
                    }
                    pass
                })
                .collect::<Vec<_>>();
            if names.is_empty() {
                String::new()
            } else {
                format!(" · edited by {}", names.join(" · "))
            }
        };
        let title = track
            .title
            .as_deref()
            .map(safe_reveal_text)
            .unwrap_or_else(|| track.track_code.clone());
        let skipped = track
            .entries
            .iter()
            .filter(|entry| {
                matches!(
                    entry.status,
                    AssignmentStatus::SkippedBeforeClaim | AssignmentStatus::SkippedAfterClaim
                )
            })
            .collect::<Vec<_>>();
        let skip_text = match (skips, skipped.len()) {
            (SkipVisibility::HostOnly, _) | (_, 0) => String::new(),
            (SkipVisibility::AnonymousAggregate, 1) => " · 1 skipped turn".to_string(),
            (SkipVisibility::AnonymousAggregate, count) => format!(" · {count} skipped turns"),
            (SkipVisibility::PublicNamed, _) => format!(
                " · skipped by {}",
                skipped
                    .iter()
                    .map(|entry| safe_reveal_text(&entry.display_name))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        };
        let mut line = format!(
            "\n**{}** ({})\nStarted by {}{}{}",
            title,
            track.track_code,
            safe_reveal_text(&track.seed_owner_name),
            editors,
            skip_text,
        );
        for comment in &track.comments {
            line.push_str(&format!(
                "\n  {}: {}",
                safe_reveal_text(&comment.author_name),
                safe_reveal_text(&comment.body)
            ));
        }
        if current.chars().count() + line.chars().count() > LIMIT {
            messages.push(current);
            current = format!("{event_name} — reveal (continued)");
        }
        current.push_str(&line);
    }
    messages.push(current);
    // D-106: an album that the reveal links instead of attaches states where
    // it is, in the words of the one album builder.
    if let Some(note) = album_note {
        let last = messages.len() - 1;
        messages[last].push_str("\n\n");
        messages[last].push_str(note);
    }
    let mut bounded = Vec::new();
    for message in messages {
        let chars: Vec<char> = message.chars().collect();
        if chars.len() <= 1_900 {
            bounded.push(message);
        } else {
            for chunk in chars.chunks(1_900) {
                bounded.push(chunk.iter().collect());
            }
        }
    }
    bounded
}

/// The label of one pass in the public reveal post (MSW-282). Classic rounds
/// start at R2 because R1 is the seed round; async waves start at wave 1.
fn pass_label(mode: Mode, round: u32) -> String {
    match mode {
        Mode::Classic => format!("R{}", round + 2),
        Mode::Async => format!("Batch {}", round + 1),
    }
}

fn safe_reveal_text(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect::<String>()
        .replace("@everyone", "@ everyone")
        .replace("@here", "@ here")
        .replace("<@", "< @")
        .replace("<#", "< #")
}

/// The reveal DM to one participant (MSW-224). It names only the tracks that
/// this person edited, with their titles and the seed owner, which the reveal
/// publishes at the same moment. An untitled track keeps its code. It says
/// where the album is and uses no internal word of the domain model.
fn reveal_dm_content(
    event_name: &str,
    reveal_channel_id: &str,
    tracks: &[TrackCredits],
    user_id: &str,
    album_note: Option<&str>,
) -> String {
    const LIMIT: usize = 1_900;
    let event_name = safe_reveal_text(event_name);
    // The footer must not promise every title when a track has none.
    let footer = if tracks.iter().all(|track| track.title.is_some()) {
        format!("\n\nEvery track, every title, and all credits are in <#{reveal_channel_id}>.")
    } else {
        format!(
            "\n\nEvery track and all credits are in <#{reveal_channel_id}>. A track without a title keeps its code."
        )
    };
    // D-106: the DM states how the album arrived, in the words of the one
    // album builder that the channel post also reads.
    let album_note = album_note
        .map(|note| format!("\n\n{note}"))
        .unwrap_or_default();
    let mut content = format!("{event_name} is live — the reveal is here.");
    let mut edited = tracks
        .iter()
        .filter(|track| {
            track.entries.iter().any(|entry| {
                entry.participant_id == user_id && entry.status == AssignmentStatus::Submitted
            })
        })
        .map(|track| {
            let owner = safe_reveal_text(&track.seed_owner_name);
            match &track.title {
                Some(title) => format!("• **{}** — started by {owner}.", safe_reveal_text(title)),
                None => format!("• Track {} — started by {owner}.", track.track_code),
            }
        })
        .collect::<Vec<_>>();
    // Discord reads 2,000 characters. Keep the album note and the footer and
    // drop the lines that do not fit, so the DM stays one message. The album
    // has every title.
    const NOTE: &str = "…the rest are in the reveal channel.";
    let mut used = content.chars().count()
        + "\n\nYou edited:\n".chars().count()
        + album_note.chars().count()
        + footer.chars().count()
        + NOTE.chars().count()
        + 1;
    let mut keep = edited.len();
    for (index, line) in edited.iter().enumerate() {
        if used + line.chars().count() + 1 > LIMIT {
            keep = index;
            break;
        }
        used += line.chars().count() + 1;
    }
    if keep < edited.len() {
        edited.truncate(keep);
        edited.push(NOTE.to_string());
    }
    if !edited.is_empty() {
        content.push_str("\n\nYou edited:\n");
        content.push_str(&edited.join("\n"));
    }
    content.push_str(&album_note);
    content.push_str(&footer);
    content
}

/// Build the host-only reveal package. The package contains names and comments.
/// It never contains file bytes or absolute paths. Audio is addressed by opaque
/// file id through the preview protocol.
pub fn reveal_package(db: &Db, event_id: &str) -> Result<RevealPackage, EngineError> {
    let event = load_event(db, event_id)?;
    let participants = ParticipantRepo::list_for_event(db.conn(), event_id)?;
    let assignments = AssignmentRepo::list_for_event(db.conn(), event_id)?;
    let titles = TrackTitleRepo::list_for_event(db.conn(), event_id)?;
    let comments = TrackCommentRepo::list_for_event(db.conn(), event_id)?;
    // D-110: the host chose at the ban to leave this name out of the credits.
    let hidden = swap_db::HiddenCreditRepo::list_for_event(db.conn(), event_id)?;
    let name_of = |user_id: &str| {
        if user_id == HOST_COMMENT_AUTHOR {
            return "Host".to_string();
        }
        if hidden.iter().any(|hidden| hidden == user_id) {
            return crate::blocks::HIDDEN_CREDIT_NAME.to_string();
        }
        participants
            .iter()
            .find(|participant| participant.user_id == user_id)
            .map(|participant| participant.display_name.clone())
            .unwrap_or_else(|| crate::blocks::HIDDEN_CREDIT_NAME.to_string())
    };
    // D-102: what each version holds and what its editor changed.
    let summaries = crate::round_summary::summaries_for_event(db, event_id)?;
    let mut tracks = Vec::new();
    for track in TrackRepo::list_for_event(db.conn(), event_id)? {
        let mut credits = Vec::new();
        let mut stats = RevealStats::default();
        let mut contributors = std::collections::BTreeSet::new();
        contributors.insert(track.owner_id.clone());
        for assignment in assignments
            .iter()
            .filter(|assignment| assignment.track_code == track.code)
        {
            match assignment.status {
                AssignmentStatus::Submitted => {
                    let fill_in = crate::fill_in::is_fill_in_turn(event_id, assignment)
                        || participants
                            .iter()
                            .find(|participant| participant.user_id == assignment.participant_id)
                            .is_some_and(|participant| participant.role == Role::FillIn);
                    credits.push(CreditEntry {
                        round: assignment.round,
                        participant_id: assignment.participant_id.clone(),
                        display_name: name_of(&assignment.participant_id),
                        status: assignment.status,
                        fill_in,
                    });
                    stats.edits += 1;
                    if fill_in {
                        stats.fill_ins += 1;
                    }
                    contributors.insert(assignment.participant_id.clone());
                }
                AssignmentStatus::SkippedAfterClaim | AssignmentStatus::SkippedBeforeClaim => {
                    credits.push(CreditEntry {
                        round: assignment.round,
                        participant_id: String::new(),
                        display_name: "No edit".to_string(),
                        status: assignment.status,
                        fill_in: false,
                    });
                    stats.skips += 1;
                }
                _ => {}
            }
        }
        credits.sort_by_key(|entry| entry.round);
        stats.contributors = contributors.len() as u32;
        let track_comments = comments
            .iter()
            .filter(|comment| comment.track_code == track.code && comment.redacted_at.is_none())
            .map(|comment| RevealComment {
                id: comment.id.clone(),
                participant_id: comment.participant_id.clone(),
                author_name: name_of(&comment.participant_id),
                kind: comment.kind.clone(),
                body: comment.body.clone(),
                created_at: comment.created_at,
            })
            .collect();
        // MSW-127: a quarantined version is out of the album, so it is out of
        // the reveal too. The bytes stay on this computer.
        let files = FileRepo::list_live_for_track(db.conn(), event_id, &track.code)?;
        let final_version = files.last().map(|file| file.version).unwrap_or(0);
        let versions = files
            .iter()
            .map(|file| {
                let round = assignments
                    .iter()
                    .find(|assignment| {
                        assignment.track_code == track.code
                            && assignment.participant_id == file.holder_id
                            && assignment.status == AssignmentStatus::Submitted
                    })
                    .map(|assignment| assignment.round);
                RevealVersion {
                    version: file.version,
                    holder_id: file.holder_id.clone(),
                    holder_name: name_of(&file.holder_id),
                    role: if file.version == 1 {
                        RevealVersionRole::Seed
                    } else {
                        RevealVersionRole::Edit
                    },
                    round,
                    file_id: file.id.clone(),
                    extension: file.extension.clone(),
                    created_at: file.created_at,
                    playable: is_playable(&file.extension),
                    final_version: file.version == final_version,
                    extra_material: file.extra_material,
                    imported_by_host: file.source == "host_import",
                    summary: summaries.get(&file.id).cloned(),
                }
            })
            .collect();
        tracks.push(RevealTrack {
            position: 0,
            track_code: track.code.clone(),
            title: titles
                .iter()
                .find(|title| title.track_code == track.code)
                .map(|title| title.title.clone()),
            seed_owner_id: track.owner_id.clone(),
            seed_owner_name: name_of(&track.owner_id),
            credits,
            comments: track_comments,
            versions,
            stats,
        });
    }
    let order = album_order(
        &tracks
            .iter()
            .map(|track| track.track_code.clone())
            .collect::<Vec<_>>(),
        event.seed,
    );
    let mut album = Vec::with_capacity(tracks.len());
    for (index, code) in order.iter().enumerate() {
        if let Some(mut track) = tracks
            .iter()
            .find(|track| &track.track_code == code)
            .cloned()
        {
            track.position = index as u32 + 1;
            album.push(track);
        }
    }
    // The host reads the exact channel posts before the publish. Build them
    // from the same album so the preview cannot drift from the reveal.
    let credits: Vec<TrackCredits> = album
        .iter()
        .map(|track| TrackCredits {
            track_code: track.track_code.clone(),
            title: track.title.clone(),
            seed_owner: track.seed_owner_id.clone(),
            seed_owner_name: track.seed_owner_name.clone(),
            entries: track.credits.clone(),
            comments: track.comments.clone(),
            bside_holders: track
                .versions
                .iter()
                .filter(|version| version.extra_material)
                .map(|version| version.holder_id.clone())
                .collect(),
        })
        .collect();
    let settings = parse_settings(&event)?;
    let posts = reveal_messages(
        &event.name,
        &credits,
        settings.skip_visibility,
        settings.mode,
        None,
    );
    Ok(RevealPackage {
        event_name: event.name,
        event_state: event.state,
        published: matches!(event.state, EventState::Reveal | EventState::Archived),
        album,
        posts,
    })
}

fn is_playable(extension: &str) -> bool {
    matches!(
        extension,
        "it" | "mptm" | "xm" | "mod" | "s3m" | "mtm" | "669" | "wav" | "flac" | "mp3" | "ogg"
    )
}

/// Build the reveal ZIP: one final audio file per track plus a credits JSON.
pub fn reveal_zip(db: &Db, store: &BlobStore, event_id: &str) -> Result<Vec<u8>, EngineError> {
    let package = reveal_package(db, event_id)?;
    let event = load_event(db, event_id)?;
    let mode = parse_settings(&event)?.mode;
    // Classic credits name the round index; async credits name the wave.
    let credit_json = |credit: &CreditEntry| {
        let mut entry = serde_json::json!({
            "name": credit.display_name,
            "status": format!("{:?}", credit.status),
            "fillIn": credit.fill_in,
        });
        if mode == Mode::Async {
            entry["wave"] = serde_json::json!(credit.round + 1);
        } else {
            entry["round"] = serde_json::json!(credit.round);
        }
        entry
    };
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut manifest = Vec::new();
    for track in &package.album {
        let final_version = track
            .versions
            .iter()
            .find(|version| version.final_version)
            .or_else(|| track.versions.last());
        let Some(version) = final_version else {
            continue;
        };
        let file = FileRepo::get(db.conn(), &version.file_id)?
            .ok_or_else(|| EngineError::NoFile(track.track_code.clone()))?;
        let bytes = store.read(&file.sha256)?;
        let name = format!(
            "{:02}_{}.{}",
            track.position, track.track_code, version.extension
        );
        writer
            .start_file(&name, options)
            .map_err(|error| EngineError::RevealZip(error.to_string()))?;
        std::io::Write::write_all(&mut writer, &bytes)
            .map_err(|error| EngineError::RevealZip(error.to_string()))?;
        // D-053: a version that a rewind replaced is a credited B-side. Keep
        // it beside the final track, never instead of it.
        let mut extras = Vec::new();
        for extra in track
            .versions
            .iter()
            .filter(|version| version.extra_material)
        {
            let extra_file = FileRepo::get(db.conn(), &extra.file_id)?
                .ok_or_else(|| EngineError::NoFile(track.track_code.clone()))?;
            let extra_bytes = store.read(&extra_file.sha256)?;
            let extra_name = format!(
                "{:02}_{}_bside_v{}.{}",
                track.position, track.track_code, extra.version, extra.extension
            );
            writer
                .start_file(&extra_name, options)
                .map_err(|error| EngineError::RevealZip(error.to_string()))?;
            std::io::Write::write_all(&mut writer, &extra_bytes)
                .map_err(|error| EngineError::RevealZip(error.to_string()))?;
            extras.push(serde_json::json!({
                "version": extra.version,
                "holder": extra.holder_name,
                "file": extra_name,
            }));
        }
        manifest.push(serde_json::json!({
            "position": track.position,
            "trackCode": track.track_code,
            "title": track.title,
            "seedOwner": track.seed_owner_name,
            "file": name,
            "credits": track.credits.iter().map(credit_json).collect::<Vec<_>>(),
            "versions": track
                .versions
                .iter()
                .filter(|version| !version.extra_material)
                .map(version_json)
                .collect::<Vec<_>>(),
            "extras": extras,
        }));
    }
    // REQ-REVEAL-004: the cover is an image made from the event title and the
    // credits, so the album opens with the names (MSW-282).
    writer
        .start_file("cover.svg", options)
        .map_err(|error| EngineError::RevealZip(error.to_string()))?;
    std::io::Write::write_all(&mut writer, reveal_cover(&package).as_bytes())
        .map_err(|error| EngineError::RevealZip(error.to_string()))?;
    let seal = match verify_commitment(db, event_id) {
        Ok(seal) => Some(seal),
        Err(EngineError::NoPlan) => None,
        Err(error) => return Err(error),
    };
    if let Some(seal) = &seal {
        writer
            .start_file("verify.txt", options)
            .map_err(|error| EngineError::RevealZip(error.to_string()))?;
        std::io::Write::write_all(&mut writer, seal.canonical.as_bytes())
            .map_err(|error| EngineError::RevealZip(error.to_string()))?;
    }
    writer
        .start_file("README.txt", options)
        .map_err(|error| EngineError::RevealZip(error.to_string()))?;
    let readme = format!(
        "{}\n\nFinal tracks and credits from Monsquaz Swap.\n{}",
        package.event_name,
        seal.as_ref()
            .map(|seal| format!(
                "\nverify.txt is the schedule recipe. {}\n",
                seal_caption(&seal.recipe, &seal.commitment)
            ))
            .unwrap_or_default()
    );
    std::io::Write::write_all(&mut writer, readme.as_bytes())
        .map_err(|error| EngineError::RevealZip(error.to_string()))?;
    writer
        .start_file("credits.json", options)
        .map_err(|error| EngineError::RevealZip(error.to_string()))?;
    let body = serde_json::to_vec_pretty(&manifest)?;
    std::io::Write::write_all(&mut writer, &body)
        .map_err(|error| EngineError::RevealZip(error.to_string()))?;
    writer
        .finish()
        .map(|cursor| cursor.into_inner())
        .map_err(|error| EngineError::RevealZip(error.to_string()))
}

/// One version of a track in the ZIP credits (D-102): who delivered it, its
/// length, and what it changed. The album is public after the reveal, so the
/// summary can travel with it then. A fact that the bot did not measure is
/// null. The new names are not in the album: they are the host's check.
fn version_json(version: &RevealVersion) -> serde_json::Value {
    let summary = version
        .summary
        .as_ref()
        .filter(|summary| summary.summarised);
    serde_json::json!({
        "version": version.version,
        "by": version.holder_name,
        "length": summary.and_then(|summary| summary.length.clone()),
        "change": summary.and_then(|summary| summary.change.clone()),
    })
}

/// The cover image of the reveal ZIP (REQ-REVEAL-004, MSW-282). It is an SVG
/// built from the event name and the credits, so it needs no image library
/// and no network. The font is the reader's own sans-serif face.
fn reveal_cover(package: &RevealPackage) -> String {
    let event_name = escape_xml(&package.event_name);
    let mut rows = String::new();
    let mut y = 260;
    for track in &package.album {
        let title = escape_xml(track.title.as_deref().unwrap_or(&track.track_code));
        let editors = track
            .credits
            .iter()
            .filter(|credit| credit.status == AssignmentStatus::Submitted)
            .map(|credit| escape_xml(&credit.display_name))
            .collect::<Vec<_>>();
        let credit_line = if editors.is_empty() {
            format!("Seed: {}", escape_xml(&track.seed_owner_name))
        } else {
            format!(
                "Seed: {} · Edits: {}",
                escape_xml(&track.seed_owner_name),
                editors.join(", ")
            )
        };
        rows.push_str(&format!(
            "<text x=\"80\" y=\"{y}\" font-size=\"34\" fill=\"#f5f1e8\">{:02}  {title}</text>\n\
             <text x=\"80\" y=\"{}\" font-size=\"22\" fill=\"#9aa4b2\">{credit_line}</text>\n",
            track.position,
            y + 32
        ));
        y += 84;
    }
    let height = y.max(360);
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1200\" height=\"{height}\" viewBox=\"0 0 1200 {height}\">\n\
         <rect width=\"1200\" height=\"{height}\" fill=\"#0b1020\"/>\n\
         <text x=\"80\" y=\"120\" font-size=\"64\" fill=\"#f5f1e8\" font-family=\"sans-serif\">{event_name}</text>\n\
         <text x=\"80\" y=\"170\" font-size=\"26\" fill=\"#9aa4b2\" font-family=\"sans-serif\">An album from Monsquaz Swap · {tracks} tracks</text>\n\
         {rows}</svg>\n",
        tracks = package.album.len(),
    )
}

fn escape_xml(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn set_track_title(
    db: &Db,
    event_id: &str,
    track_code: &str,
    title: &str,
    actor_id: &str,
    now: i64,
) -> Result<TrackTitleRecord, EngineError> {
    let event = load_event(db, event_id)?;
    if !matches!(event.state, EventState::Active | EventState::Paused) {
        return Err(EngineError::WrongEventState {
            action: "title",
            state: event.state,
            expected: "active or paused",
        });
    }
    let title = title.trim();
    if title.is_empty() {
        return Err(EngineError::EmptyTitle);
    }
    if title.chars().count() > 80 {
        return Err(EngineError::TitleTooLong);
    }
    let transaction = begin(db)?;
    open_event_in(&transaction, event_id, "title")?;
    let track = TrackRepo::get(&transaction, event_id, track_code)?
        .ok_or_else(|| EngineError::TrackNotFound(track_code.to_string()))?;
    let mut fallback = false;
    let mut final_holder: Option<String> = None;
    if actor_id != "host" {
        if TrackTitleRepo::get(&transaction, event_id, track_code)?.is_some() {
            return Err(EngineError::TitleAlreadySet);
        }
        let assignments = AssignmentRepo::list_for_event(&transaction, event_id)?;
        let final_round = PlanRepo::latest(&transaction, event_id)?
            .map(|plan| plan.rounds.saturating_sub(1))
            .ok_or(EngineError::NoPlan)?;
        final_holder = assignments
            .iter()
            .filter(|assignment| {
                assignment.track_code == track_code
                    && assignment.status == AssignmentStatus::Submitted
                    && assignment.round == final_round
            })
            .max_by_key(|assignment| assignment.round)
            .map(|assignment| assignment.participant_id.clone());
        let previous = assignments
            .iter()
            .filter(|assignment| {
                assignment.track_code == track_code
                    && assignment.status == AssignmentStatus::Submitted
                    && assignment.round < final_round
            })
            .max_by_key(|assignment| assignment.round)
            .map(|assignment| assignment.participant_id.as_str());
        match final_holder.as_deref() {
            Some(holder) if holder == actor_id => {}
            Some(_) if previous == Some(actor_id) => fallback = true,
            _ => return Err(EngineError::NotTitleHolder),
        }
    }
    let record = TrackTitleRecord {
        event_id: event_id.to_string(),
        track_code: track.code,
        title: title.to_string(),
        set_by: actor_id.to_string(),
        created_at: now,
    };
    TrackTitleRepo::upsert(&transaction, &record)?;
    let (action, detail) = if fallback {
        (
            "Track title fallback",
            serde_json::json!({
                "trackCode": track_code,
                "actor": actor_id,
                "finalHolder": final_holder,
                "fallback": true,
                "reason": if actor_id == "host" {
                    "The host named the track."
                } else {
                    "The person editing named the track."
                }
            }),
        )
    } else {
        (
            "Track title set",
            serde_json::json!({
                "trackCode": track_code,
                "actor": actor_id,
                "fallback": false,
                "reason": if actor_id == "host" {
                    "The host named the track."
                } else {
                    "The person editing named the track."
                }
            }),
        )
    };
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        if actor_id == "host" { "Host" } else { actor_id },
        action,
        None,
        &detail.to_string(),
    )?;
    commit(transaction)?;
    Ok(record)
}

pub fn set_track_title_for_user(
    db: &Db,
    event_id: &str,
    user_id: &str,
    title: &str,
    now: i64,
) -> Result<TrackTitleRecord, EngineError> {
    set_track_title_for_user_on_track(db, event_id, user_id, None, title, now)
}

/// Set a title for a track from an earlier round. The optional track code
/// lets a previous submitter name the track without a new plan version.
pub fn set_track_title_for_user_on_track(
    db: &Db,
    event_id: &str,
    user_id: &str,
    track_code: Option<&str>,
    title: &str,
    now: i64,
) -> Result<TrackTitleRecord, EngineError> {
    if let Some(track_code) = track_code {
        return set_track_title(db, event_id, track_code, title, user_id, now);
    }
    let (waiting, holds_final) = titles_waiting(db, event_id, user_id)?;
    let mut waiting = waiting;
    let track_code = match waiting.len() {
        0 if holds_final => return Err(EngineError::TitleAlreadySet),
        0 => return Err(EngineError::NotTitleHolder),
        1 => waiting.remove(0),
        _ => return Err(EngineError::TitleTrackChoice(waiting)),
    };
    set_track_title(db, event_id, &track_code, title, user_id, now)
}

/// The tracks that wait for a title from this person, and whether the person
/// holds a submitted final edit. A track waits when the person holds its
/// final edit, or edited it before and its final edit is in.
pub fn titles_waiting(
    db: &Db,
    event_id: &str,
    user_id: &str,
) -> Result<(Vec<String>, bool), EngineError> {
    let final_round = PlanRepo::latest(db.conn(), event_id)?
        .map(|plan| plan.rounds.saturating_sub(1))
        .ok_or(EngineError::NoPlan)?;
    let assignments = AssignmentRepo::list_for_event(db.conn(), event_id)?;
    let submitted = |round_ok: &dyn Fn(u32) -> bool| {
        assignments
            .iter()
            .filter(|assignment| {
                assignment.participant_id == user_id
                    && assignment.status == AssignmentStatus::Submitted
                    && round_ok(assignment.round)
            })
            .map(|assignment| assignment.track_code.clone())
            .collect::<Vec<_>>()
    };
    let own = submitted(&|round| round == final_round);
    let mut waiting = Vec::new();
    for code in own
        .iter()
        .cloned()
        .chain(submitted(&|round| round < final_round))
    {
        let fallback = !own.contains(&code);
        let finished = assignments.iter().any(|assignment| {
            assignment.track_code == code
                && assignment.round == final_round
                && assignment.status == AssignmentStatus::Submitted
        });
        let may_name = !fallback
            || (finished
                && title_fallback_holder(db.conn(), event_id, &code, final_round)?
                    .is_some_and(|(holder, _)| holder == user_id));
        if may_name
            && !waiting.contains(&code)
            && TrackTitleRepo::get(db.conn(), event_id, &code)?.is_none()
        {
            waiting.push(code);
        }
    }
    Ok((waiting, !own.is_empty()))
}

pub fn add_track_comment(
    db: &Db,
    event_id: &str,
    track_code: &str,
    participant_id: &str,
    kind: &str,
    body: &str,
    now: i64,
) -> Result<TrackCommentRecord, EngineError> {
    let event = load_event(db, event_id)?;
    if !matches!(event.state, EventState::Active | EventState::Paused) {
        return Err(EngineError::WrongEventState {
            action: "comment",
            state: event.state,
            expected: "active or paused",
        });
    }
    if !matches!(kind, "comment" | "questionnaire") {
        return Err(EngineError::InvalidCommentKind);
    }
    let body = body.trim();
    if body.is_empty() {
        return Err(EngineError::EmptyComment);
    }
    if body.chars().count() > 1_000 {
        return Err(EngineError::CommentTooLong);
    }
    let transaction = begin(db)?;
    open_event_in(&transaction, event_id, "comment")?;
    let track = TrackRepo::get(&transaction, event_id, track_code)?
        .ok_or_else(|| EngineError::TrackNotFound(track_code.to_string()))?;
    // The host can add a note that belongs to the host. Any other author must
    // be a participant who touched the track.
    if participant_id != HOST_COMMENT_AUTHOR {
        ParticipantRepo::get(&transaction, event_id, participant_id)?
            .ok_or_else(|| EngineError::ParticipantNotFound(participant_id.to_string()))?;
        let contributed = track.owner_id == participant_id
            || AssignmentRepo::list_for_event(&transaction, event_id)?
                .iter()
                .any(|assignment| {
                    assignment.track_code == track_code
                        && assignment.participant_id == participant_id
                });
        if !contributed {
            return Err(EngineError::NotTrackContributor);
        }
    }
    let record = TrackCommentRecord {
        id: crate::ids::comment_id(event_id, track_code, participant_id, kind, body, now),
        event_id: event_id.to_string(),
        track_code: track_code.to_string(),
        participant_id: participant_id.to_string(),
        kind: kind.to_string(),
        body: body.to_string(),
        redacted_at: None,
        created_at: now,
    };
    TrackCommentRepo::insert(&transaction, &record)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        participant_id,
        "Track comment added",
        None,
        &serde_json::json!({ "trackCode": track_code, "kind": kind }).to_string(),
    )?;
    commit(transaction)?;
    Ok(record)
}

pub fn redact_track_comment(db: &Db, comment_id: &str, now: i64) -> Result<(), EngineError> {
    let transaction = begin(db)?;
    let comment = TrackCommentRepo::get(&transaction, comment_id)?
        .ok_or_else(|| EngineError::CommentNotFound(comment_id.to_string()))?;
    open_event_in(&transaction, &comment.event_id, "redaction")?;
    if comment.redacted_at.is_some() {
        return Err(EngineError::CommentAlreadyRedacted);
    }
    if !TrackCommentRepo::redact(&transaction, comment_id, now)? {
        return Err(EngineError::CommentAlreadyRedacted);
    }
    AuditRepo::insert(
        &transaction,
        &comment.event_id,
        now,
        "Host",
        "Track comment redacted",
        None,
        &serde_json::json!({
            "trackCode": comment.track_code,
            "commentId": comment.id
        })
        .to_string(),
    )?;
    commit(transaction)?;
    Ok(())
}

/// The number of extensions one turn can receive.
pub const MAX_EXTENSIONS: i64 = 2;

/// The lengths a host can extend one turn by: whole hours, from 1 hour to
/// 7 days (D-098). The deadline card offers 1, 3, 6, 12, and 24 hours and a
/// field for another length. A participant's own request stays at the fixed
/// lengths in `request_extension`.
pub const HOST_EXTENSION_HOURS: std::ops::RangeInclusive<i64> = 1..=168;

pub fn request_extension(
    db: &Db,
    event_id: &str,
    user_id: &str,
    hours: i64,
    now: i64,
    notify: bool,
) -> Result<ExtensionOutcome, EngineError> {
    if !matches!(hours, 1 | 6 | 12) {
        return Err(EngineError::InvalidExtensionHours);
    }
    let event = load_event(db, event_id)?;
    require_open_event(&event, "extension")?;
    let transaction = begin(db)?;
    open_event_in(&transaction, event_id, "extension")?;
    let assignment = AssignmentRepo::latest_for_participant(&transaction, event_id, user_id)?
        .ok_or(EngineError::NoActiveAssignment)?;
    if !matches!(
        assignment.status,
        AssignmentStatus::Claimed | AssignmentStatus::Overdue
    ) {
        return Err(EngineError::NoActiveAssignment);
    }
    let track = TrackRepo::get(&transaction, event_id, &assignment.track_code)?
        .ok_or_else(|| EngineError::NoFile(assignment.track_code.clone()))?;
    if track.state != TrackState::InCustody {
        return Err(EngineError::WrongAssignmentState(assignment.status));
    }
    let due_at = assignment.due_at.ok_or(EngineError::NoDeadline)?;
    DeadlineRepo::ensure(&transaction, &assignment.id)?;
    let deadline =
        DeadlineRepo::get(&transaction, &assignment.id)?.ok_or_else(|| EngineError::NoDeadline)?;
    if deadline.extension_count >= MAX_EXTENSIONS {
        AuditRepo::insert(
            &transaction,
            event_id,
            now,
            "worker",
            "Extension refused",
            None,
            &serde_json::json!({ "reason": "The bot refused the extension request.", "assignmentId": assignment.id })
                .to_string(),
        )?;
        if notify {
            enqueue_effect(
                &transaction,
                event_id,
                &Effect::Dm {
                    user_id: user_id.to_string(),
                    content: crate::copy::no_more_extensions(&assignment.track_code, due_at, now),
                },
                now,
            )?;
        }
        commit(transaction)?;
        return Ok(ExtensionOutcome {
            status: ExtensionStatus::Refused,
            due_at: None,
            decision_id: None,
        });
    }
    if let Some(open) =
        HostDecisionRepo::open_for_assignment(&transaction, &assignment.id, "extension")?
    {
        commit(transaction)?;
        return Ok(ExtensionOutcome {
            status: ExtensionStatus::PendingHost,
            due_at: Some(due_at),
            decision_id: Some(open.id),
        });
    }
    if assignment.status == AssignmentStatus::Claimed && deadline.extension_count == 0 && hours <= 6
    {
        let base = due_at.max(now);
        let new_due = base + hours * 3_600;
        if !AssignmentRepo::extend(&transaction, &assignment.id, new_due, now)? {
            return Err(EngineError::NoActiveAssignment);
        }
        DeadlineRepo::increment_extension(&transaction, &assignment.id)?;
        if let Some(open) =
            HostDecisionRepo::open_for_assignment(&transaction, &assignment.id, "overdue")?
        {
            HostDecisionRepo::close(
                &transaction,
                &open.id,
                "addressed",
                now,
                "extension approved",
            )?;
        }
        AuditRepo::insert(
            &transaction,
            event_id,
            now,
            "worker",
            "Extension approved",
            None,
            &serde_json::json!({
                "hours": hours,
                "assignmentId": assignment.id,
                "reason": "The bot approved the extension request."
            })
            .to_string(),
        )?;
        // The host hears about every confirmed request, also when the first
        // extension is approved without a decision card.
        enqueue_effect(
            &transaction,
            event_id,
            &Effect::HostAlert {
                key: format!("extension-approved:{}:{now}", assignment.id),
                content: format!(
                    "A participant took {hours} more hours for a track. The new deadline is <t:{new_due}:f>."
                ),
            },
            now,
        )?;
        if notify {
            enqueue_effect(
                &transaction,
                event_id,
                &Effect::Dm {
                    user_id: user_id.to_string(),
                    content: format!(
                        "You have {hours} more hours for track {}. New deadline: <t:{new_due}:f>. Send the edited file here before then.",
                        assignment.track_code
                    ),
                },
                now,
            )?;
        }
        commit(transaction)?;
        return Ok(ExtensionOutcome {
            status: ExtensionStatus::Approved,
            due_at: Some(new_due),
            decision_id: None,
        });
    }
    if let Some(open) =
        HostDecisionRepo::open_for_assignment(&transaction, &assignment.id, "extension")?
    {
        commit(transaction)?;
        return Ok(ExtensionOutcome {
            status: ExtensionStatus::PendingHost,
            due_at: Some(due_at),
            decision_id: Some(open.id),
        });
    }
    let decision_id = format!("{}:extension:{now}", assignment.id);
    HostDecisionRepo::insert(
        &transaction,
        &HostDecisionRecord {
            id: decision_id.clone(),
            event_id: event_id.to_string(),
            assignment_id: Some(assignment.id.clone()),
            kind: "extension".to_string(),
            status: "open".to_string(),
            requested_hours: Some(hours),
            created_at: now,
            decided_at: None,
            reason: None,
        },
    )?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        user_id,
        "Extension requested",
        None,
        &serde_json::json!({ "hours": hours, "assignmentId": assignment.id }).to_string(),
    )?;
    crate::cohost_card::open_cards(
        &transaction,
        event_id,
        &decision_id,
        &crate::cohost_card::CardDecision::Extension {
            decision_id: decision_id.clone(),
            assignment_id: assignment.id.clone(),
            track_code: assignment.track_code.clone(),
            hours,
        },
        now,
    )?;
    enqueue_effect(
        &transaction,
        event_id,
        &Effect::HostAlert {
            key: decision_id.clone(),
            content: "A participant requested an extension. Open the host decision card."
                .to_string(),
        },
        now,
    )?;
    if notify {
        enqueue_effect(
            &transaction,
            event_id,
            &Effect::Dm {
                user_id: user_id.to_string(),
                content: format!(
                    "You asked for {hours} more hours. You get a message here when the host decides."
                ),
            },
            now,
        )?;
    }
    commit(transaction)?;
    Ok(ExtensionOutcome {
        status: ExtensionStatus::PendingHost,
        due_at: Some(due_at),
        decision_id: Some(decision_id),
    })
}

pub fn decide_extension(
    db: &Db,
    decision_id: &str,
    approve: bool,
    reason: &str,
    now: i64,
) -> Result<ExtensionOutcome, EngineError> {
    decide_extension_as(
        db,
        decision_id,
        approve,
        reason,
        now,
        &crate::cohost::Actor::Host,
    )
}

/// The audited form (MSW-266). A co-host approves or refuses an extension
/// request through the same executor as every other decision.
pub fn decide_extension_as(
    db: &Db,
    decision_id: &str,
    approve: bool,
    reason: &str,
    now: i64,
    actor: &crate::cohost::Actor,
) -> Result<ExtensionOutcome, EngineError> {
    let transaction = begin(db)?;
    let decision = HostDecisionRepo::get(&transaction, decision_id)?
        .ok_or_else(|| EngineError::DecisionNotFound(decision_id.to_string()))?;
    if decision.status != "open" {
        return Err(EngineError::DecisionNotOpen);
    }
    if decision.kind != "extension" {
        return Err(EngineError::WrongDecisionKind(decision.kind));
    }
    let event = EventRepo::get(&transaction, &decision.event_id)?
        .ok_or_else(|| EngineError::EventNotFound(decision.event_id.clone()))?;
    require_open_event(&event, "extension decision")?;
    require_actor(&transaction, &decision.event_id, actor, now)?;
    let assignment_id = decision
        .assignment_id
        .clone()
        .ok_or_else(|| EngineError::DecisionNotFound(decision_id.to_string()))?;
    let assignment = AssignmentRepo::get(&transaction, &assignment_id)?
        .ok_or_else(|| EngineError::AssignmentNotFound(assignment_id.clone()))?;
    let track = TrackRepo::get(&transaction, &assignment.event_id, &assignment.track_code)?
        .ok_or_else(|| EngineError::NoFile(assignment.track_code.clone()))?;
    if track.state != TrackState::InCustody {
        return Err(EngineError::WrongAssignmentState(assignment.status));
    }
    let due_at = assignment.due_at.ok_or(EngineError::NoDeadline)?;
    if approve {
        DeadlineRepo::ensure(&transaction, &assignment_id)?;
        let deadline = DeadlineRepo::get(&transaction, &assignment_id)?
            .ok_or_else(|| EngineError::NoDeadline)?;
        if deadline.extension_count >= MAX_EXTENSIONS {
            HostDecisionRepo::close(&transaction, decision_id, "refused", now, "extension limit")?;
            AuditRepo::insert(
                &transaction,
                &decision.event_id,
                now,
                &actor.label(),
                "Extension refused",
                None,
                &with_actor(
                    serde_json::json!({ "reason": "extension limit", "assignmentId": assignment_id }),
                    actor,
                ),
            )?;
            enqueue_effect(
                &transaction,
                &decision.event_id,
                &Effect::Dm {
                    user_id: assignment.participant_id.clone(),
                    content: crate::copy::no_more_extensions(&assignment.track_code, due_at, now),
                },
                now,
            )?;
            commit(transaction)?;
            return Ok(ExtensionOutcome {
                status: ExtensionStatus::Refused,
                due_at: Some(due_at),
                decision_id: Some(decision_id.to_string()),
            });
        }
        let hours = decision.requested_hours.unwrap_or(6);
        let new_due = due_at.max(now) + hours * 3_600;
        if !AssignmentRepo::extend(&transaction, &assignment_id, new_due, now)? {
            return Err(EngineError::NoActiveAssignment);
        }
        DeadlineRepo::increment_extension(&transaction, &assignment_id)?;
        HostDecisionRepo::close(&transaction, decision_id, "approved", now, reason)?;
        if let Some(open) =
            HostDecisionRepo::open_for_assignment(&transaction, &assignment_id, "overdue")?
        {
            HostDecisionRepo::close(&transaction, &open.id, "addressed", now, reason)?;
        }
        AuditRepo::insert(
            &transaction,
            &decision.event_id,
            now,
            &actor.label(),
            "Extension approved",
            None,
            &with_actor(
                serde_json::json!({ "hours": hours, "assignmentId": assignment_id }),
                actor,
            ),
        )?;
        enqueue_effect(
            &transaction,
            &decision.event_id,
            &Effect::Dm {
                user_id: assignment.participant_id.clone(),
                content: if actor.is_cohost() {
                    format!(
                        "You got {hours} more hours for track {}. New deadline: <t:{new_due}:f>. Send the file here before then.",
                        assignment.track_code
                    )
                } else {
                    format!(
                        "The host approved your extension for track {}. New deadline: <t:{new_due}:f>. Send the file here before then.",
                        assignment.track_code
                    )
                },
            },
            now,
        )?;
        commit(transaction)?;
        return Ok(ExtensionOutcome {
            status: ExtensionStatus::Approved,
            due_at: Some(new_due),
            decision_id: Some(decision_id.to_string()),
        });
    }
    HostDecisionRepo::close(&transaction, decision_id, "refused", now, reason)?;
    AuditRepo::insert(
        &transaction,
        &decision.event_id,
        now,
        &actor.label(),
        "Extension refused",
        None,
        &with_actor(serde_json::json!({ "assignmentId": assignment_id }), actor),
    )?;
    enqueue_effect(
        &transaction,
        &decision.event_id,
        &Effect::Dm {
            user_id: assignment.participant_id.clone(),
            content: if actor.is_cohost() {
                if due_at > now {
                    format!("You got no more time. Your deadline stays <t:{due_at}:f>.")
                } else {
                    "You got no more time. The edit deadline has passed. Send your file here now."
                        .to_string()
                }
            } else if due_at > now {
                format!("The host said no to more time. Your deadline stays <t:{due_at}:f>.")
            } else {
                "The host said no to more time. The edit deadline has passed. Send your file here now."
                    .to_string()
            },
        },
        now,
    )?;
    commit(transaction)?;
    Ok(ExtensionOutcome {
        status: ExtensionStatus::Refused,
        due_at: Some(due_at),
        decision_id: Some(decision_id.to_string()),
    })
}

pub fn decide_deadline(
    db: &Db,
    assignment_id: &str,
    action: &str,
    hours: i64,
    reason: &str,
    now: i64,
) -> Result<DeadlineDecisionOutcome, EngineError> {
    decide_deadline_as(
        db,
        assignment_id,
        action,
        hours,
        reason,
        now,
        &crate::cohost::Actor::Host,
    )
}

/// Where a track goes after a missed turn. The host-appoints flow leaves an
/// empty spot for the host; saying "the next person" there is false.
fn missed_track_line(settings: &EventSettings) -> &'static str {
    if settings.mode == crate::settings::Mode::Async {
        "The track goes back to the queue."
    } else if settings.fill_in_flow == crate::settings::FillInFlow::AutoChain {
        "The track goes on to its next person."
    } else {
        "The host chooses who takes the track next, or it goes on unchanged."
    }
}

pub fn decide_deadline_as(
    db: &Db,
    assignment_id: &str,
    action: &str,
    hours: i64,
    reason: &str,
    now: i64,
    actor: &crate::cohost::Actor,
) -> Result<DeadlineDecisionOutcome, EngineError> {
    let transaction = begin(db)?;
    let assignment = AssignmentRepo::get(&transaction, assignment_id)?
        .ok_or_else(|| EngineError::AssignmentNotFound(assignment_id.to_string()))?;
    let event = EventRepo::get(&transaction, &assignment.event_id)?
        .ok_or_else(|| EngineError::EventNotFound(assignment.event_id.clone()))?;
    require_open_event(&event, "deadline decision")?;
    require_actor(&transaction, &assignment.event_id, actor, now)?;
    if !matches!(
        assignment.status,
        AssignmentStatus::Claimed | AssignmentStatus::Overdue
    ) {
        return Err(EngineError::WrongAssignmentState(assignment.status));
    }
    let track = TrackRepo::get(&transaction, &assignment.event_id, &assignment.track_code)?
        .ok_or_else(|| EngineError::NoFile(assignment.track_code.clone()))?;
    if track.state != TrackState::InCustody {
        return Err(EngineError::WrongAssignmentState(assignment.status));
    }
    let due_at = assignment.due_at.ok_or(EngineError::NoDeadline)?;
    let decision = HostDecisionRepo::open_for_assignment(&transaction, assignment_id, "overdue")?;
    match action {
        "extend" => {
            if !HOST_EXTENSION_HOURS.contains(&hours) {
                return Err(EngineError::InvalidExtensionHours);
            }
            DeadlineRepo::ensure(&transaction, assignment_id)?;
            let deadline = DeadlineRepo::get(&transaction, assignment_id)?
                .ok_or_else(|| EngineError::NoDeadline)?;
            if deadline.extension_count >= MAX_EXTENSIONS {
                return Err(EngineError::ExtensionLimit);
            }
            let round_model = EventRepo::round_model(&transaction, &assignment.event_id)?;
            let extra = hours * 3_600;
            let extension_secs = assignment.extension_secs + extra;
            let new_due = if round_model == 1 && !is_fill_in_turn(&assignment.event_id, &assignment)
            {
                // MSW-243: a deadline that passed days ago must not stay in the
                // past. The extension always gives at least its hours from now.
                RoundRepo::get(&transaction, &assignment.event_id, assignment.round + 2)?
                    .and_then(|round| round.deadline_at)
                    .map(|deadline_at| {
                        (deadline_at + extension_secs)
                            .max(due_at + extra)
                            .max(now + extra)
                    })
                    .unwrap_or(due_at.max(now) + extra)
            } else {
                due_at.max(now) + extra
            };
            if !AssignmentRepo::set_due(&transaction, assignment_id, new_due, extension_secs, now)?
            {
                return Err(EngineError::NoActiveAssignment);
            }
            // A per-turn extension moves only this turn. The round clock is
            // derived from the latest open turn, so it never claims a new end
            // for turns that did not move.
            // MSW-212: an extension reopens the turn. Return it to claimed so
            // the next passed deadline opens a fresh decision, and reset the
            // reminders so the holder hears about the new deadline.
            AssignmentRepo::revert_overdue(&transaction, assignment_id, now)?;
            DeadlineRepo::reset_reminders(&transaction, assignment_id)?;
            DeadlineRepo::increment_extension(&transaction, assignment_id)?;
            if let Some(decision) = decision {
                HostDecisionRepo::close(&transaction, &decision.id, "addressed", now, reason)?;
            }
            AuditRepo::insert(
                &transaction,
                &assignment.event_id,
                now,
                &actor.label(),
                "Deadline extended",
                None,
                &with_actor(
                    serde_json::json!({
                        "hours": hours,
                        "assignmentId": assignment_id,
                        "changes": [{ "label": "Due date", "before": due_at, "after": new_due }],
                    }),
                    actor,
                ),
            )?;
            let unit = if hours == 1 { "hour" } else { "hours" };
            enqueue_effect(
                &transaction,
                &assignment.event_id,
                &Effect::Dm {
                    user_id: assignment.participant_id.clone(),
                    content: if actor.is_cohost() {
                        // MSW-117: the participant never learns who decided.
                        format!(
                            "You got {hours} more {unit} for track {}. New deadline: <t:{new_due}:f>. Send the edited file here before then.",
                            assignment.track_code
                        )
                    } else {
                        format!(
                            "The host gave you {hours} more {unit} for track {}. New deadline: <t:{new_due}:f>. Send the edited file here before then.",
                            assignment.track_code
                        )
                    },
                },
                now,
            )?;
            commit(transaction)?;
            Ok(DeadlineDecisionOutcome {
                action: "extend".to_string(),
                due_at: Some(new_due),
            })
        }
        "missed" => {
            if assignment.status != AssignmentStatus::Overdue {
                return Err(EngineError::WrongAssignmentState(assignment.status));
            }
            SeenRepo::record(
                &transaction,
                &assignment.event_id,
                &assignment.track_code,
                &assignment.participant_id,
                &assignment.id,
                "deadline_missed",
                now,
            )?;
            AssignmentRepo::update_status(
                &transaction,
                assignment_id,
                AssignmentStatus::SkippedAfterClaim,
                now,
            )?;
            move_track(
                &transaction,
                &assignment.event_id,
                &assignment.track_code,
                TrackState::AwaitingHandoff,
            )?;
            crate::fill_in_chain::on_slot_stranded(&transaction, &assignment, now)?;
            if let Some(decision) = decision {
                HostDecisionRepo::close(&transaction, &decision.id, "addressed", now, reason)?;
            }
            // A request that arrived after the deadline belongs to the same
            // turn. Marking it missed closes the request; its buttons would
            // otherwise fail on the next press.
            if let Some(open) =
                HostDecisionRepo::open_for_assignment(&transaction, assignment_id, "extension")?
            {
                HostDecisionRepo::close(&transaction, &open.id, "addressed", now, reason)?;
            }
            AuditRepo::insert(
                &transaction,
                &assignment.event_id,
                now,
                &actor.label(),
                "Turn marked missed",
                None,
                &with_actor(
                    serde_json::json!({
                        "assignmentId": assignment_id,
                        "changes": [{ "label": "Turn status", "before": "Open", "after": "Missed" }],
                    }),
                    actor,
                ),
            )?;
            let next = missed_track_line(&parse_settings(&event)?);
            enqueue_effect(
                &transaction,
                &assignment.event_id,
                &Effect::Dm {
                    user_id: assignment.participant_id.clone(),
                    content: if actor.is_cohost() {
                        format!(
                            "Your turn on track {} was marked missed. You do not need to send a file for it. {next}",
                            assignment.track_code
                        )
                    } else {
                        format!(
                            "The host marked your turn on track {} as missed. You do not need to send a file for it. {next}",
                            assignment.track_code
                        )
                    },
                },
                now,
            )?;
            commit(transaction)?;
            Ok(DeadlineDecisionOutcome {
                action: "missed".to_string(),
                due_at: None,
            })
        }
        "wait" => {
            AuditRepo::insert(
                &transaction,
                &assignment.event_id,
                now,
                &actor.label(),
                "Deadline kept open",
                None,
                &with_actor(serde_json::json!({ "assignmentId": assignment_id }), actor),
            )?;
            commit(transaction)?;
            Ok(DeadlineDecisionOutcome {
                action: "wait".to_string(),
                due_at: Some(due_at),
            })
        }
        _ => Err(EngineError::WrongAssignmentState(assignment.status)),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpiryDecisionOutcome {
    pub action: String,
    pub assignment_id: Option<String>,
}

/// Decide one expired offer (MSW-084, MSW-085). The host can pause the
/// participant, start a cooldown, ignore the expiry, or re-offer the same
/// track when the re-offer setting is `host_decides`.
pub fn decide_expiry(
    db: &Db,
    decision_id: &str,
    action: &str,
    now: i64,
) -> Result<ExpiryDecisionOutcome, EngineError> {
    decide_expiry_as(db, decision_id, action, now, &crate::cohost::Actor::Host)
}

/// The audited form (MSW-266). A co-host decides an expired offer through the
/// same executor as every other decision.
pub fn decide_expiry_as(
    db: &Db,
    decision_id: &str,
    action: &str,
    now: i64,
    actor: &crate::cohost::Actor,
) -> Result<ExpiryDecisionOutcome, EngineError> {
    let transaction = begin(db)?;
    let decision = HostDecisionRepo::get(&transaction, decision_id)?
        .ok_or_else(|| EngineError::DecisionNotFound(decision_id.to_string()))?;
    if decision.kind != "expiry" {
        return Err(EngineError::WrongDecisionKind(decision.kind));
    }
    if decision.status != "open" {
        return Err(EngineError::DecisionNotOpen);
    }
    let assignment_id = decision
        .assignment_id
        .clone()
        .ok_or_else(|| EngineError::DecisionNotFound(decision_id.to_string()))?;
    let assignment = AssignmentRepo::get(&transaction, &assignment_id)?
        .ok_or_else(|| EngineError::AssignmentNotFound(assignment_id.clone()))?;
    let event = EventRepo::get(&transaction, &assignment.event_id)?
        .ok_or_else(|| EngineError::EventNotFound(assignment.event_id.clone()))?;
    require_open_event(&event, "expiry decision")?;
    require_actor(&transaction, &assignment.event_id, actor, now)?;
    let settings = parse_settings(&event)?;
    let mut participant = ParticipantRepo::get(
        &transaction,
        &assignment.event_id,
        &assignment.participant_id,
    )?
    .ok_or_else(|| EngineError::ParticipantNotFound(assignment.participant_id.clone()))?;
    match action {
        "ignore" => {
            HostDecisionRepo::close(&transaction, &decision.id, "addressed", now, action)?;
        }
        "cooldown" => {
            let until = now + EXPIRY_COOLDOWN_SECS;
            let mut state = ExpiryStateRepo::get(
                &transaction,
                &assignment.event_id,
                &assignment.participant_id,
            )?
            .unwrap_or_else(|| ExpiryStateRecord {
                event_id: assignment.event_id.clone(),
                participant_id: assignment.participant_id.clone(),
                updated_at: now,
                ..ExpiryStateRecord::default()
            });
            state.cooldown_until = Some(until);
            state.updated_at = now;
            ExpiryStateRepo::upsert(&transaction, &state)?;
            ExpiredPairRepo::set_cooldown(
                &transaction,
                &assignment.event_id,
                &assignment.track_code,
                &assignment.participant_id,
                Some(until),
            )?;
            HostDecisionRepo::close(&transaction, &decision.id, "addressed", now, action)?;
            enqueue_effect(
                &transaction,
                &assignment.event_id,
                &Effect::Dm {
                    user_id: assignment.participant_id.clone(),
                    content: format!(
                        "Your offers are on cooldown. Next offer earliest <t:{until}:R>."
                    ),
                },
                now,
            )?;
        }
        "pause" => {
            participant.readiness = Readiness::Paused;
            participant.updated_at = now;
            ParticipantRepo::upsert(&transaction, &participant)?;
            let mut state = ExpiryStateRepo::get(
                &transaction,
                &assignment.event_id,
                &assignment.participant_id,
            )?
            .unwrap_or_else(|| ExpiryStateRecord {
                event_id: assignment.event_id.clone(),
                participant_id: assignment.participant_id.clone(),
                updated_at: now,
                ..ExpiryStateRecord::default()
            });
            state.paused_at = Some(now);
            state.updated_at = now;
            ExpiryStateRepo::upsert(&transaction, &state)?;
            HostDecisionRepo::close(&transaction, &decision.id, "addressed", now, action)?;
            enqueue_effect(
                &transaction,
                &assignment.event_id,
                &Effect::Dm {
                    user_id: assignment.participant_id.clone(),
                    content: "Your offers are paused. Open /swap status and press Resume when you are ready."
                        .to_string(),
                },
                now,
            )?;
        }
        "reoffer" => {
            if settings.reoffer_after_expiry != ReofferAfterExpiry::HostDecides {
                return Err(EngineError::ReofferNotAllowed);
            }
            if participant.readiness != Readiness::Ready
                || participant.membership != Membership::Active
            {
                return Err(EngineError::ExpiryNotEligible(
                    "the participant is not ready".to_string(),
                ));
            }
            if AssignmentRepo::list_active(&transaction, &assignment.event_id)?
                .iter()
                .any(|active| active.participant_id == assignment.participant_id)
            {
                return Err(EngineError::ExpiryNotEligible(
                    "the participant already holds a track".to_string(),
                ));
            }
            if SeenRepo::has(
                &transaction,
                &assignment.event_id,
                &assignment.track_code,
                &assignment.participant_id,
            )? {
                return Err(EngineError::SeenPairOffer {
                    track: assignment.track_code.clone(),
                    participant: assignment.participant_id.clone(),
                });
            }
            let track = TrackRepo::get(&transaction, &assignment.event_id, &assignment.track_code)?
                .ok_or_else(|| EngineError::TrackNotFound(assignment.track_code.clone()))?;
            if matches!(track.state, TrackState::Final | TrackState::Retired) {
                return Err(EngineError::TrackPath(assignment.track_code.clone()));
            }
            if AssignmentRepo::list_active(&transaction, &assignment.event_id)?
                .iter()
                .any(|active| active.track_code == assignment.track_code)
            {
                return Err(EngineError::ExpiryNotEligible(
                    "the track has a person editing it".to_string(),
                ));
            }
            let round = AssignmentRepo::list_for_event(&transaction, &assignment.event_id)?
                .iter()
                .map(|row| row.round)
                .max()
                .map(|round| round + 1)
                .unwrap_or(0);
            let id = crate::ids::assignment_id(&assignment.event_id, round, &assignment.track_code);
            let due_at = now + settings.claim_window_secs;
            insert_offer(
                &transaction,
                &AssignmentRecord {
                    id: id.clone(),
                    event_id: assignment.event_id.clone(),
                    track_code: assignment.track_code.clone(),
                    participant_id: assignment.participant_id.clone(),
                    round,
                    status: AssignmentStatus::Offered,
                    offered_at: now,
                    claimed_at: None,
                    due_at: Some(due_at),
                    submitted_at: None,
                    created_at: now,
                    updated_at: now,
                    extension_secs: 0,
                    claim_deadline_at: Some(due_at),
                    late_by_host: false,
                },
            )?;
            move_track(
                &transaction,
                &assignment.event_id,
                &assignment.track_code,
                TrackState::Offered,
            )?;
            HostDecisionRepo::close(&transaction, &decision.id, "addressed", now, action)?;
            enqueue_effect(
                &transaction,
                &assignment.event_id,
                &Effect::Offer {
                    user_id: assignment.participant_id.clone(),
                    event_id: assignment.event_id.clone(),
                    assignment_id: id.clone(),
                    track_code: assignment.track_code.clone(),
                    due_at,
                    claim_window_secs: settings.claim_window_secs,
                },
                now,
            )?;
            AuditRepo::insert(
                &transaction,
                &assignment.event_id,
                now,
                &actor.label(),
                "Expired pair re-offered",
                Some(&assignment.track_code),
                &serde_json::json!({
                    "participantId": assignment.participant_id,
                    "assignmentId": id,
                    "round": round,
                })
                .to_string(),
            )?;
            AuditRepo::insert(
                &transaction,
                &assignment.event_id,
                now,
                &actor.label(),
                "Expiry decided",
                Some(&assignment.participant_id),
                &serde_json::json!({
                    "action": action,
                    "assignmentId": assignment_id,
                    "changes": [{ "label": "Expiry decision", "before": "No decision", "after": action }],
                })
                .to_string(),
            )?;
            commit(transaction)?;
            return Ok(ExpiryDecisionOutcome {
                action: action.to_string(),
                assignment_id: Some(id),
            });
        }
        _ => {
            return Err(EngineError::WrongDecisionKind(format!(
                "unknown expiry action {action}"
            )));
        }
    }
    AuditRepo::insert(
        &transaction,
        &assignment.event_id,
        now,
        "Host",
        "Expiry decided",
        Some(&assignment.participant_id),
        &serde_json::json!({
            "action": action,
            "assignmentId": assignment.id,
            "changes": [{ "label": "Expiry decision", "before": "No decision", "after": action }],
        })
        .to_string(),
    )?;
    commit(transaction)?;
    Ok(ExpiryDecisionOutcome {
        action: action.to_string(),
        assignment_id: None,
    })
}

pub fn open_decisions(db: &Db, event_id: &str) -> Result<Vec<HostDecisionRecord>, EngineError> {
    Ok(HostDecisionRepo::list_open(db.conn(), event_id)?)
}

/// The length of the automatic cooldown after an expired offer (D-041).
pub const EXPIRY_COOLDOWN_SECS: i64 = 24 * 60 * 60;
/// The second expiry of a pair pauses the event when the host chose strikes.
pub const EXPIRY_STRIKES_BEFORE_PAUSE: u32 = 2;

fn record_expired_pair(
    conn: &Connection,
    assignment: &AssignmentRecord,
    now: i64,
    cooldown_until: Option<i64>,
) -> Result<(), EngineError> {
    ExpiredPairRepo::record(
        conn,
        &ExpiredPairRecord {
            event_id: assignment.event_id.clone(),
            track_code: assignment.track_code.clone(),
            participant_id: assignment.participant_id.clone(),
            expiries: 1,
            last_expired_at: now,
            cooldown_until,
            last_assignment_id: Some(assignment.id.clone()),
        },
    )?;
    Ok(())
}

/// Apply the expiry protection preset (MSW-084). A classic expiry only
/// records the pair: classic has no async cooldown or pause.
pub(crate) fn apply_expiry_policy(
    conn: &Connection,
    assignment: &AssignmentRecord,
    settings: &EventSettings,
    now: i64,
) -> Result<(), EngineError> {
    let event_id = assignment.event_id.as_str();
    if settings.mode == Mode::Classic {
        record_expired_pair(conn, assignment, now, Some(now + EXPIRY_COOLDOWN_SECS))?;
        return Ok(());
    }
    record_expired_pair(conn, assignment, now, None)?;
    let Some(mut participant) = ParticipantRepo::get(conn, event_id, &assignment.participant_id)?
    else {
        return Ok(());
    };
    let mut state = ExpiryStateRepo::get(conn, event_id, &assignment.participant_id)?
        .unwrap_or_else(|| ExpiryStateRecord {
            event_id: event_id.to_string(),
            participant_id: assignment.participant_id.clone(),
            updated_at: now,
            ..ExpiryStateRecord::default()
        });
    state.strikes = state.strikes.saturating_add(1);
    state.updated_at = now;
    let mut cooldown_until = None;
    let mut pause = false;
    let mut host_review = false;
    match settings.expiry_protection {
        ExpiryProtection::StrikeCooldown => {
            if state.strikes >= EXPIRY_STRIKES_BEFORE_PAUSE {
                pause = true;
                state.paused_at = Some(now);
            } else {
                cooldown_until = Some(now + EXPIRY_COOLDOWN_SECS);
            }
        }
        ExpiryProtection::CooldownOnly => {
            cooldown_until = Some(now + EXPIRY_COOLDOWN_SECS);
        }
        ExpiryProtection::HostReview => host_review = true,
        ExpiryProtection::None => {}
    }
    state.cooldown_until = cooldown_until;
    ExpiryStateRepo::upsert(conn, &state)?;
    if let Some(until) = cooldown_until {
        ExpiredPairRepo::set_cooldown(
            conn,
            event_id,
            &assignment.track_code,
            &assignment.participant_id,
            Some(until),
        )?;
    }
    if pause {
        participant.readiness = Readiness::Paused;
        participant.updated_at = now;
        ParticipantRepo::upsert(conn, &participant)?;
        enqueue_effect(
            conn,
            event_id,
            &Effect::Dm {
                user_id: assignment.participant_id.clone(),
                content: crate::copy::offer_expired_paused().to_string(),
            },
            now,
        )?;
        enqueue_effect(
            conn,
            event_id,
            &Effect::HostAlert {
                key: format!("expiry-pause:{}", assignment.id),
                content: format!(
                    "{} had a second expired offer. The queue paused {} until a resume or a host action.",
                    participant.display_name, participant.display_name
                ),
            },
            now,
        )?;
        AuditRepo::insert(
            conn,
            event_id,
            now,
            "worker",
            "Participant auto-paused",
            Some(&assignment.participant_id),
            &serde_json::json!({
                "reason": "second expired offer",
                "assignmentId": assignment.id,
                "trackCode": assignment.track_code,
                "strikes": state.strikes,
            })
            .to_string(),
        )?;
    } else if let Some(until) = cooldown_until {
        enqueue_effect(
            conn,
            event_id,
            &Effect::Dm {
                user_id: assignment.participant_id.clone(),
                content: crate::copy::offer_expired_cooldown(until),
            },
            now,
        )?;
    }
    if host_review || settings.reoffer_after_expiry == ReofferAfterExpiry::HostDecides {
        if HostDecisionRepo::open_for_assignment(conn, &assignment.id, "expiry")?.is_none() {
            let decision_id = format!("{}:expiry", assignment.id);
            HostDecisionRepo::insert(
                conn,
                &HostDecisionRecord {
                    id: decision_id.clone(),
                    event_id: event_id.to_string(),
                    assignment_id: Some(assignment.id.clone()),
                    kind: "expiry".to_string(),
                    status: "open".to_string(),
                    requested_hours: None,
                    created_at: now,
                    decided_at: None,
                    reason: Some(format!(
                        "expiry protection {:?}; re-offer {:?}",
                        settings.expiry_protection, settings.reoffer_after_expiry
                    )),
                },
            )?;
            enqueue_effect(
                conn,
                event_id,
                &Effect::HostAlert {
                    key: format!("expiry-review:{}", assignment.id),
                    content: format!(
                        "An offer for track {} expired. The host decides the next step.",
                        assignment.track_code
                    ),
                },
                now,
            )?;
            crate::cohost_card::open_cards(
                conn,
                event_id,
                &decision_id,
                &crate::cohost_card::CardDecision::Expiry {
                    decision_id: decision_id.clone(),
                    assignment_id: assignment.id.clone(),
                    track_code: assignment.track_code.clone(),
                },
                now,
            )?;
        }
        enqueue_effect(
            conn,
            event_id,
            &Effect::Dm {
                user_id: assignment.participant_id.clone(),
                content: crate::copy::offer_expired_host_decides(&assignment.track_code),
            },
            now,
        )?;
    } else if !pause && cooldown_until.is_none() {
        enqueue_effect(
            conn,
            event_id,
            &Effect::Dm {
                user_id: assignment.participant_id.clone(),
                content: expired_offer_text(&assignment.track_code),
            },
            now,
        )?;
    }
    Ok(())
}

/// The meta key for the last time the gateway was online, in UTC seconds.
const LAST_ONLINE_KEY: &str = "bot.last_online_at";

/// Record that the bot loop runs now. A later start reads this time as the
/// start of an outage.
pub fn record_online(db: &Db, now: i64) -> Result<(), EngineError> {
    MetaRepo::set(db.conn(), LAST_ONLINE_KEY, &now.to_string())?;
    Ok(())
}

/// Record the moment the gateway leaves Online (MSW-270). A gateway window is
/// an outage: the loop must not record a later run time while the gateway is
/// down, so [`recover_outage`] measures the whole window on reconnect.
pub fn record_gateway_offline(db: &Db, now: i64) -> Result<(), EngineError> {
    record_online(db, now)
}

/// A gateway window this long or shorter is a blip: its deadlines move by
/// the window length and the host gets no card (D-054).
pub(crate) const OUTAGE_MIN_SECS: i64 = 60;

/// The host decision kind of the welcome-back card (D-054).
const OUTAGE_DECISION: &str = "outage";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutageReport {
    pub from: i64,
    pub to: i64,
    pub tracks: Vec<String>,
    /// The messages that never left the bot, one line per person (MSW-270).
    pub undelivered: Vec<String>,
}

/// The deadline that an outage can hold: the claim deadline of an offer, or
/// the edit deadline of a claimed track.
fn held_deadline(assignment: &AssignmentRecord) -> Option<i64> {
    match assignment.status {
        AssignmentStatus::Offered => assignment.claim_deadline_at.or(assignment.due_at),
        AssignmentStatus::Claimed | AssignmentStatus::Overdue => assignment.due_at,
        _ => None,
    }
}

/// The outage windows `(from, to]` of the open welcome-back cards of an
/// event.
fn outage_holds(conn: &Connection, event_id: &str) -> Result<Vec<(String, i64, i64)>, EngineError> {
    Ok(OutageHoldRepo::list_open(conn, event_id)?
        .into_iter()
        .map(|hold| (hold.decision_id, hold.offline_from, hold.offline_to))
        .collect())
}

fn is_held(holds: &[(String, i64, i64)], at: Option<i64>) -> bool {
    at.is_some_and(|at| holds.iter().any(|(_, from, to)| *from < at && at <= *to))
}

/// The new times of a deadline that the window `(from, to]` holds. `None`
/// when the deadline is outside the window.
fn shifted_times(assignment: &AssignmentRecord, from: i64, to: i64) -> Option<(i64, i64)> {
    let at = held_deadline(assignment).filter(|at| from < *at && *at <= to)?;
    let shift = to - from;
    let due_at = assignment.due_at.unwrap_or(at);
    let shifted_due = if from < due_at && due_at <= to {
        due_at + shift
    } else {
        due_at
    };
    Some(if assignment.status == AssignmentStatus::Offered {
        let new_claim = at + shift;
        (shifted_due.max(new_claim), new_claim)
    } else {
        (shifted_due, assignment.claim_deadline_at.unwrap_or(due_at))
    })
}

/// Hold every open deadline that fell inside the outage (D-054). The tick
/// records no expiry and no overdue mark for a held deadline. The host gets
/// one welcome-back card per event; only the host moves a deadline, with
/// [`extend_after_outage`]. Returns `None` when there was no outage.
///
/// A gateway window is an outage (MSW-270), not only a restart. A queued
/// offer that no person received gets a new claim window, so it never counts
/// as expired. A window of [`OUTAGE_MIN_SECS`] or shorter is a blip: its
/// deadlines move without a card, so nothing expires and the host is not
/// asked.
pub fn recover_outage(db: &Db, now: i64) -> Result<Option<OutageReport>, EngineError> {
    let from = MetaRepo::get(db.conn(), LAST_ONLINE_KEY)?
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|from| now > *from);
    let Some(from) = from else {
        record_online(db, now)?;
        return Ok(None);
    };
    let window = now - from;
    let card = window > OUTAGE_MIN_SECS;
    let mut tracks = Vec::new();
    let mut undelivered = Vec::new();
    let transaction = begin(db)?;
    for event in EventRepo::list_active(&transaction)? {
        if !card {
            // A blip: move the deadlines, and keep no card (D-054).
            shift_short_window(&transaction, &event.id, from, now, window)?;
            reoffer_queued_offers(&transaction, &event.id, from, now, window)?;
            continue;
        }
        // A queued offer that its person never received is re-offered, not
        // held: nothing expired, because nothing arrived.
        reoffer_queued_offers(&transaction, &event.id, from, now, window)?;
        let held = AssignmentRepo::list_active(&transaction, &event.id)?
            .into_iter()
            .filter(|assignment| held_deadline(assignment).is_some_and(|at| from < at && at <= now))
            .map(|assignment| assignment.track_code)
            .collect::<Vec<_>>();
        let lines = undelivered_lines(&transaction, &event.id)?;
        if held.is_empty() && lines.is_empty() {
            continue;
        }
        let decision_id = format!("{}:outage:{from}", event.id);
        HostDecisionRepo::insert(
            &transaction,
            &HostDecisionRecord {
                id: decision_id.clone(),
                event_id: event.id.clone(),
                assignment_id: None,
                kind: OUTAGE_DECISION.to_string(),
                status: "open".to_string(),
                requested_hours: None,
                created_at: now,
                decided_at: None,
                reason: None,
            },
        )?;
        OutageHoldRepo::insert(
            &transaction,
            &OutageHoldRecord {
                decision_id: decision_id.clone(),
                event_id: event.id.clone(),
                offline_from: from,
                offline_to: now,
            },
        )?;
        for (user_id, line) in &lines {
            OutageUndeliveredRepo::insert(
                &transaction,
                &OutageUndeliveredRecord {
                    decision_id: decision_id.clone(),
                    event_id: event.id.clone(),
                    user_id: user_id.clone(),
                    line: line.clone(),
                },
            )?;
        }
        // With no held deadline the entry still records the window, so the
        // audit names what the host must look at.
        let action = if held.is_empty() {
            "Outage window recorded"
        } else {
            "Deadlines held after an outage"
        };
        AuditRepo::insert(
            &transaction,
            &event.id,
            now,
            "worker",
            action,
            None,
            &serde_json::json!({
                "offlineFrom": from,
                "offlineTo": now,
                "tracks": held,
            })
            .to_string(),
        )?;
        tracks.extend(held);
        undelivered.extend(lines.into_iter().map(|(_, line)| line));
    }
    MetaRepo::set(&transaction, LAST_ONLINE_KEY, &now.to_string())?;
    commit(transaction)?;
    if !card {
        return Ok(None);
    }
    Ok(Some(OutageReport {
        from,
        to: now,
        tracks,
        undelivered,
    }))
}

/// Move every open deadline inside a short gateway window by the window
/// length (MSW-270). The host gets no card: the window is a blip, and its
/// shift is the same as the recommended extension. Returns the tracks.
fn shift_short_window(
    conn: &Connection,
    event_id: &str,
    from: i64,
    now: i64,
    window: i64,
) -> Result<Vec<String>, EngineError> {
    let mut tracks = Vec::new();
    for assignment in AssignmentRepo::list_active(conn, event_id)? {
        let Some((due_at, claim_deadline_at)) = shifted_times(&assignment, from, now) else {
            continue;
        };
        AssignmentRepo::set_due_and_claim(
            conn,
            &assignment.id,
            due_at,
            assignment.extension_secs,
            claim_deadline_at,
            now,
        )?;
        tracks.push(assignment.track_code);
    }
    if !tracks.is_empty() {
        AuditRepo::insert(
            conn,
            event_id,
            now,
            "worker",
            "Deadlines shifted after a short outage",
            None,
            &serde_json::json!({
                "offlineFrom": from,
                "offlineTo": now,
                "shiftSecs": window,
                "tracks": tracks,
            })
            .to_string(),
        )?;
    }
    Ok(tracks)
}

/// A queued offer that its person never received gets a new claim window
/// (MSW-270): the window length when its deadline fell inside the outage,
/// else a full claim window from now. A row for an offer that is no longer
/// open is cancelled. Returns the number of re-offered offers.
fn reoffer_queued_offers(
    conn: &Connection,
    event_id: &str,
    from: i64,
    now: i64,
    window: i64,
) -> Result<usize, EngineError> {
    let mut reoffered = 0;
    for row in DeliveryRepo::pending_of_kind(conn, "offer", 10_000)? {
        if row.event_id != event_id {
            continue;
        }
        let Ok(PendingDelivery::Offer {
            user_id,
            assignment_id,
            track_code,
            claim_window_secs,
            ..
        }) = PendingDelivery::decode(&row.payload)
        else {
            continue;
        };
        let Some(assignment) = AssignmentRepo::get(conn, &assignment_id)? else {
            DeliveryRepo::cancel(conn, &row.id, now, "the offer no longer exists")?;
            continue;
        };
        if assignment.status != AssignmentStatus::Offered {
            DeliveryRepo::cancel(conn, &row.id, now, "the offer is no longer open")?;
            continue;
        }
        let deadline = held_deadline(&assignment).unwrap_or(0);
        let new_claim = if from < deadline && deadline <= now {
            deadline + window
        } else if deadline <= from {
            now + claim_window_secs
        } else {
            // Still open: the DM goes out at the next drain.
            deadline
        };
        if new_claim != deadline {
            let due_at = assignment.due_at.unwrap_or(deadline);
            let new_due = if deadline <= from {
                new_claim
            } else {
                due_at.max(new_claim)
            };
            AssignmentRepo::set_due_and_claim(
                conn,
                &assignment_id,
                new_due,
                assignment.extension_secs,
                new_claim,
                now,
            )?;
            reoffered += 1;
        }
        let updated = PendingDelivery::Offer {
            user_id,
            event_id: event_id.to_string(),
            assignment_id: assignment_id.clone(),
            track_code: track_code.clone(),
            due_at: new_claim,
            claim_window_secs,
        };
        DeliveryRepo::set_payload(conn, &row.id, &updated.encode()?, now)?;
        if new_claim != deadline {
            AuditRepo::insert(
                conn,
                event_id,
                now,
                "worker",
                "Offer re-offered after an outage",
                Some(&track_code),
                &serde_json::json!({
                    "assignmentId": assignment_id,
                    "claimDeadlineAt": new_claim,
                    "offlineFrom": from,
                    "offlineTo": now,
                })
                .to_string(),
            )?;
        }
    }
    Ok(reoffered)
}

/// The messages that never left the bot, one line per person (MSW-270).
fn undelivered_lines(
    conn: &Connection,
    event_id: &str,
) -> Result<Vec<(String, String)>, EngineError> {
    let names = ParticipantRepo::list_for_event(conn, event_id)?
        .into_iter()
        .map(|participant| (participant.user_id, participant.display_name))
        .collect::<HashMap<_, _>>();
    let mut by_user: BTreeMap<String, std::collections::BTreeSet<String>> = BTreeMap::new();
    for row in DeliveryRepo::pending(conn, 10_000)? {
        if row.event_id != event_id || row.kind == "host_alert" {
            continue;
        }
        let Some(user_id) = row.recipient_id else {
            continue;
        };
        let Ok(delivery) = PendingDelivery::decode(&row.payload) else {
            continue;
        };
        by_user
            .entry(user_id)
            .or_default()
            .insert(message_line(&delivery));
    }
    Ok(by_user
        .into_iter()
        .map(|(user_id, lines)| {
            let name = names
                .get(&user_id)
                .cloned()
                .unwrap_or_else(|| "A participant".to_string());
            let count = lines.len();
            let noun = if count == 1 { "message" } else { "messages" };
            let list = lines.into_iter().collect::<Vec<_>>().join(", ");
            (user_id, format!("{name}: {count} {noun}: {list}"))
        })
        .collect())
}

/// The short name of one pending message, for the welcome-back card.
fn message_line(delivery: &PendingDelivery) -> String {
    match delivery {
        PendingDelivery::Offer { track_code, .. } => format!("an offer for track {track_code}"),
        PendingDelivery::ClaimReminder { .. } => "a claim reminder".to_string(),
        PendingDelivery::Prompt { .. } | PendingDelivery::ActionPrompt { .. } => {
            "a deadline prompt".to_string()
        }
        PendingDelivery::File { track_code, .. } => format!("the file for track {track_code}"),
        PendingDelivery::Pack { .. } => "the starter pack".to_string(),
        PendingDelivery::TrackCard { .. } => "a track card".to_string(),
        PendingDelivery::ButtonDm { .. } => "a message with buttons".to_string(),
        _ => "a message".to_string(),
    }
}

/// The tracks whose deadlines an open welcome-back card holds.
pub fn outage_held_tracks(
    db: &Db,
    event_id: &str,
    decision_id: &str,
) -> Result<Vec<String>, EngineError> {
    let holds = outage_holds(db.conn(), event_id)?
        .into_iter()
        .filter(|(id, _, _)| id == decision_id)
        .collect::<Vec<_>>();
    Ok(AssignmentRepo::list_active(db.conn(), event_id)?
        .into_iter()
        .filter(|assignment| is_held(&holds, held_deadline(assignment)))
        .map(|assignment| assignment.track_code)
        .collect())
}

/// The host accepts the recommended extension on the welcome-back card: every
/// deadline held by the outage moves forward by the outage length. Each
/// affected participant gets one DM. Returns the number of moved deadlines.
pub fn extend_after_outage(db: &Db, decision_id: &str, now: i64) -> Result<usize, EngineError> {
    let transaction = begin(db)?;
    let decision = HostDecisionRepo::get(&transaction, decision_id)?
        .ok_or_else(|| EngineError::DecisionNotFound(decision_id.to_string()))?;
    if decision.kind != OUTAGE_DECISION {
        return Err(EngineError::WrongDecisionKind(decision.kind));
    }
    if decision.status != "open" {
        return Err(EngineError::DecisionNotOpen);
    }
    let hold = OutageHoldRepo::get(&transaction, decision_id)?
        .ok_or_else(|| EngineError::DecisionNotFound(decision_id.to_string()))?;
    let (from, to) = (hold.offline_from, hold.offline_to);
    let shift = to - from;
    let offline = format!("The bot was offline from <t:{from}:f> to <t:{to}:f>.");
    let mut tracks = Vec::new();
    let mut lines: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for assignment in AssignmentRepo::list_active(&transaction, &decision.event_id)? {
        let Some((new_due, new_claim)) = shifted_times(&assignment, from, to) else {
            continue;
        };
        let code = &assignment.track_code;
        let line = if assignment.status == AssignmentStatus::Offered {
            format!("Your offer for track {code} is still open. Claim before <t:{new_claim}:f>.")
        } else {
            format!(
                "Your edit deadline for track {code} moved to <t:{new_due}:f>. Send the file here before then."
            )
        };
        AssignmentRepo::set_due_and_claim(
            &transaction,
            &assignment.id,
            new_due,
            assignment.extension_secs,
            new_claim,
            now,
        )?;
        tracks.push(code.clone());
        lines
            .entry(assignment.participant_id.clone())
            .or_default()
            .push(line);
    }
    for (user_id, lines) in lines {
        enqueue_effect(
            &transaction,
            &decision.event_id,
            &Effect::Dm {
                user_id,
                content: format!("{offline} {}", lines.join(" ")),
            },
            now,
        )?;
    }
    HostDecisionRepo::close(
        &transaction,
        decision_id,
        "addressed",
        now,
        "Host extended by the outage length",
    )?;
    AuditRepo::insert(
        &transaction,
        &decision.event_id,
        now,
        "Host",
        "Deadlines extended after an outage",
        None,
        &serde_json::json!({
            "offlineFrom": from,
            "offlineTo": to,
            "shiftSecs": shift,
            "tracks": tracks,
        })
        .to_string(),
    )?;
    commit(transaction)?;
    Ok(tracks.len())
}

/// The note the bot posts after an outage. It cannot name the people the
/// offline bot never answered, so it names the window (D-054).
pub fn rejoin_note(from: i64, to: i64) -> String {
    format!(
        "The bot was offline from <t:{from}:f> to <t:{to}:f>. If you ran /swap join in that time, the command did not reach the bot. Run /swap join again now. Your tracks and deadlines are safe."
    )
}

/// Post the re-join note in the given channel. The host sends one note; the
/// bot cannot list the people it never answered.
pub fn send_outage_note(
    db: &Db,
    decision_id: &str,
    channel_id: &str,
    now: i64,
) -> Result<bool, EngineError> {
    let channel_id = channel_id.trim();
    if channel_id.is_empty() {
        return Ok(false);
    }
    let transaction = begin(db)?;
    let decision = HostDecisionRepo::get(&transaction, decision_id)?
        .ok_or_else(|| EngineError::DecisionNotFound(decision_id.to_string()))?;
    if decision.kind != OUTAGE_DECISION {
        return Err(EngineError::WrongDecisionKind(decision.kind));
    }
    if decision.status != "open" {
        return Err(EngineError::DecisionNotOpen);
    }
    let hold = OutageHoldRepo::get(&transaction, decision_id)?
        .ok_or_else(|| EngineError::DecisionNotFound(decision_id.to_string()))?;
    enqueue_effect(
        &transaction,
        &decision.event_id,
        &Effect::Channel {
            channel_id: channel_id.to_string(),
            content: rejoin_note(hold.offline_from, hold.offline_to),
        },
        now,
    )?;
    AuditRepo::insert(
        &transaction,
        &decision.event_id,
        now,
        "Host",
        "Re-join note sent after an outage",
        None,
        &serde_json::json!({ "offlineFrom": hold.offline_from, "offlineTo": hold.offline_to })
            .to_string(),
    )?;
    commit(transaction)?;
    Ok(true)
}

/// Post the join message to the announcement channel (MSW-240). The copy comes
/// from the UI catalog, so the host can edit it before the post and the engine
/// only sends what the host read. The outbox sends it once per event and text:
/// a host who posts the same text again changes nothing.
pub fn post_join_message(
    db: &Db,
    event_id: &str,
    channel_id: &str,
    content: &str,
    now: i64,
) -> Result<bool, EngineError> {
    let channel_id = channel_id.trim();
    let content = content.trim();
    if channel_id.is_empty() || content.is_empty() {
        return Ok(false);
    }
    let marker = format!(
        "join-message:{}:{}",
        event_id,
        sha256_hex(content.as_bytes())
    );
    let transaction = begin(db)?;
    if !MetaRepo::set_if_absent(&transaction, &marker, &now.to_string())? {
        return Ok(false);
    }
    enqueue_effect(
        &transaction,
        event_id,
        &Effect::Channel {
            channel_id: channel_id.to_string(),
            content: content.to_string(),
        },
        now,
    )?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Join message posted",
        None,
        &serde_json::json!({ "channelId": channel_id, "sha256": sha256_hex(content.as_bytes()) })
            .to_string(),
    )?;
    commit(transaction)?;
    Ok(true)
}

/// Run the deadline work of every active event: the async release wave,
/// offer expiry, overdue marks, and reminders. One failing event does not
/// stop the others. The tick returns the first error after every event ran,
/// so no error is lost (MSW-147).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnresolvedTurn {
    /// The domain round number. R1 is the seed round, so an exchange round
    /// index of 0 is Round 2.
    pub round: u32,
    pub track_code: String,
    pub participant_id: String,
    /// Why the turn still needs the host, in words.
    pub reason: &'static str,
}

/// Every planned turn in one exchange round index that has no resolution yet
/// (MSW-213). A turn is resolved by a submission, a skip (before or after the
/// claim), a revoked or superseded row (the holder left), or an explicit host
/// pass. An expired turn with no submission and no host pass is unresolved,
/// so the round must not report complete.
pub fn unresolved_turns(
    db: &Db,
    event_id: &str,
    round_index: u32,
) -> Result<Vec<UnresolvedTurn>, EngineError> {
    unresolved_turns_conn(db.conn(), event_id, round_index)
}

/// The unresolved turns of many exchange rounds, in one pass. `round_rows`
/// needs every round and must not reload the plan, the assignments, and the
/// passed slots for each round (MSW-261). The result is the same as one
/// `unresolved_turns` call per round index.
pub fn unresolved_turns_for_rounds(
    db: &Db,
    event_id: &str,
    round_indexes: &[u32],
) -> Result<std::collections::HashMap<u32, Vec<UnresolvedTurn>>, EngineError> {
    Ok(unresolved_turns_for_rounds_conn(db.conn(), event_id, round_indexes)?.unwrap_or_default())
}

pub(crate) fn unresolved_turns_conn(
    conn: &Connection,
    event_id: &str,
    round_index: u32,
) -> Result<Vec<UnresolvedTurn>, EngineError> {
    Ok(
        unresolved_turns_for_rounds_conn(conn, event_id, &[round_index])?
            .unwrap_or_default()
            .remove(&round_index)
            .unwrap_or_default(),
    )
}

/// `None` when the event has no plan: every round is then resolved.
fn unresolved_turns_for_rounds_conn(
    conn: &Connection,
    event_id: &str,
    round_indexes: &[u32],
) -> Result<Option<std::collections::HashMap<u32, Vec<UnresolvedTurn>>>, EngineError> {
    let Some(plan) = PlanRepo::latest(conn, event_id)? else {
        return Ok(None);
    };
    let planned = PlanRepo::list_assignments(conn, event_id, plan.version)?;
    let assignments = AssignmentRepo::list_for_event(conn, event_id)?;
    let passed = host_passed_slots(conn, event_id)?;
    let mut by_round = std::collections::HashMap::new();
    for &round_index in round_indexes {
        by_round.insert(
            round_index,
            unresolved_in_round(&planned, &assignments, &passed, round_index),
        );
    }
    Ok(Some(by_round))
}

fn unresolved_in_round(
    planned: &[PlanAssignmentRecord],
    assignments: &[AssignmentRecord],
    passed: &std::collections::HashSet<(u32, String)>,
    round_index: u32,
) -> Vec<UnresolvedTurn> {
    let mut unresolved = Vec::new();
    for row in planned.iter().filter(|row| row.round == round_index) {
        let rows: Vec<&AssignmentRecord> = assignments
            .iter()
            .filter(|assignment| {
                assignment.round == round_index && assignment.track_code == row.track_code
            })
            .collect();
        if rows
            .iter()
            .any(|assignment| assignment.status == AssignmentStatus::Submitted)
        {
            continue;
        }
        if passed.contains(&(round_index + 2, row.track_code.clone())) {
            continue;
        }
        let holder_rows: Vec<&&AssignmentRecord> = rows
            .iter()
            .filter(|assignment| assignment.participant_id == row.participant_id)
            .collect();
        let holder_latest = holder_rows
            .into_iter()
            .max_by_key(|assignment| (assignment.offered_at, assignment.created_at));
        match holder_latest.map(|assignment| assignment.status) {
            // The plan cell became a gap before the round opened (the person
            // left, or the seen ledger already had the pair).
            None => continue,
            Some(AssignmentStatus::SkippedBeforeClaim)
            | Some(AssignmentStatus::SkippedAfterClaim)
            | Some(AssignmentStatus::Revoked)
            | Some(AssignmentStatus::Superseded) => continue,
            Some(AssignmentStatus::Expired) => unresolved.push(UnresolvedTurn {
                round: round_index + 2,
                track_code: row.track_code.clone(),
                participant_id: row.participant_id.clone(),
                reason: "the offer expired",
            }),
            Some(_) => unresolved.push(UnresolvedTurn {
                round: round_index + 2,
                track_code: row.track_code.clone(),
                participant_id: row.participant_id.clone(),
                reason: "no final file",
            }),
        }
    }
    unresolved
}

/// Pass each unresolved turn in one round that no person can take, and refuse
/// the first turn that still has a candidate. The next round and the reveal
/// call it inside their transaction, so a stranded track stays empty without
/// a separate host confirmation (MSW-253).
pub(crate) fn pass_stranded_round(
    conn: &Connection,
    event_id: &str,
    round_index: u32,
    settings: &EventSettings,
    now: i64,
) -> Result<(), EngineError> {
    for turn in unresolved_turns_conn(conn, event_id, round_index)? {
        if crate::fill_in::no_fill_in_candidates(
            conn,
            event_id,
            &turn.track_code,
            round_index,
            settings,
            now,
        )? {
            crate::fill_in_chain::pass_in(
                conn,
                event_id,
                &turn.track_code,
                turn.round,
                now,
                &crate::cohost::Actor::Host,
            )?;
        } else {
            return Err(EngineError::TurnUnresolved {
                round: turn.round,
                track: turn.track_code,
            });
        }
    }
    Ok(())
}

/// The slots that the host explicitly passed unchanged, keyed by domain round
/// and track code. The audit entry is the durable record (MSW-213).
pub fn host_passed_slots(
    conn: &Connection,
    event_id: &str,
) -> Result<std::collections::HashSet<(u32, String)>, EngineError> {
    let mut passed = std::collections::HashSet::new();
    for entry in AuditRepo::list_for_event(conn, event_id)? {
        if entry.action != "Fill-in passed unchanged" {
            continue;
        }
        let detail: serde_json::Value =
            serde_json::from_str(&entry.detail_json).unwrap_or_default();
        let Some(round) = detail["round"].as_u64() else {
            continue;
        };
        let Some(track) = entry.subject else {
            continue;
        };
        passed.insert((round as u32, track));
    }
    Ok(passed)
}

/// What one pause or resume did. `shift_secs` is the pause length in seconds
/// on resume and 0 on pause. A no-op carries the reason (MSW-113).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PauseOutcome {
    pub state: EventState,
    pub changed: bool,
    pub reason: Option<String>,
    pub shift_secs: i64,
    pub moved_turns: usize,
}

pub const ALREADY_PAUSED: &str = "The event is already paused.";
pub const NOT_PAUSED: &str = "The event is not paused.";

fn pause_key(event_id: &str) -> String {
    format!("event-pause:{event_id}")
}

fn pause_release_key(event_id: &str) -> String {
    format!("event-pause-release:{event_id}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct PauseRecord {
    paused_at: i64,
    previous_state: EventState,
}

/// Pause the whole event (D-055, MSW-113). No offer, reminder, expiry, nudge,
/// or async wave runs while the event is paused. The state and the pause start
/// commit together, so a crash cannot pause half the event.
pub fn pause_event(db: &Db, event_id: &str, now: i64) -> Result<PauseOutcome, EngineError> {
    let outcome = pause_event_in(db, event_id, now)?;
    if outcome.changed {
        // One public line. No direct message goes out at a pause.
        status_post::refresh_quietly(db, event_id, None, now);
    }
    Ok(outcome)
}

fn pause_event_in(db: &Db, event_id: &str, now: i64) -> Result<PauseOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    if event.state == EventState::Paused {
        return Ok(PauseOutcome {
            state: EventState::Paused,
            changed: false,
            reason: Some(ALREADY_PAUSED.to_string()),
            shift_secs: 0,
            moved_turns: 0,
        });
    }
    if !matches!(event.state, EventState::Active | EventState::Signup) {
        return Err(EngineError::WrongEventState {
            action: "event pause",
            state: event.state,
            expected: "active or signup",
        });
    }
    let next = event.state.transition_to(EventState::Paused)?;
    let transaction = begin_transition(db, event_id)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if current.state == EventState::Paused {
        return Ok(PauseOutcome {
            state: EventState::Paused,
            changed: false,
            reason: Some(ALREADY_PAUSED.to_string()),
            shift_secs: 0,
            moved_turns: 0,
        });
    }
    let record = PauseRecord {
        paused_at: now,
        previous_state: current.state,
    };
    // A second writer that loses the key sees the other pause and stops.
    if !MetaRepo::set_if_absent(
        &transaction,
        &pause_key(event_id),
        &serde_json::to_string(&record)?,
    )? {
        return Ok(PauseOutcome {
            state: EventState::Paused,
            changed: false,
            reason: Some(ALREADY_PAUSED.to_string()),
            shift_secs: 0,
            moved_turns: 0,
        });
    }
    EventRepo::set_state(&transaction, event_id, next, now)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Event paused",
        None,
        &serde_json::json!({
            "pausedAt": now,
            "previousState": record.previous_state,
        })
        .to_string(),
    )?;
    commit(transaction)?;
    Ok(PauseOutcome {
        state: next,
        changed: true,
        reason: None,
        shift_secs: 0,
        moved_turns: 0,
    })
}

/// Resume the event (D-055, MSW-113). Every open deadline moves forward by
/// the pause length. The shift comes from the pause interval, never from
/// "now", so a late resume never shortens a deadline.
pub fn resume_event(db: &Db, event_id: &str, now: i64) -> Result<PauseOutcome, EngineError> {
    let outcome = resume_event_in(db, event_id, now)?;
    if outcome.changed {
        status_post::refresh_quietly(db, event_id, None, now);
    }
    Ok(outcome)
}

fn resume_event_in(db: &Db, event_id: &str, now: i64) -> Result<PauseOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    if event.state != EventState::Paused {
        return Ok(PauseOutcome {
            state: event.state,
            changed: false,
            reason: Some(NOT_PAUSED.to_string()),
            shift_secs: 0,
            moved_turns: 0,
        });
    }
    let transaction = begin_transition(db, event_id)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if current.state != EventState::Paused {
        return Ok(PauseOutcome {
            state: current.state,
            changed: false,
            reason: Some(NOT_PAUSED.to_string()),
            shift_secs: 0,
            moved_turns: 0,
        });
    }
    // A pause row from an older build has no start. Then the shift is zero,
    // and the event still resumes.
    let record: Option<PauseRecord> = MetaRepo::get(&transaction, &pause_key(event_id))?
        .map(|raw| serde_json::from_str(&raw))
        .transpose()?;
    let paused_at = record.map(|record| record.paused_at).unwrap_or(now);
    let previous = record
        .map(|record| record.previous_state)
        .unwrap_or(EventState::Active);
    let shift = (now - paused_at).max(0);
    let next = current.state.transition_to(previous)?;
    let rounds = RoundRepo::shift_open_deadline(&transaction, event_id, shift)?;
    let moved_turns = AssignmentRepo::shift_open_deadlines(&transaction, event_id, shift, now)?;
    shift_async_release(&transaction, event_id, paused_at, shift, now)?;
    // D-055: every holder gets one DM with the new deadline. The card is
    // refreshed by the host command; this message is the durable record.
    let mut told = std::collections::BTreeSet::new();
    for assignment in AssignmentRepo::list_for_event(&transaction, event_id)? {
        if !matches!(
            assignment.status,
            AssignmentStatus::Claimed | AssignmentStatus::Overdue
        ) || !told.insert(assignment.participant_id.clone())
        {
            continue;
        }
        if let Some(due) = assignment.due_at {
            enqueue_effect(
                &transaction,
                event_id,
                &Effect::Dm {
                    user_id: assignment.participant_id.clone(),
                    content: format!(
                        "The event resumed. Your deadline for track {} is <t:{due}:f>.",
                        assignment.track_code
                    ),
                },
                now,
            )?;
        }
    }
    MetaRepo::remove(&transaction, &pause_key(event_id))?;
    EventRepo::set_state(&transaction, event_id, next, now)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Event resumed",
        None,
        &serde_json::json!({
            "pausedAt": paused_at,
            "resumedAt": now,
            "durationSecs": shift,
            "movedRounds": rounds,
            "movedTurns": moved_turns,
        })
        .to_string(),
    )?;
    commit(transaction)?;
    Ok(PauseOutcome {
        state: next,
        changed: true,
        reason: None,
        shift_secs: shift,
        moved_turns,
    })
}

/// When the event paused, for the host banner (MSW-113). `None` when the
/// event is not paused or an older build wrote no pause start.
pub fn paused_since(db: &Db, event_id: &str) -> Result<Option<i64>, EngineError> {
    let record: Option<PauseRecord> = MetaRepo::get(db.conn(), &pause_key(event_id))?
        .map(|raw| serde_json::from_str(&raw))
        .transpose()?;
    Ok(record.map(|record| record.paused_at))
}

/// Move the pending async release wall time by the pause length. The wave
/// keeps its own day key, so it still sends once (MSW-113).
fn shift_async_release(
    conn: &Connection,
    event_id: &str,
    paused_at: i64,
    shift: i64,
    now: i64,
) -> Result<(), EngineError> {
    let event = EventRepo::get(conn, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    let settings = parse_settings(&event)?;
    if settings.mode != Mode::Async {
        return Ok(());
    }
    let key = pause_release_key(event_id);
    let existing: Option<PausedRelease> = MetaRepo::get(conn, &key)?
        .map(|raw| serde_json::from_str(&raw))
        .transpose()?;
    let moved = match existing {
        Some(mut release) => {
            release.at += shift;
            release
        }
        None => {
            let (wave, at, date) = release_at_or_after(&settings, paused_at);
            PausedRelease {
                wave,
                at: at + shift,
                date: date.format("%Y-%m-%d").to_string(),
            }
        }
    };
    let moved = PausedRelease {
        at: moved.at.max(now),
        ..moved
    };
    MetaRepo::set(conn, &key, &serde_json::to_string(&moved)?)?;
    Ok(())
}

pub fn tick_deadlines(db: &Db, now: i64) -> Result<DeadlineReport, EngineError> {
    let mut report = DeadlineReport::default();
    let mut first_error = None;
    for event in EventRepo::list_active(db.conn())? {
        let async_mode = parse_settings(&event).map(|settings| settings.mode == Mode::Async);
        let results = [
            match async_mode {
                Ok(true) => dispatch_async_release(db, &event.id, now).map(|_| ()),
                Ok(false) => Ok(()),
                Err(error) => Err(error),
            },
            tick_event(db, &event.id, now).map(|tick| report.add(tick)),
        ];
        for error in results.into_iter().filter_map(Result::err) {
            first_error.get_or_insert(error);
        }
        status_post::refresh_quietly(db, &event.id, None, now);
    }
    first_error.map_or(Ok(report), Err)
}

impl DeadlineReport {
    fn add(&mut self, other: Self) {
        self.overdue += other.overdue;
        self.reminders += other.reminders;
        self.decisions += other.decisions;
        self.expired_offers += other.expired_offers;
        self.missed_edits += other.missed_edits;
    }
}

/// The deadline work of one event in one write transaction. The state check
/// runs before BEGIN, so an event that is no longer active takes no write
/// lock; the check repeats under the lock.
fn tick_event(db: &Db, event_id: &str, now: i64) -> Result<DeadlineReport, EngineError> {
    if load_event(db, event_id)?.state != EventState::Active {
        return Ok(DeadlineReport::default());
    }
    let transaction = begin(db)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if current.state != EventState::Active {
        return Ok(DeadlineReport::default());
    }
    let settings = parse_settings(&current)?;
    let tick = EventTick {
        conn: &transaction,
        event_id,
        round_model: EventRepo::round_model(&transaction, event_id)?,
        participants: &ParticipantRepo::list_for_event(&transaction, event_id)?,
        // D-054: a deadline inside an outage waits for the host.
        holds: &outage_holds(&transaction, event_id)?,
        settings: &settings,
        now,
    };
    let mut report = DeadlineReport::default();
    let assignments = AssignmentRepo::list_active(&transaction, event_id)?;
    let classic_seeded = settings.mode == Mode::Classic && tick.round_model == 1;
    for assignment in &assignments {
        if assignment.status == AssignmentStatus::Offered {
            if classic_seeded || settings.mode == Mode::Async {
                tick.offer(assignment, &mut report)?;
            }
        } else {
            tick.due(assignment, &mut report)?;
        }
    }
    if classic_seeded {
        crate::fill_in_chain::resume_waiting(&transaction, event_id, now)?;
    }
    commit(transaction)?;
    Ok(report)
}

/// The inputs of one event tick, read inside its write transaction.
struct EventTick<'a> {
    conn: &'a Connection,
    event_id: &'a str,
    round_model: u32,
    participants: &'a [ParticipantRecord],
    holds: &'a [(String, i64, i64)],
    settings: &'a EventSettings,
    now: i64,
}

impl EventTick<'_> {
    /// Expire an open offer at its claim deadline, or send the async claim
    /// reminder.
    fn offer(
        &self,
        assignment: &AssignmentRecord,
        report: &mut DeadlineReport,
    ) -> Result<(), EngineError> {
        let Some(claim_deadline_at) = assignment.claim_deadline_at.or(assignment.due_at) else {
            return Ok(());
        };
        if is_held(self.holds, Some(claim_deadline_at)) {
            return Ok(());
        }
        let classic = self.settings.mode == Mode::Classic;
        if self.now >= claim_deadline_at {
            AssignmentRepo::update_status(
                self.conn,
                &assignment.id,
                AssignmentStatus::Expired,
                self.now,
            )?;
            move_track(
                self.conn,
                self.event_id,
                &assignment.track_code,
                TrackState::AwaitingHandoff,
            )?;
            let mut detail = serde_json::json!({
                "assignmentId": assignment.id,
                "trackCode": assignment.track_code,
                "participantId": assignment.participant_id,
            });
            if classic {
                detail["round"] = serde_json::json!(assignment.round + 2);
            }
            AuditRepo::insert(
                self.conn,
                self.event_id,
                self.now,
                "worker",
                "Offer expired",
                None,
                &detail.to_string(),
            )?;
            report.expired_offers += 1;
            apply_expiry_policy(self.conn, assignment, self.settings, self.now)?;
            if classic {
                crate::fill_in_chain::on_slot_stranded(self.conn, assignment, self.now)?;
            }
        } else if !classic
            && let Some(reminder_secs) = self.settings.claim_reminder_secs
            && claim_deadline_at - self.now <= reminder_secs
            && AssignmentRepo::mark_claim_reminder(self.conn, &assignment.id, self.now)?
        {
            enqueue_effect(
                self.conn,
                self.event_id,
                &Effect::ClaimReminder {
                    user_id: assignment.participant_id.clone(),
                    event_id: self.event_id.to_string(),
                    assignment_id: assignment.id.clone(),
                    content: format!(
                        "Track {} is still unclaimed. Press Claim to take it, or Skip to pass it on. The claim window ends at <t:{}:f>.",
                        assignment.track_code, claim_deadline_at
                    ),
                },
                self.now,
            )?;
            report.reminders += 1;
        }
        Ok(())
    }

    /// Resolve a claimed async turn whose edit deadline passed (MSW-280).
    /// Seen means seen: the pair is recorded, the turn becomes a claimed skip,
    /// and the track goes back to the queue for the next holder.
    fn miss_claimed(
        &self,
        assignment: &AssignmentRecord,
        report: &mut DeadlineReport,
    ) -> Result<(), EngineError> {
        SeenRepo::record(
            self.conn,
            self.event_id,
            &assignment.track_code,
            &assignment.participant_id,
            &assignment.id,
            "deadline_missed",
            self.now,
        )?;
        AssignmentRepo::update_status(
            self.conn,
            &assignment.id,
            AssignmentStatus::SkippedAfterClaim,
            self.now,
        )?;
        move_track(
            self.conn,
            self.event_id,
            &assignment.track_code,
            TrackState::AwaitingHandoff,
        )?;
        AuditRepo::insert(
            self.conn,
            self.event_id,
            self.now,
            "worker",
            "Claimed deadline missed",
            None,
            &serde_json::json!({
                "assignmentId": assignment.id,
                "trackCode": assignment.track_code,
                "participantId": assignment.participant_id,
            })
            .to_string(),
        )?;
        enqueue_effect(
            self.conn,
            self.event_id,
            &Effect::Dm {
                user_id: assignment.participant_id.clone(),
                content: format!(
                    "The edit deadline for track {} has passed, so your turn is over. You do not need to send a file for it. The host decides who takes the track next.",
                    assignment.track_code
                ),
            },
            self.now,
        )?;
        enqueue_effect(
            self.conn,
            self.event_id,
            &Effect::HostAlert {
                key: assignment.id.clone(),
                content: format!(
                    "The edit deadline passed for track {}. The pair counts as seen and the track waits for the person who edits it next.",
                    assignment.track_code
                ),
            },
            self.now,
        )?;
        report.missed_edits += 1;
        Ok(())
    }

    /// Mark a claimed track overdue at its edit deadline, or send the
    /// progress reminder.
    fn due(
        &self,
        assignment: &AssignmentRecord,
        report: &mut DeadlineReport,
    ) -> Result<(), EngineError> {
        let Some(due_at) = assignment.due_at else {
            return Ok(());
        };
        if is_held(self.holds, Some(due_at)) {
            return Ok(());
        }
        DeadlineRepo::ensure(self.conn, &assignment.id)?;
        let extensions_left = DeadlineRepo::get(self.conn, &assignment.id)?
            .map(|deadline| MAX_EXTENSIONS - deadline.extension_count)
            .unwrap_or(MAX_EXTENSIONS);
        let claimed_at = if self.round_model == 1 && self.settings.mode == Mode::Classic {
            assignment.offered_at
        } else {
            assignment.claimed_at.unwrap_or(assignment.offered_at)
        };
        if self.now >= due_at {
            // MSW-280: an async claimed miss ends the turn at the deadline.
            // The pair counts as seen and the track returns to the pool. The
            // host hears about it, but no open decision holds the track.
            if self.settings.mode == Mode::Async && assignment.status == AssignmentStatus::Claimed {
                self.miss_claimed(assignment, report)?;
                return Ok(());
            }
            // An overdue turn stays open. When the host extends it, the moved
            // deadline can pass again and the turn needs a fresh decision
            // (MSW-212). A closed decision never means a resolved turn.
            if matches!(
                assignment.status,
                AssignmentStatus::Claimed | AssignmentStatus::Overdue
            ) {
                if assignment.status == AssignmentStatus::Claimed {
                    AssignmentRepo::update_status(
                        self.conn,
                        &assignment.id,
                        AssignmentStatus::Overdue,
                        self.now,
                    )?;
                    report.overdue += 1;
                }
                if HostDecisionRepo::open_for_assignment(self.conn, &assignment.id, "overdue")?
                    .is_none()
                {
                    let decision_id = format!("{}:overdue:{}", assignment.id, self.now);
                    HostDecisionRepo::insert(
                        self.conn,
                        &HostDecisionRecord {
                            id: decision_id.clone(),
                            event_id: self.event_id.to_string(),
                            assignment_id: Some(assignment.id.clone()),
                            kind: "overdue".to_string(),
                            status: "open".to_string(),
                            requested_hours: None,
                            created_at: self.now,
                            decided_at: None,
                            reason: None,
                        },
                    )?;
                    AuditRepo::insert(
                        self.conn,
                        self.event_id,
                        self.now,
                        "worker",
                        "Deadline passed",
                        None,
                        &serde_json::json!({ "assignmentId": assignment.id }).to_string(),
                    )?;
                    enqueue_effect(
                        self.conn,
                        self.event_id,
                        &Effect::HostAlert {
                            key: assignment.id.clone(),
                            content: "A track deadline needs a host decision.".to_string(),
                        },
                        self.now,
                    )?;
                    crate::cohost_card::open_cards(
                        self.conn,
                        self.event_id,
                        &decision_id,
                        &crate::cohost_card::CardDecision::MissedTurn {
                            decision_id: decision_id.clone(),
                            assignment_id: assignment.id.clone(),
                            track_code: assignment.track_code.clone(),
                        },
                        self.now,
                    )?;
                    report.decisions += 1;
                }
            }
            if DeadlineRepo::mark_reminder(self.conn, &assignment.id, "deadline_reminded")? {
                let content = if extensions_left > 0 {
                    format!(
                        "The edit deadline for track {} has passed. Send your file here to finish, or press Extend for more time.",
                        assignment.track_code
                    )
                } else {
                    crate::copy::no_more_extensions(&assignment.track_code, due_at, self.now)
                };
                let action = (extensions_left > 0).then(|| PromptAction::Extend {
                    assignment_id: assignment.id.clone(),
                    due_at,
                });
                enqueue_effect(
                    self.conn,
                    self.event_id,
                    &Effect::Prompt {
                        user_id: assignment.participant_id.clone(),
                        event_id: self.event_id.to_string(),
                        content,
                        action,
                    },
                    self.now,
                )?;
                report.reminders += 1;
            }
            return Ok(());
        }
        let total = due_at - claimed_at;
        if total <= 0 || self.now < claimed_at {
            return Ok(());
        }
        let percent = ((self.now - claimed_at) * 100) / total;
        let quiet = participant_timezone(self.participants, &assignment.participant_id)
            .is_some_and(|tz| {
                quiet_hours(
                    self.now,
                    tz,
                    self.settings.quiet_hours_start,
                    self.settings.quiet_hours_end,
                )
            });
        if quiet {
            // A due step waits for the quiet hours to end. Remember that the
            // wait, not a slow tick, delayed the reminder (MSW-251).
            let deadline = DeadlineRepo::get(self.conn, &assignment.id)?;
            let waiting = [
                (50_i64, deadline.as_ref().is_some_and(|row| row.reminded_50)),
                (80, deadline.as_ref().is_some_and(|row| row.reminded_80)),
                (95, deadline.as_ref().is_some_and(|row| row.reminded_95)),
            ]
            .into_iter()
            .any(|(step, reminded)| percent >= step && !reminded);
            if waiting {
                DeadlineRepo::mark_deferred(self.conn, &assignment.id)?;
            }
            return Ok(());
        }
        let deferred = DeadlineRepo::get(self.conn, &assignment.id)?
            .is_some_and(|deadline| deadline.reminder_deferred);
        let mut pending = Vec::new();
        for (step, column) in [
            (50_i64, "reminded_50"),
            (80, "reminded_80"),
            (95, "reminded_95"),
        ] {
            if percent >= step {
                pending.push((step, column));
            }
        }
        // A tick can find more than one step due: quiet hours, a restart, or
        // a slow clock. A phone gets the latest step once, not a burst of
        // stale ones (MSW-251).
        if pending.len() > 1
            && let Some(latest) = pending.last().copied()
        {
            for (step, column) in &pending {
                if *step != latest.0 {
                    DeadlineRepo::mark_reminder(self.conn, &assignment.id, column)?;
                }
            }
            pending = vec![latest];
        }
        let defer_note = if deferred {
            "Your quiet hours deferred this reminder. "
        } else {
            ""
        };
        for (step, column) in &pending {
            if !DeadlineRepo::mark_reminder(self.conn, &assignment.id, column)? {
                continue;
            }
            // The hour buttons disappear when the budget is used up. The
            // reminder that would offer them says why, once, and keeps no
            // action. A stale press is still refused by the engine.
            let (content, action) = if extensions_left > 0 {
                (
                    format!(
                        "{defer_note}Track {}: {step}% of your time is gone. Send your file here before <t:{due_at}:f>.",
                        assignment.track_code
                    ),
                    Some(PromptAction::Extend {
                        assignment_id: assignment.id.clone(),
                        due_at,
                    }),
                )
            } else {
                // Say it once: mark the later ladder steps so the sentence
                // does not arrive again at 80% and 95%.
                DeadlineRepo::mark_reminder(self.conn, &assignment.id, "reminded_80")?;
                DeadlineRepo::mark_reminder(self.conn, &assignment.id, "reminded_95")?;
                (
                    format!(
                        "{defer_note}{}",
                        crate::copy::no_more_extensions(&assignment.track_code, due_at, self.now)
                    ),
                    None,
                )
            };
            enqueue_effect(
                self.conn,
                self.event_id,
                &Effect::Prompt {
                    user_id: assignment.participant_id.clone(),
                    event_id: self.event_id.to_string(),
                    content,
                    action,
                },
                self.now,
            )?;
            report.reminders += 1;
        }
        if deferred {
            DeadlineRepo::clear_deferred(self.conn, &assignment.id)?;
        }
        Ok(())
    }
}

pub(crate) fn participant_timezone(
    participants: &[ParticipantRecord],
    user_id: &str,
) -> Option<Tz> {
    participants
        .iter()
        .find(|participant| participant.user_id == user_id)
        .and_then(|participant| participant.timezone.parse().ok())
}

pub(crate) fn human_duration(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let hours = seconds / 3_600;
    let minutes = (seconds % 3_600) / 60;
    match (hours, minutes) {
        (0, 0) => "less than a minute".to_string(),
        (0, 1) => "1 minute".to_string(),
        (0, minutes) => format!("{minutes} minutes"),
        (1, 0) => "1 hour".to_string(),
        (hours, 0) => format!("{hours} hours"),
        (1, 1) => "1 hour and 1 minute".to_string(),
        (1, minutes) => format!("1 hour and {minutes} minutes"),
        (hours, 1) => format!("{hours} hours and 1 minute"),
        (hours, minutes) => format!("{hours} hours and {minutes} minutes"),
    }
}

pub(crate) fn quiet_hours(now: i64, timezone: Tz, start: u8, end: u8) -> bool {
    if start == end {
        return false;
    }
    Utc.timestamp_opt(now, 0)
        .single()
        .map(|time| u8::try_from(time.with_timezone(&timezone).hour()).unwrap_or(0))
        .is_some_and(|hour| {
            if start < end {
                (start..end).contains(&hour)
            } else {
                hour >= start || hour < end
            }
        })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ParticipantTurn {
    pub round_no: u32,
    pub track_code: String,
    pub status: AssignmentStatus,
    pub due_at: Option<i64>,
}

/// A plan cell that the person will edit in a later round. It carries no
/// status, because the round has not opened; it names the track and the round
/// so the participant can see the future schedule (anonymity: their own cells
/// only).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlannedTurn {
    pub round_no: u32,
    pub track_code: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
/// One cell of the open schedule: who edits which track code in which round.
/// It never carries a seed owner, a title, or a comment (invariant 3, D-045).
pub struct ParticipantCell {
    pub round_no: u32,
    pub track_code: String,
    pub participant_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ParticipantScheduleView {
    pub open: bool,
    pub own: Vec<ParticipantTurn>,
    /// The caller's plan cells in rounds that have no assignment row yet.
    pub future: Vec<PlannedTurn>,
    pub full: Option<Vec<ParticipantCell>>,
    pub seen: usize,
    pub edited: usize,
    pub days_remaining: i64,
    pub current_offer: Option<ParticipantTurn>,
    /// MSW-299: the answer to "what now". A paused or cooling person reads the
    /// state and the way back from `/swap status`.
    pub readiness: Readiness,
    pub cooldown_until: Option<i64>,
    pub strikes: u32,
}

/// The participant schedule surface. With the default visibility it returns
/// only the caller's turns. With the open schedule it also returns who edits
/// which track code in each round, and nothing more before the reveal.
///
/// The return type is the anonymity boundary (MSW-105): a participant value
/// can hold only participant-safe data, and the view is minted through
/// [`swap_core::anonymity::Participant`].
pub fn participant_schedule(
    db: &Db,
    event_id: &str,
    user_id: &str,
    now: i64,
) -> Result<swap_core::anonymity::Participant<ParticipantScheduleView>, EngineError> {
    let event = load_event(db, event_id)?;
    let member = ParticipantRepo::get(db.conn(), event_id, user_id)?
        .ok_or_else(|| EngineError::ParticipantNotFound(user_id.to_string()))?;
    let settings = parse_settings(&event)?;
    let assignments = AssignmentRepo::list_for_event(db.conn(), event_id)?;
    let own = assignments
        .iter()
        // A hole is not a turn for the absent person (D-052). The person never
        // received the track, so their own record does not show it.
        .filter(|assignment| {
            assignment.participant_id == user_id && !is_hole_row(event_id, assignment)
        })
        .map(|assignment| ParticipantTurn {
            round_no: assignment.round + 2,
            track_code: assignment.track_code.clone(),
            status: assignment.status,
            due_at: assignment.due_at,
        })
        .collect();
    // The plan already knows the caller's later cells. Show them, so a person
    // who asks for the schedule sees the future as well as the past. Only the
    // caller's own cells leave the anonymity boundary.
    let future = match PlanRepo::latest(db.conn(), event_id)? {
        Some(plan) => {
            let mut future: Vec<PlannedTurn> =
                PlanRepo::list_assignments(db.conn(), event_id, plan.version)?
                    .into_iter()
                    .filter(|cell| cell.participant_id == user_id)
                    .filter(|cell| {
                        !assignments.iter().any(|assignment| {
                            assignment.participant_id == user_id && assignment.round == cell.round
                        })
                    })
                    .map(|cell| PlannedTurn {
                        round_no: cell.round + 2,
                        track_code: cell.track_code,
                    })
                    .collect();
            future.sort_by_key(|turn| turn.round_no);
            future
        }
        None => Vec::new(),
    };
    let open = settings.schedule_visibility.as_deref() == Some("Open");
    let full = if open {
        // Signup has no plan yet. The status command is the only screen a
        // participant can ask, so a missing plan says nothing and must not
        // fail the answer (MSW-299).
        match PlanRepo::latest(db.conn(), event_id)? {
            Some(plan) => {
                let participants = ParticipantRepo::list_for_event(db.conn(), event_id)?;
                // D-110: a hidden credit keeps the name out of every
                // participant-facing list, including the open schedule.
                let hidden = swap_db::HiddenCreditRepo::list_for_event(db.conn(), event_id)?;
                let name_for = |id: &str| {
                    if hidden.iter().any(|hidden| hidden == id) {
                        return crate::blocks::HIDDEN_CREDIT_NAME.to_string();
                    }
                    participants
                        .iter()
                        .find(|participant| participant.user_id == id)
                        .map(|participant| participant.display_name.clone())
                        .unwrap_or_else(|| id.to_string())
                };
                let cells = PlanRepo::list_assignments(db.conn(), event_id, plan.version)?
                    .into_iter()
                    .map(|assignment| ParticipantCell {
                        round_no: assignment.round + 2,
                        participant_name: name_for(&assignment.participant_id),
                        track_code: assignment.track_code,
                    })
                    .collect::<Vec<_>>();
                Some(cells)
            }
            None => None,
        }
    } else {
        None
    };
    let seen = SeenRepo::list_for_event(db.conn(), event_id)?
        .into_iter()
        .filter(|pair| pair.participant_id == user_id)
        .count();
    let edited = assignments
        .iter()
        .filter(|assignment| {
            assignment.participant_id == user_id && assignment.status == AssignmentStatus::Submitted
        })
        .count();
    let current_offer = assignments
        .iter()
        .find(|assignment| {
            assignment.participant_id == user_id && assignment.status == AssignmentStatus::Offered
        })
        .map(|assignment| ParticipantTurn {
            round_no: assignment.round + 2,
            track_code: assignment.track_code.clone(),
            status: assignment.status,
            due_at: assignment.due_at,
        });
    let days_remaining = EventRepo::reveal_at(db.conn(), event_id)?
        .map(|at| (at - now).max(0) / 86_400)
        .unwrap_or(0);
    let expiry = ExpiryStateRepo::get(db.conn(), event_id, user_id)?;
    Ok(swap_core::anonymity::Participant::of(
        ParticipantScheduleView {
            open,
            own,
            future,
            full,
            seen,
            edited,
            days_remaining,
            current_offer,
            readiness: member.readiness,
            // A cooldown that has passed is not a wait any more.
            cooldown_until: expiry
                .as_ref()
                .and_then(|state| state.cooldown_until)
                .filter(|until| *until > now),
            strikes: expiry.map(|state| state.strikes).unwrap_or(0),
        },
    ))
}

pub fn event_status(db: &Db, event_id: &str) -> Result<EventStatus, EngineError> {
    let event = load_event(db, event_id)?;
    let classic = parse_settings(&event)?.mode == Mode::Classic;
    let plan = PlanRepo::latest(db.conn(), event_id)?;
    let assignments = AssignmentRepo::list_for_event(db.conn(), event_id)?;
    let seed_round = RoundRepo::get(db.conn(), event_id, 1)?;
    let rounds = plan.as_ref().map(|plan| plan.rounds).unwrap_or(0);
    Ok(EventStatus {
        event_id: event.id,
        state: event.state,
        rounds,
        total_rounds: if rounds > 0 { rounds + 1 } else { 0 },
        seed_round_open: seed_round
            .as_ref()
            .is_some_and(|round| round.status == RoundStatus::Open),
        committed: plan.is_some(),
        active_assignments: assignments
            .iter()
            .filter(|assignment| {
                matches!(
                    assignment.status,
                    AssignmentStatus::Offered
                        | AssignmentStatus::Claimed
                        | AssignmentStatus::Overdue
                )
            })
            .count(),
        submitted_assignments: assignments
            .iter()
            .filter(|assignment| assignment.status == AssignmentStatus::Submitted)
            .count(),
        waiting_fill_ins: if classic {
            crate::fill_in::waiting_fill_ins(db.conn(), event_id)?
        } else {
            Vec::new()
        },
    })
}

/// Begin the transaction for an event state transition. The database runs its
/// transition hook first (the pre-transition backup); a hook error refuses the
/// transition before anything changes.
pub(crate) fn begin_transition<'a>(
    db: &'a Db,
    event_id: &str,
) -> Result<Transaction<'a>, EngineError> {
    db.before_transition(event_id)?;
    begin(db)
}

pub(crate) fn begin(db: &Db) -> Result<Transaction<'_>, EngineError> {
    Ok(
        Transaction::new_unchecked(db.conn(), TransactionBehavior::Immediate)
            .map_err(DbError::from)?,
    )
}

/// Re-check the role inside the write transaction (MSW-117). A revoke that
/// lands while a card is on screen wins over the button press.
pub(crate) fn require_actor(
    conn: &Connection,
    event_id: &str,
    actor: &crate::cohost::Actor,
    now: i64,
) -> Result<(), EngineError> {
    if let crate::cohost::Actor::CoHost(user_id) = actor
        && !CoHostRepo::is_active(conn, event_id, user_id, now)?
    {
        return Err(EngineError::CoHostRevoked);
    }
    Ok(())
}

/// Add the actor and role to an audit detail object. A host row keeps its
/// existing shape; only a co-host row adds the role and the user.
pub(crate) fn with_actor(mut detail: serde_json::Value, actor: &crate::cohost::Actor) -> String {
    if let crate::cohost::Actor::CoHost(_) = actor
        && let (Some(object), Some(extra)) =
            (detail.as_object_mut(), actor.audit_fields().as_object())
    {
        for (key, value) in extra.clone() {
            object.insert(key, value);
        }
    }
    detail.to_string()
}

pub(crate) fn commit(transaction: Transaction<'_>) -> Result<(), EngineError> {
    transaction.commit().map_err(DbError::from)?;
    Ok(())
}

pub(crate) fn load_event(db: &Db, event_id: &str) -> Result<EventRecord, EngineError> {
    EventRepo::get(db.conn(), event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))
}

/// Refuse a file that is not in the one track format before any other check,
/// so the participant gets a message that names the format (D-087). A file
/// with no extension keeps the file policy's own refusal.
fn require_track_format(settings: &EventSettings, filename: &str) -> Result<(), EngineError> {
    let Some(required) = &settings.track_format else {
        return Ok(());
    };
    let submitted = std::path::Path::new(filename)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if submitted.is_empty() || &submitted == required {
        return Ok(());
    }
    Err(EngineError::WrongTrackFormat {
        required: required.clone(),
        submitted,
    })
}

pub(crate) fn parse_settings(event: &EventRecord) -> Result<EventSettings, EngineError> {
    Ok(serde_json::from_str::<EventSettings>(&event.settings_json)?.normalized())
}

fn require_state(
    event: &EventRecord,
    expected: EventState,
    action: &'static str,
    expected_label: &'static str,
) -> Result<(), EngineError> {
    if event.state == expected {
        Ok(())
    } else {
        Err(EngineError::WrongEventState {
            action,
            state: event.state,
            expected: expected_label,
        })
    }
}

fn require_seed_state(event: &EventRecord, action: &'static str) -> Result<(), EngineError> {
    if matches!(event.state, EventState::Draft | EventState::Signup) {
        Ok(())
    } else {
        Err(EngineError::WrongEventState {
            action,
            state: event.state,
            expected: "draft or signup",
        })
    }
}

fn open_event_in(
    conn: &Connection,
    event_id: &str,
    action: &'static str,
) -> Result<EventRecord, EngineError> {
    let event = EventRepo::get(conn, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if !matches!(event.state, EventState::Active | EventState::Paused) {
        return Err(EngineError::WrongEventState {
            action,
            state: event.state,
            expected: "active or paused",
        });
    }
    Ok(event)
}

pub(crate) fn require_open_event(
    event: &EventRecord,
    action: &'static str,
) -> Result<(), EngineError> {
    match event.state {
        EventState::Active | EventState::Paused => Ok(()),
        state => Err(EngineError::WrongEventState {
            action,
            state,
            expected: "active or paused",
        }),
    }
}

fn seed_from_secret(secret_hex: Option<&str>, version: u32) -> u64 {
    let secret = secret_hex.unwrap_or("legacy");
    let digest = swap_files::sha256_hex(format!("msw-plan-seed-v2:{secret}:{version}").as_bytes());
    u64::from_str_radix(&digest[..16], 16).unwrap_or(0)
}

/// "1 claim", "2 claims".
fn plural(count: u32, noun: &str) -> String {
    if count == 1 {
        format!("1 {noun}")
    } else {
        format!("{count} {noun}s")
    }
}

/// A new track code that no track and no pending late seed uses.
fn unique_track_code(
    tracks: &[TrackRecord],
    pending: &[String],
    seed: u64,
    secret_hex: Option<&str>,
) -> String {
    let mut salt = 0u32;
    loop {
        let candidate = match secret_hex {
            Some(secret) => track_code_from_secret(secret, salt),
            None => track_code(seed, salt),
        };
        if !tracks.iter().any(|track| track.code == candidate) && !pending.contains(&candidate) {
            return candidate;
        }
        salt = salt.wrapping_add(1);
    }
}

struct StoredVersion<'a> {
    delivery: &'a StoredBlob,
    original: &'a StoredBlob,
    prepared: &'a PreparedBytes,
}

/// The guard of one sender: every name that the app knows for the person
/// (D-108). The stored display name comes first; `more` holds the names that
/// the message gave.
fn sender_guard(
    conn: &Connection,
    event_id: &str,
    user_id: &str,
    more: &[&str],
) -> Result<NameGuard, EngineError> {
    let stored =
        ParticipantRepo::get(conn, event_id, user_id)?.map(|participant| participant.display_name);
    Ok(NameGuard::for_sender(
        stored.as_deref().into_iter().chain(more.iter().copied()),
    ))
}

/// Store what the preparer measured of the delivered bytes (D-102). The row
/// is a cache of a measurement, keyed by the content hash, so it needs no
/// transaction with the file row: a file with no row reads "not measured",
/// and a row with no file is never read.
fn store_facts(
    db: &Db,
    event_id: &str,
    delivery: &StoredBlob,
    prepared: &crate::prepare::PreparedBytes,
    now: i64,
) -> Result<(), EngineError> {
    let Some(facts) = &prepared.facts else {
        return Ok(());
    };
    VersionFactsRepo::insert(
        db.conn(),
        &VersionFactsRecord {
            event_id: event_id.to_string(),
            sha256: delivery.sha256.clone(),
            duration_ms: facts.duration_ms,
            size: facts.size,
            patterns: facts.patterns,
            orders: facts.orders,
            channels: facts.channels,
            instruments: facts.instruments,
            samples: facts.samples,
            samples_json: facts
                .sample_list
                .as_ref()
                .and_then(|samples| serde_json::to_string(samples).ok()),
            instruments_json: facts
                .instrument_names
                .as_ref()
                .and_then(|names| serde_json::to_string(names).ok()),
            created_at: now,
        },
    )?;
    Ok(())
}

fn file_record(
    event_id: &str,
    track_code: &str,
    version: u32,
    holder_id: &str,
    validated: &ValidatedFile,
    stored: StoredVersion<'_>,
    now: i64,
) -> FileRecord {
    FileRecord {
        id: format!("{event_id}:{track_code}:{version}"),
        event_id: event_id.to_string(),
        track_code: track_code.to_string(),
        version,
        holder_id: holder_id.to_string(),
        sha256: stored.delivery.sha256.clone(),
        size: stored.delivery.size,
        extension: validated.extension.clone(),
        storage_path: stored.delivery.relative_path.clone(),
        original_sha256: Some(stored.original.sha256.clone()),
        original_storage_path: Some(stored.original.relative_path.clone()),
        audio_verified: stored.prepared.audio_verified,
        scrub_summary_json: stored.prepared.scrub_summary_json.clone(),
        created_at: now,
        source: "participant".to_string(),
        basis_version: None,
        extra_material: false,
    }
}

/// The current basis of a track: the highest version that is not quarantined
/// (MSW-127). A quarantined version never reaches the next holder.
fn latest_file(db: &Db, event_id: &str, track_code: &str) -> Result<FileRecord, EngineError> {
    FileRepo::list_live_for_track(db.conn(), event_id, track_code)?
        .pop()
        .ok_or_else(|| EngineError::NoFile(track_code.to_string()))
}

/// Insert one offer. Every offer path uses this guard: a seen pair or an own
/// track is refused with a typed error before the database sees the row.
/// D-058: both checks read the whole group of the person, so a linked account
/// can never receive a track that the other account has seen or seeded.
pub(crate) fn insert_offer(conn: &Connection, offer: &AssignmentRecord) -> Result<(), EngineError> {
    if crate::links::has_seen(
        conn,
        &offer.event_id,
        &offer.track_code,
        &offer.participant_id,
    )? {
        return Err(EngineError::SeenPairOffer {
            track: offer.track_code.clone(),
            participant: offer.participant_id.clone(),
        });
    }
    if crate::links::owns_track(
        conn,
        &offer.event_id,
        &offer.track_code,
        &offer.participant_id,
    )? {
        return Err(EngineError::OwnTrackOffer {
            track: offer.track_code.clone(),
            participant: offer.participant_id.clone(),
        });
    }
    // D-110: a blocked person never gets a track. The ban removes the person,
    // so this guard only meets a hand edit or a bug.
    if crate::blocks::is_blocked(conn, &offer.event_id, &offer.participant_id)? {
        return Err(EngineError::Blocked);
    }
    AssignmentRepo::insert(conn, offer)?;
    Ok(())
}

pub(crate) fn move_track(
    connection: &Connection,
    event_id: &str,
    track_code: &str,
    target: TrackState,
) -> Result<(), EngineError> {
    for _ in 0..4 {
        let track = TrackRepo::get(connection, event_id, track_code)?
            .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
        if track.state == target {
            return Ok(());
        }
        let next = if track.state.can_transition_to(target) {
            target
        } else if track.state.can_transition_to(TrackState::AwaitingHandoff) {
            TrackState::AwaitingHandoff
        } else {
            return Err(EngineError::TrackPath(track_code.to_string()));
        };
        TrackRepo::set_state(connection, event_id, track_code, next)?;
    }
    Ok(())
}

fn is_safe_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value.chars().all(|character| {
            character.is_ascii_alphanumeric() || character == '-' || character == '_'
        })
}

#[cfg(test)]
mod reveal_tests {
    use super::*;

    #[test]
    fn a_reveal_dm_names_the_titles_and_the_seed_owner() {
        let track = TrackCredits {
            track_code: "S7F3A".to_string(),
            title: Some("Midnight Draft".to_string()),
            seed_owner: "u1".to_string(),
            seed_owner_name: "Seed".to_string(),
            entries: vec![CreditEntry {
                round: 0,
                participant_id: "u2".to_string(),
                display_name: "Editor".to_string(),
                status: AssignmentStatus::Submitted,
                fill_in: false,
            }],
            comments: Vec::new(),
            bside_holders: Vec::new(),
        };
        let content = reveal_dm_content(
            "Reveal",
            "channel-1",
            std::slice::from_ref(&track),
            "u2",
            None,
        );
        assert!(content.contains("**Midnight Draft**"), "{content}");
        assert!(content.contains("started by Seed"), "{content}");
        assert!(!content.contains("you edited this track"), "{content}");
        assert!(
            content.contains("Every track, every title, and all credits are in <#channel-1>."),
            "{content}"
        );
    }

    #[test]
    fn an_untitled_reveal_dm_promises_no_title_and_keeps_the_code() {
        let track = TrackCredits {
            track_code: "S7F3A".to_string(),
            title: None,
            seed_owner: "u1".to_string(),
            seed_owner_name: "Seed".to_string(),
            entries: vec![CreditEntry {
                round: 0,
                participant_id: "u2".to_string(),
                display_name: "Editor".to_string(),
                status: AssignmentStatus::Submitted,
                fill_in: false,
            }],
            comments: Vec::new(),
            bside_holders: Vec::new(),
        };
        let content = reveal_dm_content("Reveal", "channel-1", &[track], "u2", None);
        assert!(content.contains("Track S7F3A"), "{content}");
        assert!(!content.contains("every title"), "{content}");
        assert!(
            content.contains("Every track and all credits are in <#channel-1>."),
            "{content}"
        );
    }

    #[test]
    fn a_reveal_dm_respects_the_discord_limit() {
        let tracks = (0..20)
            .map(|index| TrackCredits {
                track_code: format!("SAAAA{index}"),
                title: Some("T".repeat(80)),
                seed_owner: "u1".to_string(),
                seed_owner_name: "Seed".to_string(),
                entries: vec![CreditEntry {
                    round: index as u32,
                    participant_id: "u2".to_string(),
                    display_name: "Editor".to_string(),
                    status: AssignmentStatus::Submitted,
                    fill_in: false,
                }],
                comments: Vec::new(),
                bside_holders: Vec::new(),
            })
            .collect::<Vec<_>>();
        let content = reveal_dm_content("Reveal", "channel-1", &tracks, "u2", None);
        assert!(content.chars().count() <= 1_900);
        assert!(content.contains("the rest are in the reveal channel."));
        assert!(content.contains("<#channel-1>"));
    }

    #[test]
    fn reveal_messages_respect_the_discord_limit() {
        let track = TrackCredits {
            track_code: "SAAAA".to_string(),
            title: Some("A title".to_string()),
            seed_owner: "u1".to_string(),
            seed_owner_name: "Seed".to_string(),
            entries: vec![CreditEntry {
                round: 0,
                participant_id: "u2".to_string(),
                display_name: "x".repeat(3_000),
                status: AssignmentStatus::Submitted,
                fill_in: false,
            }],
            comments: Vec::new(),
            bside_holders: Vec::new(),
        };
        let messages = reveal_messages(
            "Long reveal",
            &[track],
            SkipVisibility::default(),
            Mode::Classic,
            None,
        );
        assert!(messages.len() > 1);
        assert!(
            messages
                .iter()
                .all(|message| message.chars().count() <= 1_900)
        );
    }

    // scenario: Comments are published with attribution
    #[test]
    fn reveal_messages_include_titles_step_ins_and_comments() {
        let track = TrackCredits {
            track_code: "SAAAA".to_string(),
            title: Some("Midnight Draft".to_string()),
            seed_owner: "u1".to_string(),
            seed_owner_name: "Seed".to_string(),
            entries: vec![
                CreditEntry {
                    round: 0,
                    participant_id: "u2".to_string(),
                    display_name: "Editor".to_string(),
                    status: AssignmentStatus::Submitted,
                    fill_in: true,
                },
                CreditEntry {
                    round: 1,
                    participant_id: String::new(),
                    display_name: "No edit".to_string(),
                    status: AssignmentStatus::SkippedAfterClaim,
                    fill_in: false,
                },
            ],
            comments: vec![RevealComment {
                id: "comment-1".to_string(),
                participant_id: "u2".to_string(),
                author_name: "Editor".to_string(),
                kind: "comment".to_string(),
                body: "A great bassline.".to_string(),
                created_at: 10,
            }],
            bside_holders: Vec::new(),
        };
        let messages = reveal_messages(
            "Reveal",
            &[track],
            SkipVisibility::default(),
            Mode::Classic,
            None,
        );
        let text = messages.join("\n");
        assert!(text.contains(
            "**Midnight Draft** (SAAAA)\nStarted by Seed · edited by R2 Editor (stepped in) · 1 skipped turn"
        ));
        assert!(text.contains("Editor: A great bassline."));
        assert!(!text.contains("No edit"));
    }

    fn skipped_track(skips: usize) -> TrackCredits {
        let mut entries = vec![CreditEntry {
            round: 0,
            participant_id: "u2".to_string(),
            display_name: "Editor".to_string(),
            status: AssignmentStatus::Submitted,
            fill_in: false,
        }];
        for index in 0..skips {
            entries.push(CreditEntry {
                round: 1 + index as u32,
                participant_id: format!("s{index}"),
                display_name: format!("Skipper {index}"),
                status: AssignmentStatus::SkippedBeforeClaim,
                fill_in: false,
            });
        }
        TrackCredits {
            track_code: "SAAAA".to_string(),
            title: None,
            seed_owner: "u1".to_string(),
            seed_owner_name: "Seed".to_string(),
            entries,
            comments: Vec::new(),
            bside_holders: Vec::new(),
        }
    }

    // The default reveal shows skips as an anonymous count (REQ-ANON-006).
    #[test]
    fn the_default_reveal_post_counts_skips_without_names() {
        let post = |skips| {
            reveal_messages(
                "R",
                &[skipped_track(skips)],
                SkipVisibility::default(),
                Mode::Classic,
                None,
            )
            .join("\n")
        };
        assert!(post(0).ends_with("Started by Seed · edited by R2 Editor"));
        assert!(post(1).ends_with("Started by Seed · edited by R2 Editor · 1 skipped turn"));
        let two = post(2);
        assert!(two.ends_with("Started by Seed · edited by R2 Editor · 2 skipped turns"));
        assert!(!two.contains("Skipper"));
    }

    #[test]
    fn a_host_only_reveal_post_has_no_skip_text() {
        let text = reveal_messages(
            "R",
            &[skipped_track(2)],
            SkipVisibility::HostOnly,
            Mode::Classic,
            None,
        )
        .join("\n");
        assert!(text.ends_with("Started by Seed · edited by R2 Editor"));
        assert!(!text.contains("skip"));
    }

    #[test]
    fn a_public_named_reveal_post_names_who_skipped() {
        let text = reveal_messages(
            "R",
            &[skipped_track(2)],
            SkipVisibility::PublicNamed,
            Mode::Classic,
            None,
        )
        .join("\n");
        assert!(
            text.ends_with(
                "Started by Seed · edited by R2 Editor · skipped by Skipper 0, Skipper 1"
            )
        );
    }

    // MSW-282: the post lists each pass in round order and marks a B-side.
    #[test]
    fn the_reveal_post_lists_passes_in_order_and_marks_a_bside() {
        let track = TrackCredits {
            track_code: "SAAAA".to_string(),
            title: Some("Midnight Draft".to_string()),
            seed_owner: "u1".to_string(),
            seed_owner_name: "Seed".to_string(),
            entries: vec![
                CreditEntry {
                    round: 2,
                    participant_id: "u4".to_string(),
                    display_name: "Cara".to_string(),
                    status: AssignmentStatus::Submitted,
                    fill_in: false,
                },
                CreditEntry {
                    round: 0,
                    participant_id: "u2".to_string(),
                    display_name: "Alice".to_string(),
                    status: AssignmentStatus::Submitted,
                    fill_in: false,
                },
                CreditEntry {
                    round: 1,
                    participant_id: "u3".to_string(),
                    display_name: "Bob".to_string(),
                    status: AssignmentStatus::Submitted,
                    fill_in: false,
                },
            ],
            comments: Vec::new(),
            bside_holders: vec!["u3".to_string()],
        };
        let text = reveal_messages(
            "Reveal",
            &[track],
            SkipVisibility::default(),
            Mode::Classic,
            None,
        )
        .join("\n");
        assert!(
            text.contains("Started by Seed · edited by R2 Alice · R3 Bob (B-side) · R4 Cara"),
            "{text}"
        );
    }

    #[test]
    fn reveal_messages_do_not_allow_mentions_or_control_characters() {
        let track = TrackCredits {
            track_code: "SAAAA".to_string(),
            title: Some("@everyone\nReal".to_string()),
            seed_owner: "u1".to_string(),
            seed_owner_name: "<@123>".to_string(),
            entries: vec![CreditEntry {
                round: 0,
                participant_id: "u2".to_string(),
                display_name: "Editor".to_string(),
                status: AssignmentStatus::Submitted,
                fill_in: false,
            }],
            comments: vec![RevealComment {
                id: "comment-1".to_string(),
                participant_id: "u2".to_string(),
                author_name: "Editor".to_string(),
                kind: "comment".to_string(),
                body: "@here look".to_string(),
                created_at: 10,
            }],
            bside_holders: Vec::new(),
        };
        let text = reveal_messages(
            "Event @everyone",
            &[track],
            SkipVisibility::default(),
            Mode::Classic,
            None,
        )
        .join("\n");
        assert!(!text.contains("@everyone"));
        assert!(!text.contains("@here"));
        assert!(!text.contains("<@123>"));
        assert!(text.contains("@ everyone"));
        assert!(text.contains("@ here"));
        assert!(text.contains("< @123>"));
    }
}

#[cfg(test)]
mod random_tests {
    use super::*;
    use crate::ids::fail_next_random;
    use crate::prepare::PassthroughPreparer;

    fn seed_settings() -> EventSettings {
        EventSettings {
            pack_required: Some(false),
            ..EventSettings::default()
        }
    }

    fn seed(db: &Db, store: &BlobStore, index: u8, now: i64) {
        let user = format!("user-{index}");
        let mut bytes = b"IMPM".to_vec();
        bytes.push(index);
        bytes.resize(64, index);
        join_with_seed(
            db,
            store,
            &PassthroughPreparer,
            &JoinRequest {
                event_id: "evt-1",
                user_id: &user,
                display_name: &user,
                timezone: "Europe/Stockholm",
                max_handoffs: 5,
                filename: "seed.it",
                bytes: &bytes,
            },
            now,
        )
        .unwrap();
    }

    /// An event with five seeds, a locked roster, and a committed plan of two
    /// rounds. The event is in schedule review and no round is open.
    fn scheduled_event(db: &Db, store: &BlobStore) {
        let settings = EventSettings {
            pack_required: Some(false),
            rounds: Some(2),
            ..EventSettings::default()
        };
        create_event_with_secret(
            db,
            "evt-1",
            "Test Swap",
            42,
            &settings,
            Some("0000000000000000000000000000002a"),
            1_000,
        )
        .unwrap();
        open_seed_round(db, "evt-1", 2_000, None, 1_000).unwrap();
        seed(db, store, 1, 1_100);
        seed(db, store, 2, 1_100);
        seed(db, store, 3, 1_100);
        seed(db, store, 4, 1_100);
        seed(db, store, 5, 1_100);
        lock_roster(db, "evt-1", 1_500).unwrap();
        generate_schedule(db, "evt-1", 1_600).unwrap();
    }

    #[test]
    fn event_creation_fails_when_the_os_random_source_fails() {
        let db = Db::open_in_memory().unwrap();
        fail_next_random();
        let result = create_event(
            &db,
            "evt-1",
            "Test Swap",
            42,
            &EventSettings::default(),
            1_000,
        );
        assert!(matches!(result, Err(EngineError::Random(_))));
        assert!(EventRepo::get(db.conn(), "evt-1").unwrap().is_none());
    }

    #[test]
    fn schedule_commitment_fails_when_the_os_random_source_fails() {
        let directory = tempfile::tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("files"));
        let db = Db::open_in_memory().unwrap();
        create_event_with_secret(
            &db,
            "evt-1",
            "Test Swap",
            42,
            &seed_settings(),
            Some("0000000000000000000000000000002a"),
            1_000,
        )
        .unwrap();
        open_seed_round(&db, "evt-1", 2_000, None, 1_000).unwrap();
        seed(&db, &store, 1, 1_100);
        seed(&db, &store, 2, 1_100);
        lock_roster(&db, "evt-1", 1_500).unwrap();
        fail_next_random();
        let result = generate_schedule(&db, "evt-1", 1_600);
        assert!(matches!(result, Err(EngineError::Random(_))));
        assert!(PlanRepo::latest(db.conn(), "evt-1").unwrap().is_none());
    }

    #[test]
    fn plan_edit_fails_when_the_os_random_source_fails() {
        let directory = tempfile::tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("files"));
        let db = Db::open_in_memory().unwrap();
        scheduled_event(&db, &store);
        let plan = PlanRepo::latest(db.conn(), "evt-1").unwrap().unwrap();
        let assignments = PlanRepo::list_assignments(db.conn(), "evt-1", plan.version).unwrap();
        let target = assignments
            .iter()
            .find(|row| row.round == 0)
            .cloned()
            .unwrap();
        let candidate = plan_edit_candidates(&db, "evt-1", 0, &target.track_code)
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        fail_next_random();
        let result = edit_plan_assignment(
            &db,
            "evt-1",
            0,
            &target.track_code,
            &candidate.participant_id,
            plan.version,
            1_700,
        );
        assert!(
            matches!(result, Err(EngineError::Random(_))),
            "unexpected result: {result:?}"
        );
        let latest = PlanRepo::latest(db.conn(), "evt-1").unwrap().unwrap();
        assert_eq!(
            latest.version, plan.version,
            "the failed edit writes no plan version"
        );
    }

    #[test]
    fn fill_in_list_start_fails_when_the_os_random_source_fails() {
        use crate::fill_in_chain::start_fill_in_list;

        let directory = tempfile::tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("files"));
        let db = Db::open_in_memory().unwrap();
        scheduled_event(&db, &store);
        let plan = PlanRepo::latest(db.conn(), "evt-1").unwrap().unwrap();
        let assignments = PlanRepo::list_assignments(db.conn(), "evt-1", plan.version).unwrap();
        let target = assignments
            .iter()
            .find(|row| row.round == 0)
            .cloned()
            .unwrap();
        let incoming = assignments
            .iter()
            .find(|row| row.round == 0 && row.track_code != target.track_code)
            .unwrap();
        start_event(&db, "evt-1", 1_700).unwrap();
        open_round(&db, "evt-1", 0, 2_000).unwrap();
        skip(&db, "evt-1", &target.participant_id, 2_100).unwrap();
        fail_next_random();
        let result = start_fill_in_list(
            &db,
            "evt-1",
            &target.track_code,
            2,
            std::slice::from_ref(&incoming.participant_id),
            2_200,
        );
        assert!(matches!(result, Err(EngineError::Random(_))));
        assert!(
            FillInChainRepo::list_for_event(db.conn(), "evt-1")
                .unwrap()
                .is_empty(),
            "the failed chain leaves no row"
        );
    }
}

#[cfg(test)]
mod version_json_tests {
    use super::{RevealVersion, RevealVersionRole, version_json};
    use crate::round_summary::ChangeSummary;

    fn version(summary: Option<ChangeSummary>) -> RevealVersion {
        RevealVersion {
            version: 2,
            holder_id: "u-noor".to_string(),
            holder_name: "Noor".to_string(),
            role: RevealVersionRole::Edit,
            round: Some(0),
            file_id: "evt:S1:2".to_string(),
            extension: "it".to_string(),
            created_at: 1,
            playable: true,
            final_version: true,
            extra_material: false,
            imported_by_host: false,
            summary,
        }
    }

    // scenario: The album credits say what each version changed
    #[test]
    fn the_album_credits_carry_the_length_and_the_change_and_no_new_name() {
        let entry = version_json(&version(Some(ChangeSummary {
            length: Some("3:04".to_string()),
            change: Some("12 s longer · 1 sample added".to_string()),
            new_names: vec!["Riser".to_string()],
            summarised: true,
        })));
        assert_eq!(
            entry,
            serde_json::json!({
                "version": 2,
                "by": "Noor",
                "length": "3:04",
                "change": "12 s longer · 1 sample added",
            })
        );
        assert!(!entry.to_string().contains("Riser"));
    }

    #[test]
    fn a_version_that_was_not_measured_has_null_facts() {
        for summary in [None, Some(ChangeSummary::default())] {
            let entry = version_json(&version(summary));
            assert!(entry["length"].is_null());
            assert!(entry["change"].is_null());
            assert_eq!(entry["by"], "Noor");
        }
    }
}

#[cfg(test)]
mod pack_caption_tests {
    use super::{PackType, pack_caption};

    fn extensions(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    // scenario: The pack message tells a person to keep their name out of the file
    #[test]
    fn a_bare_template_module_is_loaded_not_unzipped() {
        let ask = pack_caption(
            PackType::TemplateSamples,
            "template.it",
            2_000,
            1_000,
            &extensions(&["it"]),
        );
        assert!(
            ask.contains("1. Load the template module in OpenMPT."),
            "{ask}"
        );
        assert!(!ask.contains("Open the zip"), "{ask}");
    }

    #[test]
    fn every_pack_message_ends_with_the_name_rule() {
        for pack_type in [
            PackType::TemplateSamples,
            PackType::SamplesOnly,
            PackType::ReferenceTrack,
        ] {
            let ask = pack_caption(pack_type, "pack.zip", 2_000, 1_000, &extensions(&["it"]));
            let fill_in = super::fill_in_pack_caption(pack_type, "pack.zip", &extensions(&["it"]));
            for text in [ask, fill_in] {
                assert!(
                    text.ends_with(
                        "\nDo not write your name in the file. The next person can read the names inside it."
                    ),
                    "{pack_type:?}: {text}"
                );
            }
        }
    }

    #[test]
    fn a_starter_pack_tells_a_first_timer_the_three_steps() {
        let text = pack_caption(
            PackType::TemplateSamples,
            "pack.zip",
            1_764_412_800,
            1_764_400_000,
            &extensions(&["it"]),
        );
        assert!(text.starts_with("Starter pack pack.zip."), "{text}");
        assert!(
            text.contains("Use a computer with a tracker (free: OpenMPT)."),
            "{text}"
        );
        assert!(text.contains("Get OpenMPT at openmpt.org."), "{text}");
        assert!(
            text.contains("A tracker is a music app that edits these files."),
            "{text}"
        );
        assert!(
            text.contains("1. Open the zip and load the template in OpenMPT."),
            "{text}"
        );
        assert!(
            text.contains("2. Make one or two minutes of music. An unfinished idea is fine."),
            "{text}"
        );
        assert!(
            text.contains(
                "3. Export it as .it. Send the file here before <t:1764412800:f>, not the zip."
            ),
            "{text}"
        );
        assert_eq!(text.matches("<t:").count(), 1, "{text}");
    }

    #[test]
    fn a_samples_pack_says_how_to_load_the_samples_and_send_the_file() {
        let text = pack_caption(
            PackType::SamplesOnly,
            "pack.zip",
            1_764_412_800,
            1_764_400_000,
            &extensions(&["it", "xm"]),
        );
        assert!(
            text.contains(
                "1. Make a new song in OpenMPT, then load the samples into its instrument list."
            ),
            "{text}"
        );
        assert!(
            text.contains("3. Export it as .it or .xm. Send the file here before <t:1764412800:f>, not the zip."),
            "{text}"
        );
    }

    #[test]
    fn a_reference_pack_gets_the_same_three_steps_and_forbids_its_audio() {
        let text = pack_caption(
            PackType::ReferenceTrack,
            "reference.mp3",
            1_764_412_800,
            1_764_400_000,
            &extensions(&["it"]),
        );
        assert!(
            text.contains("1. Listen to the reference track. Do not use its audio."),
            "{text}"
        );
        assert!(
            text.contains(
                "2. Make one or two minutes of music in its style. An unfinished idea is fine."
            ),
            "{text}"
        );
        assert!(
            text.contains(
                "3. Export it as .it. Send the file here before <t:1764412800:f>, not the zip."
            ),
            "{text}"
        );
        // Three steps and the name rule: four lines after the lead.
        assert_eq!(text.matches("\n").count(), 4, "{text}");
    }

    #[test]
    fn a_passed_seed_deadline_keeps_the_steps_and_names_the_host() {
        let text = pack_caption(
            PackType::TemplateSamples,
            "pack.zip",
            1_000,
            2_000,
            &extensions(&["it"]),
        );
        assert!(!text.contains("<t:"), "{text}");
        assert!(
            text.contains("3. Export it as .it. Send the file here, not the zip. The seed deadline has passed. The host reviews late seeds."),
            "{text}"
        );
    }
}
