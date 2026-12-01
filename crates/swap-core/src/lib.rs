//! Pure domain primitives for Monsquaz Swap.
//!
//! This crate has no I/O, no async runtime, and no Discord or Tauri types. It
//! protects the invariants that must never regress:
//!
//! 1. A participant never works on the same track twice.
//! 2. A participant is never assigned their own track.
//!
//! The state machines here are intentionally small. The app layer composes
//! them; the UI and the bot do not invent their own states.

pub mod anonymity;
pub mod async_queue;
pub mod groups;
pub mod hole;
pub mod ids;
pub mod ledger;
pub mod reveal;
pub mod schedule;
pub mod state;

pub use anonymity::{ClaimPayload, HeldTurn, HostOnly, RevealDmText, Revealed};
pub use async_queue::{AsyncCandidate, AsyncChoice, choose_async_offers};
pub use groups::{
    GroupConflict, GroupLevel, GroupPhase, GroupRecommendation, GroupRotation, GroupSchedule,
    GroupScheduleError, GroupShape, GroupWarning, LevelMovement, MAX_CHILD_COUNT, MAX_GROUP_COUNT,
    MAX_GROUP_SIZE, MAX_LEVELS, MAX_PHASES, MIN_GROUP_SIZE, MIN_PHASES, default_cadence,
    group_schedule, group_schedule_with_seen, group_sizes, group_warnings, level_conflict,
    nested_group_schedule, nested_group_schedule_with_seen, phase_count, recommend_groups,
    suggest_groups,
};
pub use hole::{HoleReason, round_hole_reason};
pub use ids::{ParticipantId, TrackCode};
pub use ledger::{LedgerError, SeenLedger, Touch};
pub use reveal::album_order;
pub use schedule::{
    BalanceReport, Schedule, ScheduleError, ScheduleStrategy, ScheduledAssignment, TrackSpec,
};
pub use state::{
    Assignment, AssignmentError, AssignmentStatus, EventState, Membership, Participant, Readiness,
    Role, RoundKind, RoundStatus, StateError, Track, TrackState,
};

/// Backwards-compatible name for the ledger error.
pub type InvariantError = LedgerError;

pub const CORE_VERSION: &str = env!("CARGO_PKG_VERSION");
