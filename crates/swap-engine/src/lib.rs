//! The event application service.
//!
//! The engine owns the classic event loop: create, join by seed, lock roster,
//! commit a schedule, open rounds, claim, submit, skip, expire, reveal. Every
//! command is synchronous and returns the Discord effects to deliver. The live
//! transport and the UI call the same commands.

pub mod blocks;
pub mod clock;
pub mod cohost;
pub mod cohost_card;
pub mod copy;
pub mod counts;
pub mod delivery;
pub mod effects;
pub mod engine;
pub mod exports;
pub mod fill_in;
pub mod fill_in_chain;
pub mod handover;
pub mod host_import;
pub mod ids;
pub mod inbound;
pub mod leave;
pub mod links;
pub mod mid_event;
pub mod plan_check;
pub mod preferences;
pub mod prepare;
pub mod quarantine;
#[cfg(not(loom))]
mod queues;
#[cfg(loom)]
#[doc(hidden)]
pub mod queues;
pub mod restore_recovery;
pub mod round_length;
pub mod round_summary;
pub mod seed_review;
pub mod settings;
pub mod settings_update;
pub mod status_post;
pub mod writer_guard;
pub mod writer_lease;

pub use clock::{Clock, FixedClock, SystemClock};
pub use cohost::{
    Actor, COHOST_INVITE_TTL_SECS, CoHostDecision, CoHostError, CoHostInvite, DecisionOutcome,
    accept_cohost_invite, decline_cohost_invite, execute_decision, invite_buttons, invite_cohost,
    invite_text, list_cohosts, revoke_cohost,
};
pub use delivery::{
    DeliveryError, DeliveryReport, DeliveryWorker, PendingDelivery, RESTORE_TEXT, dispatch_pending,
};
pub use effects::{Effect, PromptAction, dispatch};
pub use engine::plan_lock_check;
pub use engine::{
    AlbumArtInfo, AlbumDelivery, ClaimOutcome, CreditEntry, DeadlineDecisionOutcome,
    DeadlineReport, EngineError, EventStatus, ExpireOutcome, ExpiryDecisionOutcome,
    ExtensionOutcome, ExtensionStatus, GroupRepairOutcome, HOST_COMMENT_AUTHOR, JoinOutcome,
    JoinRequest, LateSeedFeasibility, LockOutcome, MAX_ALBUM_ART_BYTES, OpenRoundOutcome,
    OutageReport, ParticipantCell, ParticipantScheduleView, ParticipantTurn, PauseOutcome,
    PlanEditCandidate, QueueCoverage, QueueGap, QueuePhase, QueueSkip, QueueStopOutcome,
    QueueTitleOutcome, QueueTrackOut, QueueWaveOutcome, ReopenOutcome, RevealComment,
    RevealOutcome, RevealPackage, RevealStats, RevealTrack, RevealVersion, RevealVersionRole,
    RewindOutcome, RoundHole, ScheduleOutcome, SeedOpenOutcome, SkipOutcome, StartOutcome,
    SubmissionSource, SubmitOutcome, SubmitRequest, TrackCredits, UnresolvedTurn, accept_late_seed,
    add_availability, add_seeded_person_as, add_track_comment, album_art, claim, create_event,
    create_event_in, create_event_with_secret, decide_deadline, decide_expiry, decide_expiry_as,
    decide_extension, decide_extension_as, dispatch_queue_release, dispatch_queue_wave,
    edit_plan_assignment, event_status, expire_offer, extend_after_outage, extend_seed_deadline,
    generate_schedule, holds_earlier_edit, host_passed_slots, import_for_participant,
    is_final_editor, join_with_seed, join_with_seed_from, late_seed_feasibility, left_holes,
    list_availability, lock_roster, move_round_deadline, next_queue_release, open_decisions,
    open_round, open_seed_round, outage_held_tracks, pack_preview, participant_schedule,
    pause_event, paused_since, pending_late_seeds, plan_edit_candidates, post_join_message,
    queue_coverage, queue_done, queue_phase, queue_release_wall_times, queue_title_deadline,
    queue_title_window_passed, queue_tracks_out, queue_tracks_out_detail, queue_wave_preview,
    record_online, recover_outage, redact_track_comment, reject_late_seed, rejoin_note,
    remove_album_art, remove_availability, reopen_seed_round, repair_group_schedule,
    request_extension, resume_event, reveal, reveal_delivering, reveal_package,
    reveal_with_channel, reveal_zip, rewind_track, round_holes, send_outage_note,
    set_participant_ready, set_track_title, set_track_title_for_user,
    set_track_title_for_user_on_track, set_turn_note, signup, skip, skip_for_participant,
    skip_turn, start_event, start_event_accepting_gaps, start_event_with_channel,
    start_queue_event, start_queue_title_round, stop_queue_event, submit, submit_attachment,
    submit_for_participant, tick_deadlines, title_candidates, title_error_text, titles_waiting,
    unresolved_turns, unresolved_turns_for_rounds, upload_album_art, upload_pack,
};
pub use exports::{
    ExportError, KeepsakeBatch, KeepsakeFolder, Runbook, RunbookDeadline, RunbookRecovery,
    RunbookSetting, RunbookStep, ZipEntry, keepsakes, local_time, runbook, runbook_html,
    runbook_markdown, runbook_zip, utc_iso, zip_bytes,
};
pub use fill_in::{
    FillInCandidate, FillInIneligible, FillInOutcome, FillInReview, FillInTier, WaitingFillIn,
    assign_fill_in, fill_in_available, fill_in_candidates, fill_in_passable, fill_in_review,
    toggle_step_in,
};
pub use fill_in_chain::{
    AUTO_CHAIN_OFFERS, FillInListOutcome, pass_fill_in_unchanged, start_fill_in_list,
};
pub use handover::{HandoverHeader, HandoverImport, HandoverRow, HandoverSheet, handover_sheet};
pub use host_import::{
    HostImportOverride, ImportReason, ImportRefusal, ImportRule, host_import_refusal,
};
pub use ids::{RandomError, assignment_id, track_code};
pub use inbound::InboundService;
pub use leave::{
    LEAVE_CONFIRM_SECS, LeaveActor, LeaveOutcome, REMOVED_TEXT, RESTORE_REQUEST_SECS,
    RemoveOutcome, RemoveReason, RestoreAnswer, SkippedTurn, answer_restore, cancel_restore,
    leave_confirm_expired, leave_confirm_token, leave_event, leave_warning, remove_event,
    request_restore,
};
pub use links::{link_accounts, unlink_accounts};
pub use mid_event::{
    NUDGE_WINDOW_SECS, NudgeOutcome, NudgeState, nudge, nudge_needing, nudge_state,
};
pub use plan_check::{PlanBlock, PlanHole};
pub use prepare::{
    AB_SECONDS, DeliveryPreparer, OpenMptPreparer, PassthroughPreparer, PreparedBytes,
};
pub use quarantine::{
    QUARANTINE_REASONS, QuarantineOutcome, QuarantinePreview, QuarantineReason,
    UnquarantineOutcome, quarantine, quarantine_preview, quarantined_dm, unquarantine,
};
pub use round_length::{
    MAX_ROUND_SECS, MIN_ROUND_SECS, RoundLengthBound, RoundLengthOutcome, RoundLengthReason,
    change_round_length, require_unlocked, round_length_bound,
};
pub use round_summary::{ChangeSummary, NOT_SUMMARISED, summaries_for_event};
pub use seed_review::{
    SeedIntake, SeedReview, SeedReviewError, SeedReviewOutcome, decide_seed_review,
    record_seed_review, review_card, seed_reviews,
};
pub use settings::{EventSettings, ExtensionPolicy, FillInFlow, Mode, SettingsError};
pub use settings_update::{SettingsLock, SettingsUpdate, editable_fields, update_event_settings};
pub use status_post::{
    STATUS_POST_DEBOUNCE_SECS, StatusPostOutcome, flush_current_status_post, flush_status_post,
    record_reveal_channel, refresh_status_post, status_post_text,
};
