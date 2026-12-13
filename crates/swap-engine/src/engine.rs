//! The classic event engine. Each submodule owns one feature. This root keeps the error type and
//! the shared transaction, state, and storage helpers.

use swap_core::{AssignmentStatus, EventState, StateError, TrackState};
use swap_db::{
    AssignmentRecord, AssignmentRepo, CoHostRepo, Connection, Db, DbError, EventRecord, EventRepo,
    FileRecord, FileRepo, ParticipantRepo, TrackRecord, TrackRepo, Transaction,
    TransactionBehavior, VersionFactsRecord, VersionFactsRepo,
};
use swap_files::{FileError, NameGuard, StoredBlob, ValidatedFile};
use thiserror::Error;

use crate::delivery::DeliveryError;
use crate::ids::{RandomError, track_code, track_code_from_secret};
use crate::prepare::PreparedBytes;
use crate::settings::{EventSettings, SettingsError};

mod art;
mod deadlines;
mod join;
mod outage;
mod plan;
mod queue;
mod reveal;
mod rounds;
mod setup;
mod titles;
mod turns;

pub use self::art::*;
pub(crate) use self::deadlines::auto_skip_at_in;
pub use self::deadlines::*;
pub use self::join::*;
pub use self::outage::*;
pub use self::plan::*;
pub use self::queue::*;
pub use self::reveal::*;
pub use self::rounds::*;
pub use self::setup::*;
pub use self::titles::*;
pub use self::turns::*;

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
    #[error("the album art must be a PNG or JPEG image")]
    ArtType,
    #[error("the album art is {size} bytes; the limit is {max} bytes")]
    ArtTooLarge { size: u64, max: u64 },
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
    /// D-058/D-125: removal is not a leave.
    #[error("the host removed the participant from the event")]
    ParticipantRemoved,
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
    #[error("Round 1 is not open")]
    SeedRoundNotOpen,
    #[error("Round 1 is closed")]
    SeedRoundClosed,
    /// R3 M3: Round 1 is open, but its deadline passed, and the person has a
    /// seed. The first file stays; only the host can change it.
    #[error("the Round 1 deadline passed")]
    SeedDeadlinePassed,
    #[error("the event needs at least {minimum} seeds; it has {seeds}")]
    SeedMinimum { seeds: usize, minimum: u32 },
    #[error("a .{extension} file cannot be a starter pack")]
    PackTypeRejected { extension: String },
    #[error("the pack zip has a .{first} module and a .{second} module")]
    PackTwoFormats { first: String, second: String },
    #[error("the pack zip cannot be opened")]
    PackZipUnreadable,
    #[error("the pack is locked and cannot be replaced")]
    PackLocked { locked_at: i64 },
    #[error("Round 1 is already open")]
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
    /// R3 M4: the queue has no rounds, so away dates would change nothing.
    #[error(
        "queue mode has no away dates. Pause the person instead: a paused person gets no offers"
    )]
    AwayInQueue,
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
    /// D-121 amendment: a submitted turn takes no newer file once a later
    /// turn exists on its track.
    #[error("the track already went on to the next person")]
    TurnMovedOn(crate::copy::TurnName),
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
    #[error("the queue is not done; these tracks still wait: {}", tracks.join(", "))]
    QueueNotDone { tracks: Vec<String> },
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
    /// R3 host #4: the re-join note only makes sense while joining is open.
    #[error("Joining is closed, so the bot posts no note about /swap join.")]
    JoiningClosed,
    #[error("the attachment was already processed")]
    AttachmentAlreadyProcessed,
    /// R11: a newer file for the track arrived while this file was prepared.
    #[error("the file is older than the newest file for this track")]
    StaleFile,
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
    /// D-125: a queue title opens when the queue stops or finishes.
    #[error("the queue title round has not started")]
    QueueTitlesNotOpen,
    #[error("the comment is empty")]
    EmptyComment,
    #[error("the comment is longer than 1000 characters")]
    CommentTooLong,
    #[error("the note is longer than 300 characters")]
    NoteTooLong,
    #[error("the comment kind must be comment or questionnaire")]
    InvalidCommentKind,
    #[error("the comment was not found: {0}")]
    CommentNotFound(String),
    #[error(transparent)]
    GroupSchedule(#[from] swap_core::GroupScheduleError),
    #[error("the groups do not need repair")]
    GroupRepairNotNeeded,
    #[error("the event is not in queue mode")]
    NotQueueMode,
    /// D-126: a signup with no started queue cannot be stopped or published.
    #[error("the queue has not started, so there is nothing to stop")]
    QueueNotStarted,
    /// D-122: the queue starts with the tracks that arrived. Only an active
    /// participant without a track blocks the start; the text names them
    /// and the way out.
    #[error(
        "{} no track. Remove them in People, or reopen joining so that they can send one. Then start the queue.",
        crate::engine::names_have(missing)
    )]
    QueueTargetMismatch { missing: Vec<String> },
    #[error("claims per participant {claims} exceeds the {tracks} available tracks")]
    QueueClaimTarget { claims: u32, tracks: usize },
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
        "The queue claim and edit windows lock when the queue starts. Extend one offer to give a participant more time."
    )]
    QueueWindowLocked,
    /// MSW-279: a stopped queue sends no offers until the host acts.
    #[error("The queue is stopped, so no offers are sent.")]
    QueueStopped,
    #[error("The mode cannot change because seeds exist.")]
    ModeHasSeeds,
    #[error("The allowlist cannot change because files are stored.")]
    FormatHasFiles,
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

pub(crate) fn require_state(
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

/// "Kwame has" or "Kwame and Mira have", for a host error.
pub(crate) fn names_have(names: &[String]) -> String {
    match names {
        [] => "Nobody has".to_string(),
        [only] => format!("{only} has"),
        [rest @ .., last] => format!("{} and {last} have", rest.join(", ")),
    }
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
