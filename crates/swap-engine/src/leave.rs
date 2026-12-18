//! Leave the event with confirmation, and the host restore (D-051, MSW-109).
//!
//! A leave is immediate. A held track is skipped and returns unchanged, the
//! fill-in flow starts for the stranded slot, and the host gets an alert.
//! Future planned turns become gaps; the plan does not change. The seed stays
//! in the event, and past credits keep the name. Every unsent DM to the
//! leaver is cancelled, and the outbox refuses new DMs to the leaver. Only
//! the host can start a restore, and only the person's confirm completes it.

use swap_core::{AssignmentStatus, EventState, Membership, Role, TrackState};
use swap_db::{
    AssignmentRepo, AuditRepo, Connection, Db, DeliveryRepo, EventRepo, HostDecisionRepo,
    ParticipantRepo, PlanRepo, RestoreRepo, TrackRepo,
};

use crate::delivery::{
    NOTICE_PREFIX, PendingDelivery, enqueue_effect, enqueue_pending, enqueue_pending_once,
    enqueue_turn_card,
};
use crate::effects::Effect;
use crate::engine::{EngineError, begin, commit, move_track, skip_in};

/// Discord expires an interaction token after 15 minutes. A leave
/// confirmation that is older than this does nothing.
pub const LEAVE_CONFIRM_SECS: i64 = 15 * 60;

/// A restore invitation expires after 7 days (D-068). An old invitation must
/// not return a person without a fresh host decision.
pub const RESTORE_REQUEST_SECS: i64 = 7 * 24 * 60 * 60;

/// The warning that every leave path shows before the confirm. It names no
/// other participant and no track owner. D-107: the warning leads with the
/// two costs (unsent work and the turn), then the credit, then the one DM.
pub fn leave_warning(queue: bool) -> &'static str {
    if queue {
        "Leave the swap? Work you have not sent is lost. A track you hold goes back to the queue, or stays out when the queue is stopped. Your seed and past credits stay. You get the reveal message at the end. The bot sends you nothing else before that, unless you or the host asks you back. Press Confirm within 15 minutes."
    } else {
        "Leave the swap? Work you have not sent is lost. A track you hold goes on to the next person. The host chooses a fill-in if no one can take it. Your seed and past credits stay. You get the reveal message at the end. The bot sends you nothing else before that, unless you or the host asks you back. Press Confirm within 15 minutes."
    }
}

/// The one message that a removed person gets (D-058). It is plain, it names
/// no other person, and it carries no blame. The reason stays in the host
/// audit log.
pub const REMOVED_TEXT: &str = "The host removed you from this swap. Your seed and any edit you sent stay in the album. Only the host can add you back. You will get no more messages about it.";

/// The answer to a removed person who uses `/swap join` or presses an old
/// button (D-058, D-125). Removal is not a leave, so the answer never says
/// that the person left or that they are back.
pub const REMOVED_REPLY: &str =
    "The host removed you from this swap. Only the host can add you back.";

/// The answer to a file from a removed person (D-058, D-125). The file is
/// not stored. It offers no restore ask: only the host can add the person.
pub const REMOVED_FILE_TEXT: &str = "The host removed you from this swap, so the bot did not keep this file. Only the host can add you back.";

/// The one message that a restored person gets (MSW-284). It is plain, and it
/// says that the history stays.
pub const RESTORED_TEXT: &str =
    "The host restored you to the swap. Your past credits stay, and new turns can reach you again.";

/// Why the host removed a person. The code is host-facing: the removed person
/// reads `REMOVED_TEXT`, not the code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoveReason {
    /// The person did not take part.
    Inactive,
    /// The person asked to stop.
    AskedToStop,
    /// The person's conduct broke the event rules.
    Conduct,
    /// The host chose another reason.
    Other,
}

impl RemoveReason {
    /// The short list that the host picks from.
    pub const ALL: [Self; 4] = [
        Self::Inactive,
        Self::AskedToStop,
        Self::Conduct,
        Self::Other,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Self::Inactive => "inactive",
            Self::AskedToStop => "asked_to_stop",
            Self::Conduct => "conduct",
            Self::Other => "other",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|reason| reason.code() == code)
    }
}

/// Who started the leave. The audit log records the actor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaveActor {
    Participant,
    Host,
}

impl LeaveActor {
    fn audit_actor(self) -> &'static str {
        match self {
            Self::Participant => "Participant",
            Self::Host => "Host",
        }
    }
}

/// One turn that a host or participant action took away from a person: a skip
/// on leave, or a revocation on removal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedTurn {
    pub assignment_id: String,
    pub track_code: String,
    pub status: AssignmentStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaveOutcome {
    /// The held or offered turn that the leave skipped, if any.
    pub skipped: Option<SkippedTurn>,
    /// The unsent DMs that the leave cancelled.
    pub cancelled_deliveries: usize,
}

