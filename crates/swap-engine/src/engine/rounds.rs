//! Rounds: open a round, holes, round deadlines, unresolved turns, and status views.

use std::collections::{HashMap, HashSet};

use serde::Serialize;
use swap_core::{
    AssignmentStatus, EventState, HoleReason, Membership, Readiness, Role, RoundKind, RoundStatus,
    TrackState, round_hole_reason,
};
use swap_db::{
    AssignmentRecord, AssignmentRepo, AuditRepo, AvailabilityRepo, Connection, Db, DeadlineRepo,
    EventRepo, EventRoundRecord, HostDecisionRepo, ParticipantRepo, PlanAssignmentRecord, PlanRepo,
    RoundRepo, SeenRepo, TrackRepo,
};

use super::{
    EngineError, begin, commit, insert_offer, load_event, move_track, parse_settings,
    require_actor, require_state, with_actor,
};
use crate::delivery::enqueue_effect;
use crate::effects::Effect;
use crate::fill_in::is_fill_in_turn;
use crate::ids::assignment_id;
use crate::settings::Mode;
use crate::status_post;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenRoundOutcome {
    pub round: u32,
    pub offers: usize,
    pub effects: Vec<Effect>,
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
        now + settings.final_round_secs()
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
        pass_stranded_round(&transaction, event_id, previous, now)?;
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
                "{opening} {} is now due <t:{due_at}:f>. {action}",
                crate::copy::turn_name(&transaction, assignment).your_start()
            ),
            file_ask: assignment.status != AssignmentStatus::Offered,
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

/// Run the deadline work of every active event: the queue release wave,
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
    /// True while a person still holds the turn (offered, claimed, or
    /// overdue). A held turn never passes by itself: the host decides.
    pub held: bool,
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
                held: false,
            }),
            Some(_) => unresolved.push(UnresolvedTurn {
                round: round_index + 2,
                track_code: row.track_code.clone(),
                participant_id: row.participant_id.clone(),
                reason: "no final file",
                held: true,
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
    now: i64,
) -> Result<(), EngineError> {
    for turn in unresolved_turns_conn(conn, event_id, round_index)? {
        // A person still holds this turn. Passing it would end their turn
        // without a host decision (invariant 5), so it blocks instead.
        if !turn.held
            && crate::fill_in::no_fill_in_candidates(conn, event_id, &turn.track_code, round_index)?
        {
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ParticipantTurn {
    pub round_no: u32,
    pub track_code: String,
    pub status: AssignmentStatus,
    pub due_at: Option<i64>,
    /// The queue turn number that every message uses. `None` in rounds mode
    /// and for a turn that does not count (R7 participant S10).
    pub turn_no: Option<u32>,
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
    /// D-125: the live edit history of a queue with the open schedule. Each
    /// track has a stable number, never its code.
    pub queue_history: Option<Vec<QueueHistoryTrack>>,
    pub seen: usize,
    pub edited: usize,
    pub days_remaining: i64,
    pub current_offer: Option<ParticipantTurn>,
    /// MSW-299: the answer to "what now". A paused person reads the state and
    /// the way back from `/swap status`.
    pub readiness: Readiness,
}

/// One track in the queue's open-schedule history (D-125). The editors are
/// named in step order. The seed owner is not part of the history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QueueHistoryTrack {
    pub track_no: u32,
    pub editors: Vec<String>,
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
    let queue = settings.mode == Mode::Queue;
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
            turn_no: queue
                .then(|| crate::copy::queue_turn_number(&assignments, assignment))
                .flatten(),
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
                        // A cell in an opened round is a hole, not a plan.
                        swap_db::RoundRepo::get(db.conn(), event_id, cell.round + 2)
                            .ok()
                            .flatten()
                            .is_none_or(|round| round.status == RoundStatus::Planned)
                            && !assignments.iter().any(|assignment| {
                                assignment.participant_id == user_id
                                    && assignment.round == cell.round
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
    let queue_history = if open && settings.mode == Mode::Queue {
        let participants = ParticipantRepo::list_for_event(db.conn(), event_id)?;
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
        let tracks = TrackRepo::list_for_event(db.conn(), event_id)?;
        let mut history = Vec::with_capacity(tracks.len());
        for (index, track) in tracks.iter().enumerate() {
            let mut edits: Vec<&swap_db::AssignmentRecord> = assignments
                .iter()
                .filter(|assignment| {
                    assignment.track_code == track.code
                        && assignment.status == AssignmentStatus::Submitted
                })
                .collect();
            edits.sort_by_key(|assignment| (assignment.round, assignment.updated_at));
            history.push(QueueHistoryTrack {
                track_no: u32::try_from(index + 1).unwrap_or(u32::MAX),
                editors: edits
                    .into_iter()
                    .map(|assignment| name_for(&assignment.participant_id))
                    .collect(),
            });
        }
        Some(history)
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
            turn_no: queue
                .then(|| crate::copy::queue_turn_number(&assignments, assignment))
                .flatten(),
        });
    let days_remaining = EventRepo::reveal_at(db.conn(), event_id)?
        .map(|at| (at - now).max(0) / 86_400)
        .unwrap_or(0);
    Ok(swap_core::anonymity::Participant::of(
        ParticipantScheduleView {
            open,
            own,
            future,
            full,
            queue_history,
            seen,
            edited,
            days_remaining,
            current_offer,
            readiness: member.readiness,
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
