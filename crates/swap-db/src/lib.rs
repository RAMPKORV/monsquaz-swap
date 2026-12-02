//! SQLite persistence for Monsquaz Swap.
//!
//! The database is a single-writer projection. This crate stays synchronous;
//! callers use `spawn_blocking` when they build the Tauri service layer.

pub mod audit_text;
pub mod backup;
pub mod blocks;
pub mod codec;
pub mod db;
pub mod delete;
pub mod links;
pub mod migrations;
pub mod repos;
pub mod restore_recovery;
pub mod writer;

pub use blocks::{BlockRecord, BlockRepo, HiddenCreditRepo};
pub use db::{Db, DbError, TransitionHook};
pub use links::{AltLinkRecord, LinkRepo};
pub use repos::{
    AssignmentDeadlineRecord, AssignmentRecord, AssignmentRepo, AuditRecord, AuditRepo,
    AvailabilityRecord, AvailabilityRepo, CoHostCardRecord, CoHostCardRepo, CoHostRecord,
    CoHostRepo, DeadlineRepo, DeliveryRecord, DeliveryRepo, DmCursorRecord, DmCursorRepo,
    EventRecord, EventRepo, EventRoundRecord, ExpiredPairRecord, ExpiredPairRepo,
    ExpiryStateRecord, ExpiryStateRepo, FallbackThreadRecord, FallbackThreadRepo, FileRecord,
    FileRepo, FillInChainRecord, FillInChainRepo, HostDecisionRecord, HostDecisionRepo,
    IdentityCounts, LateSeedRecord, LateSeedRepo, MetaRepo, OutageHoldRecord, OutageHoldRepo,
    OutageUndeliveredRecord, OutageUndeliveredRepo, PackRecord, PackRepo, ParticipantRecord,
    ParticipantRepo, PlanAssignmentRecord, PlanCommitmentMeta, PlanRecord, PlanRepo, PrivacyRepo,
    ProcessedAttachmentRepo, QuarantineRecord, QuarantineRepo, RestoreRecord, RestoreRepo,
    RoundRepo, SeedOwnerRepo, SeedRefusalRecord, SeedRefusalRepo, SeenPairRecord, SeenRepo,
    TrackCommentRecord, TrackCommentRepo, TrackRecord, TrackRepo, TrackTitleRecord, TrackTitleRepo,
    VersionFactsRecord, VersionFactsRepo,
};
pub use rusqlite::{Connection, Transaction, TransactionBehavior};