/// What a removal did to the event (D-058).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveOutcome {
    /// The held or offered turn that the removal revoked, if any.
    pub revoked: Option<SkippedTurn>,
    /// The unsent DMs that the removal cancelled, besides the one message.
    pub cancelled_deliveries: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestoreAnswer {
    Restored,
    Declined,
}

/// The token for a leave confirm button: the issue time in UTC seconds.
pub fn leave_confirm_token(now: i64) -> String {
    now.to_string()
}

/// True when the confirm button is older than 15 minutes, from the future,
/// or not readable.
pub fn leave_confirm_expired(token: Option<&str>, now: i64) -> bool {
    match token.and_then(|token| token.parse::<i64>().ok()) {
        Some(issued_at) => issued_at > now || now - issued_at > LEAVE_CONFIRM_SECS,
        None => true,
    }
}

/// Make a person leave the event now. The participant path calls this only
/// after the ephemeral confirm; the host path after a two-step dialog.
pub fn leave_event(
    db: &Db,
    event_id: &str,
    user_id: &str,
    actor: LeaveActor,
    now: i64,
) -> Result<LeaveOutcome, EngineError> {
    let transaction = begin(db)?;
    let event = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if matches!(event.state, EventState::Reveal | EventState::Archived) {
        return Err(EngineError::WrongEventState {
            action: "leave",
            state: event.state,
            expected: "draft, signup, schedule review, active, or paused",
        });
    }
    let mut participant = ParticipantRepo::get(&transaction, event_id, user_id)?
        .ok_or_else(|| EngineError::ParticipantNotFound(user_id.to_string()))?;
    if matches!(
        participant.membership,
        Membership::Left | Membership::Removed
    ) {
        return Err(EngineError::ParticipantLeft);
    }
    participant.membership = participant.membership.transition_to(Membership::Left)?;
    participant.updated_at = now;
    ParticipantRepo::upsert(&transaction, &participant)?;

    let mut skipped = None;
    if matches!(event.state, EventState::Active | EventState::Paused)
        && let Some(assignment) =
            AssignmentRepo::latest_for_participant(&transaction, event_id, user_id)?
        && matches!(
            assignment.status,
            AssignmentStatus::Offered | AssignmentStatus::Claimed | AssignmentStatus::Overdue
        )
    {
        let status = skip_in(&transaction, &assignment, "the participant left", now)?;
        skipped = Some(SkippedTurn {
            assignment_id: assignment.id.clone(),
            track_code: assignment.track_code.clone(),
            status,
        });
    }

    let reason = "the recipient left the event";
    let cancelled =
        DeliveryRepo::cancel_pending_for_recipient(&transaction, event_id, user_id, now, reason)?;
    // D-127: the leave receipt commits with the leave. A crash cannot lose
    // it, and the host "Mark as left" path sends it too. The receipt is the
    // evidence that the restore check reads.
    enqueue_pending(
        &transaction,
        event_id,
        &PendingDelivery::Left {
            user_id: user_id.to_string(),
            event_id: event_id.to_string(),
        },
        now,
    )?;
    let audit_actor = actor.audit_actor();
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        audit_actor,
        "Participant left",
        Some(&participant.display_name),
        &serde_json::json!({
            "participantId": user_id,
            "skippedAssignment": skipped.as_ref().map(|turn| turn.assignment_id.clone()),
            "skippedTrack": skipped.as_ref().map(|turn| turn.track_code.clone()),
            "seenAfterSkip": skipped
                .as_ref()
                .is_some_and(|turn| turn.status == AssignmentStatus::SkippedAfterClaim),
        })
        .to_string(),
    )?;
    if !cancelled.is_empty() {
        AuditRepo::insert(
            &transaction,
            event_id,
            now,
            audit_actor,
            "Deliveries cancelled",
            Some(&participant.display_name),
            &serde_json::json!({
                "count": cancelled.len(),
                "deliveryIds": cancelled,
                "reason": reason,
            })
            .to_string(),
        )?;
    }
    enqueue_effect(
        &transaction,
        event_id,
        &Effect::HostAlert {
            key: format!("{NOTICE_PREFIX}leave:{user_id}:{now}"),
            content: "A participant left the event. A held track waits for its next person unchanged. Open the host app for the details.".to_string(),
        },
        now,
    )?;
    commit(transaction)?;
    Ok(LeaveOutcome {
        skipped,
        cancelled_deliveries: cancelled.len(),
    })
}

/// Remove a person from the event without their consent (D-058, MSW-116).
///
/// The host removes someone mid-event. The removal uses the leave mechanics
/// without the confirm, and it adds one host reason:
///
/// * a held or offered turn is **revoked**. The track awaits its next handoff
///   unchanged and starts the fill-in flow for its slot, so the round keeps
///   going and the cell becomes a hole. A revocation writes no seen row: the
///   person did not receive the track, and the removal itself never marks a
///   pair. A claim that happened earlier keeps its own seen row, because a
///   receipt is seen, and that row cannot block a person who is out.
/// * the seeds stay. The album still credits a seed that nobody edits, and a
///   fill-in can still take it.
/// * the reveal keeps every credit: the seed owner, the edits that the person
///   sent, and no entry for the removal.
/// * unsent DMs are cancelled, and the person gets one plain message. The bot
///   sends nothing else to a removed person.
///
/// The host picks the person from the roster and the reason from a short list.
/// The reason stays in the host audit log; the person reads no blame.
pub fn remove_event(
    db: &Db,
    event_id: &str,
    user_id: &str,
    reason: RemoveReason,
    now: i64,
) -> Result<RemoveOutcome, EngineError> {
    let transaction = begin(db)?;
    let outcome = remove_in(&transaction, event_id, user_id, reason, now)?;
    commit(transaction)?;
    Ok(outcome)
}

/// The removal inside the caller's transaction. A ban removes every account
/// of the person and writes its blocks in one transaction (D-110).
pub(crate) fn remove_in(
    transaction: &swap_db::Transaction<'_>,
    event_id: &str,
    user_id: &str,
    reason: RemoveReason,
    now: i64,
) -> Result<RemoveOutcome, EngineError> {
    let event = EventRepo::get(transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if matches!(event.state, EventState::Reveal | EventState::Archived) {
        return Err(EngineError::WrongEventState {
            action: "remove a participant",
            state: event.state,
            expected: "draft, signup, schedule review, active, or paused",
        });
    }
    let mut participant = ParticipantRepo::get(transaction, event_id, user_id)?
        .ok_or_else(|| EngineError::ParticipantNotFound(user_id.to_string()))?;
    if matches!(
        participant.membership,
        Membership::Left | Membership::Removed
    ) {
        return Err(EngineError::ParticipantNotInEvent(user_id.to_string()));
    }
    participant.membership = participant.membership.transition_to(Membership::Removed)?;
    participant.updated_at = now;
    ParticipantRepo::upsert(transaction, &participant)?;

    let mut revoked = None;
    if matches!(event.state, EventState::Active | EventState::Paused)
        && let Some(assignment) =
            AssignmentRepo::latest_for_participant(transaction, event_id, user_id)?
        && matches!(
            assignment.status,
            AssignmentStatus::Offered | AssignmentStatus::Claimed | AssignmentStatus::Overdue
        )
    {
        // D-058: a revocation is not a skip. The status says that the host
        // took the turn, and the seen ledger keeps no new row.
        for kind in ["extension", "overdue"] {
            if let Some(open) =
                HostDecisionRepo::open_for_assignment(transaction, &assignment.id, kind)?
            {
                HostDecisionRepo::close(
                    transaction,
                    &open.id,
                    "addressed",
                    now,
                    "the host removed the participant",
                )?;
            }
        }
        AssignmentRepo::update_status(transaction, &assignment.id, AssignmentStatus::Revoked, now)?;
        move_track(
            transaction,
            event_id,
            &assignment.track_code,
            TrackState::AwaitingHandoff,
        )?;
        crate::fill_in_chain::on_slot_stranded(transaction, &assignment, now)?;
        revoked = Some(SkippedTurn {
            assignment_id: assignment.id.clone(),
            track_code: assignment.track_code.clone(),
            status: AssignmentStatus::Revoked,
        });
    }

    let cancel_reason = "the recipient was removed from the event";
    let cancelled = DeliveryRepo::cancel_pending_for_recipient(
        transaction,
        event_id,
        user_id,
        now,
        cancel_reason,
    )?;
    // The one message comes after the cancel, so it is the only pending row
    // for this person. The outbox refuses every later DM to a removed person.
    enqueue_pending(
        transaction,
        event_id,
        &PendingDelivery::Removed {
            user_id: user_id.to_string(),
            event_id: event_id.to_string(),
        },
        now,
    )?;
    AuditRepo::insert(
        transaction,
        event_id,
        now,
        "Host",
        "Participant removed",
        Some(&participant.display_name),
        &serde_json::json!({
            "participantId": user_id,
            "reason": reason.code(),
            "revokedAssignment": revoked.as_ref().map(|turn| turn.assignment_id.clone()),
            "revokedTrack": revoked.as_ref().map(|turn| turn.track_code.clone()),
            "seenAfterRevoke": false,
        })
        .to_string(),
    )?;
    if !cancelled.is_empty() {
        AuditRepo::insert(
            transaction,
            event_id,
            now,
            "Host",
            "Deliveries cancelled",
            Some(&participant.display_name),
            &serde_json::json!({
                "count": cancelled.len(),
                "deliveryIds": cancelled,
                "reason": cancel_reason,
            })
            .to_string(),
        )?;
    }
    enqueue_effect(
        transaction,
        event_id,
        &Effect::HostAlert {
            key: format!("{NOTICE_PREFIX}removed:{user_id}:{now}"),
            content: "You removed a participant. A held track waits for its next person unchanged. Open the host app to fill the slot.".to_string(),
        },
        now,
    )?;
    Ok(RemoveOutcome {
        revoked,
        cancelled_deliveries: cancelled.len(),
    })
}

/// The host undoes a mistaken removal (MSW-284). The person returns to the
/// active roster with the same role, readiness, credits, and seen rows. The
/// restore never deletes a seen row, so the person can never receive a track
/// that they have already seen. The bot sends one plain message, and the
/// person is told once.
pub fn restore_removed(
    db: &Db,
    event_id: &str,
    user_id: &str,
    now: i64,
) -> Result<(), EngineError> {
    let transaction = begin(db)?;
    let event = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if matches!(event.state, EventState::Reveal | EventState::Archived) {
        return Err(EngineError::WrongEventState {
            action: "restore a removed participant",
            state: event.state,
            expected: "draft, signup, schedule review, active, or paused",
        });
    }
    let mut participant = ParticipantRepo::get(&transaction, event_id, user_id)?
        .ok_or_else(|| EngineError::ParticipantNotFound(user_id.to_string()))?;
    if participant.membership != Membership::Removed {
        return Err(EngineError::ParticipantNotRemoved);
    }
    // D-110: a ban keeps the person out until the host lifts the block.
    if crate::blocks::is_blocked(&transaction, event_id, user_id)? {
        return Err(EngineError::Blocked);
    }
    // D-117/D-127: before the roster lock the person returns through the
    // normal signup path. A restore must not make a no-seed signup Active,
    // because the lock would then neither count nor drop them.
    participant.membership = restored_membership(&transaction, &event, &participant)?;
    participant.updated_at = now;
    ParticipantRepo::upsert(&transaction, &participant)?;
    // A fast remove-then-restore must not deliver "you were removed" after
    // the person is back.
    DeliveryRepo::cancel_pending_for_recipient(
        &transaction,
        event_id,
        user_id,
        now,
        "the person is back in the event",
    )?;
    // The person is active again, so the outbox accepts this one message. The
    // restore time is the occurrence, so a second removal and restore still
    // sends a second message. A pre-lock return with no seed carries the
    // normal seed ask and the drop rule (D-117, R9-6).
    let seed_ask = pre_lock_seed_ask(&transaction, &event, &participant, now)?;
    let has_seed_ask = seed_ask.is_some();
    let content = match seed_ask {
        Some(ask) => format!("{RESTORED_TEXT}\n{ask}"),
        None => RESTORED_TEXT.to_string(),
    };
    enqueue_pending_once(
        &transaction,
        event_id,
        &PendingDelivery::Dm {
            user_id: user_id.to_string(),
            content,
            file_ask: has_seed_ask,
        },
        &format!("restored:{now}"),
        now,
    )?;
    // R7 participant S11: the card of the revoked turn closes, so the old due
    // and its buttons are no longer live.
    enqueue_turn_card(&transaction, event_id, user_id, now)?;
    invalidate_draft_plan(
        &transaction,
        &event,
        &participant,
        "a participant returned to the event",
        now,
    )?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Participant restored",
        Some(&participant.display_name),
        &serde_json::json!({
            "participantId": user_id,
            "before": "removed",
        })
        .to_string(),
    )?;
    commit(transaction)?;
    Ok(())
}

/// A person who left asks the host to restore them (D-107). One press raises
/// one open host decision, one audit line, and one host alert. A second press
/// while the decision is open changes nothing and returns `false`.
pub fn ask_restore(db: &Db, event_id: &str, user_id: &str, now: i64) -> Result<bool, EngineError> {
    let transaction = begin(db)?;
    let event = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if matches!(event.state, EventState::Reveal | EventState::Archived) {
        return Err(EngineError::WrongEventState {
            action: "ask for a restore",
            state: event.state,
            expected: "draft, signup, schedule review, active, or paused",
        });
    }
    let participant = ParticipantRepo::get(&transaction, event_id, user_id)?
        .ok_or_else(|| EngineError::ParticipantNotFound(user_id.to_string()))?;
    match participant.membership {
        Membership::Left => {}
        // D-058/D-125: removal is not a leave. The host adds the person back;
        // a restore ask is not available to them.
        Membership::Removed => return Err(EngineError::ParticipantRemoved),
        _ => return Err(EngineError::ParticipantLeft),
    }
    // D-110: a blocked person cannot ask to be restored.
    if crate::blocks::is_blocked(&transaction, event_id, user_id)? {
        return Err(EngineError::Blocked);
    }
    let id = format!("restore:{user_id}");
    match HostDecisionRepo::get(&transaction, &id)? {
        Some(decision) if decision.status == "open" => return Ok(false),
        Some(_) => {
            // D-127: a second ask after a decline or a cancel opens the host
            // card again. The old closed row must not swallow the ask.
            HostDecisionRepo::reopen(
                &transaction,
                &id,
                event_id,
                now,
                "the participant asked to return again",
            )?;
        }
        None => {
            HostDecisionRepo::insert(
                &transaction,
                &swap_db::HostDecisionRecord {
                    id: id.clone(),
                    event_id: event_id.to_string(),
                    assignment_id: None,
                    kind: "restore".to_string(),
                    status: "open".to_string(),
                    requested_hours: None,
                    created_at: now,
                    decided_at: None,
                    reason: Some("the participant asked to return".to_string()),
                },
            )?;
        }
    }
    // The host's Restore button reads the pending row, the same row a host
    // invite writes. The ask and the invite then end through one path.
    RestoreRepo::insert(&transaction, event_id, user_id, now)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Participant",
        "Restore asked",
        Some(&participant.display_name),
        &serde_json::json!({ "participantId": user_id, "decisionId": id }).to_string(),
    )?;
    enqueue_effect(
        &transaction,
        event_id,
        &Effect::HostAlert {
            key: format!("{NOTICE_PREFIX}restore-ask:{user_id}:{now}"),
            content: format!(
                "{} asked to return to the event. Ask them back from the participants list.",
                participant.display_name
            ),
        },
        now,
    )?;
    commit(transaction)?;
    Ok(true)
}

/// The host asks a person who left to come back. The bot sends one DM with
/// Confirm and Decline buttons. The person stays out until a confirm.
pub fn request_restore(
    db: &Db,
    event_id: &str,
    user_id: &str,
    now: i64,
) -> Result<(), EngineError> {
    let transaction = begin(db)?;
    let event = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if matches!(event.state, EventState::Reveal | EventState::Archived) {
        return Err(EngineError::WrongEventState {
            action: "restore",
            state: event.state,
            expected: "draft, signup, schedule review, active, or paused",
        });
    }
    let participant = ParticipantRepo::get(&transaction, event_id, user_id)?
        .ok_or_else(|| EngineError::ParticipantNotFound(user_id.to_string()))?;
    if participant.membership != Membership::Left {
        return Err(EngineError::ParticipantNotLeft);
    }
    // D-110/D-127: a this-event block beats a pending restore.
    if crate::blocks::is_blocked(&transaction, event_id, user_id)? {
        cancel_restore_in(
            &transaction,
            event_id,
            user_id,
            now,
            "the person is blocked",
        )?;
        commit(transaction)?;
        return Err(EngineError::Blocked);
    }
    if let Some(pending) = RestoreRepo::pending(&transaction, event_id, user_id)? {
        if now <= pending.requested_at + RESTORE_REQUEST_SECS {
            return Err(EngineError::RestorePending);
        }
        RestoreRepo::answer(&transaction, event_id, user_id, "cancelled", now)?;
        // The ask expired. Its host card must close with it, or no control
        // can remove it from Mission control.
        close_restore_decision(
            &transaction,
            event_id,
            user_id,
            "cancelled",
            now,
            "the restore request expired",
        )?;
        // The expired invite must not reach the person after its card closed
        // (D-127).
        DeliveryRepo::cancel_pending_of_kind_for_recipient(
            &transaction,
            event_id,
            user_id,
            "restore",
            now,
            "the restore request expired",
        )?;
        AuditRepo::insert(
            &transaction,
            event_id,
            now,
            "Host",
            "Restore expired",
            Some(&participant.display_name),
            &serde_json::json!({
                "participantId": user_id,
                "requestedAt": pending.requested_at,
            })
            .to_string(),
        )?;
    }
    RestoreRepo::insert(&transaction, event_id, user_id, now)?;
    enqueue_pending(
        &transaction,
        event_id,
        &PendingDelivery::Restore {
            user_id: user_id.to_string(),
            event_id: event_id.to_string(),
            issued_at: now,
        },
        now,
    )?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Restore requested",
        Some(&participant.display_name),
        &serde_json::json!({ "participantId": user_id }).to_string(),
    )?;
    commit(transaction)?;
    Ok(())
}

/// The host withdraws a restore invite that has not been answered. The
/// person stays out; a later Confirm reads the usual closed answer.
pub fn cancel_restore(db: &Db, event_id: &str, user_id: &str, now: i64) -> Result<(), EngineError> {
    let transaction = begin(db)?;
    let participant = ParticipantRepo::get(&transaction, event_id, user_id)?
        .ok_or_else(|| EngineError::ParticipantNotFound(user_id.to_string()))?;
    if RestoreRepo::pending(&transaction, event_id, user_id)?.is_none() {
        return Err(EngineError::NoPendingRestore);
    }
    RestoreRepo::answer(&transaction, event_id, user_id, "cancelled", now)?;
    close_restore_decision(
        &transaction,
        event_id,
        user_id,
        "cancelled",
        now,
        "the host withdrew the ask",
    )?;
    // A withdrawn invite must not arrive after the card closed (D-127).
    DeliveryRepo::cancel_pending_of_kind_for_recipient(
        &transaction,
        event_id,
        user_id,
        "restore",
        now,
        "the host withdrew the ask",
    )?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Restore cancelled",
        Some(&participant.display_name),
        &serde_json::json!({ "participantId": user_id }).to_string(),
    )?;
    commit(transaction)?;
    Ok(())
}

/// The person answers the restore DM. A confirm makes the person active and
/// keeps their previous readiness and role; the next round that opens gives
/// them their planned turns. A confirm in schedule review voids the draft
/// plan, because the roster changed (MSW-109). A decline keeps them out, and
/// the bot sends nothing more.
pub fn answer_restore(
    db: &Db,
    event_id: &str,
    user_id: &str,
    accept: bool,
    now: i64,
) -> Result<RestoreAnswer, EngineError> {
    let transaction = begin(db)?;
    let event = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    let mut participant = ParticipantRepo::get(&transaction, event_id, user_id)?
        .ok_or_else(|| EngineError::ParticipantNotFound(user_id.to_string()))?;
    let Some(pending) = RestoreRepo::pending(&transaction, event_id, user_id)? else {
        // The card can outlive its request after an expiry. Close it so the
        // host is not left with buttons that cannot work.
        close_restore_decision(
            &transaction,
            event_id,
            user_id,
            "cancelled",
            now,
            "the restore request is gone",
        )?;
        commit(transaction)?;
        return Err(EngineError::NoPendingRestore);
    };
    // D-110/D-127: a this-event block beats the pending restore. The block
    // cancels the ask and its DM; the person stays out.
    if crate::blocks::is_blocked(&transaction, event_id, user_id)? {
        cancel_restore_in(
            &transaction,
            event_id,
            user_id,
            now,
            "the person is blocked",
        )?;
        AuditRepo::insert(
            &transaction,
            event_id,
            now,
            "Host",
            "Restore blocked",
            Some(&participant.display_name),
            &serde_json::json!({ "participantId": user_id }).to_string(),
        )?;
        commit(transaction)?;
        return Err(EngineError::Blocked);
    }
    if now > pending.requested_at + RESTORE_REQUEST_SECS {
        RestoreRepo::answer(&transaction, event_id, user_id, "cancelled", now)?;
        close_restore_decision(
            &transaction,
            event_id,
            user_id,
            "cancelled",
            now,
            "the restore request expired",
        )?;
        DeliveryRepo::cancel_pending_of_kind_for_recipient(
            &transaction,
            event_id,
            user_id,
            "restore",
            now,
            "the restore request expired",
        )?;
        AuditRepo::insert(
            &transaction,
            event_id,
            now,
            "Participant",
            "Restore expired",
            Some(&participant.display_name),
            &serde_json::json!({
                "participantId": user_id,
                "requestedAt": pending.requested_at,
            })
            .to_string(),
        )?;
        commit(transaction)?;
        return Err(EngineError::NoPendingRestore);
    }
    if matches!(event.state, EventState::Reveal | EventState::Archived) {
        RestoreRepo::answer(&transaction, event_id, user_id, "cancelled", now)?;
        close_restore_decision(
            &transaction,
            event_id,
            user_id,
            "cancelled",
            now,
            "the event is over",
        )?;
        commit(transaction)?;
        return Err(EngineError::WrongEventState {
            action: "restore",
            state: event.state,
            expected: "draft, signup, schedule review, active, or paused",
        });
    }
    let answer = if accept {
        participant.membership = participant.membership.transition_to(restored_membership(
            &transaction,
            &event,
            &participant,
        )?)?;
        participant.updated_at = now;
        ParticipantRepo::upsert(&transaction, &participant)?;
        // A pending leave receipt or a declined answer must not reach the
        // person after the welcome. The one answer below replaces them.
        DeliveryRepo::cancel_pending_for_recipient(
            &transaction,
            event_id,
            user_id,
            now,
            "the person is back in the event",
        )?;
        // R7 participant S11: a restored person's old track card closes. The
        // turn was skipped or revoked while they were out.
        enqueue_turn_card(&transaction, event_id, user_id, now)?;
        RestoreRepo::answer(&transaction, event_id, user_id, "accepted", now)?;
        invalidate_draft_plan(
            &transaction,
            &event,
            &participant,
            "a participant returned to the event",
            now,
        )?;
        RestoreAnswer::Restored
    } else {
        RestoreRepo::answer(&transaction, event_id, user_id, "declined", now)?;
        // The invitation is answered, so it must not arrive after the answer.
        // An earlier answer that still waits in the outbox stays.
        DeliveryRepo::cancel_pending_of_kind_for_recipient(
            &transaction,
            event_id,
            user_id,
            "restore",
            now,
            "the restore request is answered",
        )?;
        RestoreAnswer::Declined
    };
    close_restore_decision(
        &transaction,
        event_id,
        user_id,
        match answer {
            RestoreAnswer::Restored => "accepted",
            RestoreAnswer::Declined => "declined",
        },
        now,
        "the restore request is answered",
    )?;
    // The ask promises one message when the host decides. A restore sends
    // one mode-aware welcome (D-124); a decline still gets one answer. The
    // request time is the occurrence, so a second cycle sends a second
    // message (D-127).
    let queue = crate::engine::parse_settings(&event)
        .is_ok_and(|settings| settings.mode == crate::settings::Mode::Queue);
    let queue_over = queue
        && matches!(
            crate::engine::queue_phase_in(&transaction, event_id, event.state, now),
            Ok(crate::engine::QueuePhase::Stopped | crate::engine::QueuePhase::Done)
        );
    let seed_ask = if answer == RestoreAnswer::Restored {
        pre_lock_seed_ask(&transaction, &event, &participant, now)?
    } else {
        None
    };
    let content = match answer {
        RestoreAnswer::Restored => match seed_ask {
            Some(ask) => format!(
                "{}\n{ask}",
                crate::restore_recovery::welcome_text(queue, queue_over)
            ),
            None => crate::restore_recovery::welcome_text(queue, queue_over).to_string(),
        },
        RestoreAnswer::Declined => {
            "You stay out of the event. The bot sends you no DMs unless the host asks you again."
                .to_string()
        }
    };
    enqueue_pending_once(
        &transaction,
        event_id,
        &PendingDelivery::RestoreAnswer {
            user_id: user_id.to_string(),
            event_id: event_id.to_string(),
            content,
        },
        &format!("restore-answer:{}:{now}", pending.requested_at),
        now,
    )?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Participant",
        match answer {
            RestoreAnswer::Restored => "Participant restored",
            RestoreAnswer::Declined => "Restore declined",
        },
        Some(&participant.display_name),
        &serde_json::json!({ "participantId": user_id }).to_string(),
    )?;
    commit(transaction)?;
    Ok(answer)
}

/// Close the open restore card of this person in this event (D-127). Every
/// terminal path of the restore flow calls it, so the host never keeps a card
/// whose request is gone.
pub(crate) fn close_restore_decision(
    conn: &Connection,
    event_id: &str,
    user_id: &str,
    status: &str,
    now: i64,
    reason: &str,
) -> Result<(), EngineError> {
    let id = format!("restore:{user_id}");
    if let Some(open) = HostDecisionRepo::open_for_key(conn, event_id, &id)? {
        HostDecisionRepo::close(conn, &open.id, status, now, reason)?;
    }
    Ok(())
}

/// A block ends the restore route in this event (D-110, D-127): the pending
/// request, its host card, and its unsent DM all go.
pub(crate) fn cancel_restore_in(
    conn: &Connection,
    event_id: &str,
    user_id: &str,
    now: i64,
    reason: &str,
) -> Result<(), EngineError> {
    RestoreRepo::answer(conn, event_id, user_id, "cancelled", now)?;
    close_restore_decision(conn, event_id, user_id, "cancelled", now, reason)?;
    DeliveryRepo::cancel_pending_for_recipient(conn, event_id, user_id, now, reason)?;
    Ok(())
}

/// The seed ask that a pre-lock restore needs. A person who returns to
/// Signup with no Round 1 track must hear the same ask that joining sends, or
/// the roster lock drops them without a chance to send a seed (D-117).
/// `None` when the ask does not apply or the seed window has passed.
fn pre_lock_seed_ask(
    conn: &Connection,
    event: &swap_db::EventRecord,
    participant: &swap_db::ParticipantRecord,
    now: i64,
) -> Result<Option<String>, EngineError> {
    if participant.membership != Membership::SignedUp {
        return Ok(None);
    }
    let Some(round) = swap_db::RoundRepo::get(conn, &event.id, 1)? else {
        return Ok(None);
    };
    if round.status != swap_core::RoundStatus::Open {
        return Ok(None);
    }
    let Some(deadline) = round.deadline_at else {
        return Ok(None);
    };
    let clock = crate::engine::deadline_clock(conn, &event.id, now)?;
    let settings = crate::engine::parse_settings(event)?;
    if deadline <= clock {
        let queue = settings.mode == crate::settings::Mode::Queue;
        return Ok(Some(format!(
            "{} passed. Send one track file in this chat; the host decides whether to add it.",
            if queue {
                "The joining deadline"
            } else {
                "The Round 1 deadline"
            }
        )));
    }
    let format_line = match settings.track_extensions().as_slice() {
        [only] => format!("Use {}.", crate::settings::format_phrase(only)),
        _ => String::new(),
    };
    Ok(Some(crate::copy::round_one_started(
        deadline + (now - clock).max(0),
        &format_line,
        settings.mode == crate::settings::Mode::Queue,
    )))
}

/// The membership that a restore gives back. Before the roster lock the
/// person returns through the normal signup path, so a signup with no Round 1
/// track is still dropped at the lock (D-117). After the lock the person is
/// active again. A fill-in keeps the active role that the host gave them.
fn restored_membership(
    conn: &Connection,
    event: &swap_db::EventRecord,
    participant: &swap_db::ParticipantRecord,
) -> Result<Membership, EngineError> {
    let pre_lock = match event.state {
        EventState::Draft | EventState::Signup => true,
        EventState::Paused => crate::engine::paused_signup_in(conn, &event.id, event.state)?,
        _ => false,
    };
    if !pre_lock || participant.role == Role::FillIn {
        return Ok(Membership::Active);
    }
    let has_seed = TrackRepo::list_for_event(conn, &event.id)?
        .iter()
        .any(|track| track.owner_id == participant.user_id);
    Ok(if has_seed {
        Membership::Seeded
    } else {
        Membership::SignedUp
    })
}

/// A returned person changes the roster, so a draft plan no longer covers it
/// (MSW-109). The host regenerates the schedule.
fn invalidate_draft_plan(
    conn: &Connection,
    event: &swap_db::EventRecord,
    participant: &swap_db::ParticipantRecord,
    reason: &str,
    now: i64,
) -> Result<(), EngineError> {
    if event.state != EventState::ScheduleReview {
        return Ok(());
    }
    let voided = match PlanRepo::latest(conn, &event.id)? {
        Some(plan) => PlanRepo::void(conn, &event.id, plan.version, now)?,
        None => false,
    };
    if !voided {
        return Ok(());
    }
    AuditRepo::insert(
        conn,
        &event.id,
        now,
        "Host",
        "Draft schedule invalidated",
        Some(&participant.display_name),
        &serde_json::json!({
            "participantId": participant.user_id,
            "reason": reason,
        })
        .to_string(),
    )?;
    enqueue_effect(
        conn,
        &event.id,
        &Effect::HostAlert {
            key: format!(
                "{NOTICE_PREFIX}restore-plan:{}:{}:{now}",
                event.id, participant.user_id
            ),
            content: "A participant returned and the draft schedule no longer covers the participants. Generate the schedule again before you start the event.".to_string(),
        },
        now,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_confirm_expires_after_15_minutes() {
        assert!(!leave_confirm_expired(Some("1000"), 1000));
        assert!(!leave_confirm_expired(
            Some("1000"),
            1000 + LEAVE_CONFIRM_SECS
        ));
        assert!(leave_confirm_expired(
            Some("1000"),
            1001 + LEAVE_CONFIRM_SECS
        ));
        assert!(leave_confirm_expired(Some("2000"), 1000));
        assert!(leave_confirm_expired(Some("soon"), 1000));
        assert!(leave_confirm_expired(None, 1000));
    }

    // scenario: The warning states every consequence
    #[test]
    fn the_warning_states_every_consequence() {
        for phrase in [
            "Work you have not sent is lost.",
            "A track you hold goes on to the next person.",
            "Your seed and past credits stay.",
            "You get the reveal message at the end.",
            "The bot sends you nothing else before that, unless you or the host asks you back.",
            "Press Confirm within 15 minutes.",
        ] {
            assert!(leave_warning(false).contains(phrase), "missing: {phrase}");
        }
    }
}
