//! Deadlines: extensions, host decisions, expiry policy, and the deadline tick.

use swap_core::{AssignmentStatus, EventState, TrackState};
use swap_db::{
    AssignmentRecord, AssignmentRepo, AuditRepo, Connection, Db, DeadlineRepo, EventRepo,
    ExpiredPairRecord, ExpiredPairRepo, ExpiryStateRecord, ExpiryStateRepo, HostDecisionRecord,
    HostDecisionRepo, MetaRepo, ParticipantRepo, RoundRepo, SeenRepo, TrackRepo,
};

use super::{
    EngineError, begin, commit, deadline_clock, dispatch_queue_release, expired_offer_text,
    is_held, load_event, move_track, open_event_in, outage_holds, parse_settings, require_actor,
    require_open_event, skip_in, with_actor,
};
use crate::delivery::{enqueue_effect, enqueue_turn_card};
use crate::effects::{Effect, PromptAction};
use crate::fill_in::is_fill_in_turn;
use crate::settings::{EventSettings, ExtensionPolicy, Mode};
use crate::status_post;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DeadlineReport {
    pub overdue: usize,
    pub reminders: usize,
    pub decisions: usize,
    pub expired_offers: usize,
    /// Claimed queue turns that the tick resolved as seen (MSW-280).
    pub missed_edits: usize,
    /// Final editors that the tick asked to name a finished queue track
    /// (D-125).
    pub titles_asked: usize,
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
            let clock = deadline_clock(&transaction, event_id, now)?;
            let paused = EventRepo::get(&transaction, event_id)?
                .is_some_and(|event| event.state == EventState::Paused);
            enqueue_effect(
                &transaction,
                event_id,
                &Effect::Dm {
                    user_id: user_id.to_string(),
                    content: crate::copy::no_more_extensions(
                        crate::copy::turn_name(&transaction, &assignment),
                        due_at,
                        now,
                        clock,
                        paused,
                    ),
                    file_ask: true,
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
    // D-118: the first request of up to 6 hours is approved at once only when
    // the host chose that policy. By default every request asks the host.
    let auto_first = EventRepo::get(&transaction, event_id)?
        .map(|event| parse_settings(&event))
        .transpose()?
        .is_some_and(|settings| settings.extension_policy == ExtensionPolicy::AutoFirstSixHours);
    if auto_first
        && assignment.status == AssignmentStatus::Claimed
        && deadline.extension_count == 0
        && hours <= 6
    {
        let clock = deadline_clock(&transaction, event_id, now)?;
        let shift = (now - clock).max(0);
        let base = due_at.max(clock);
        let new_due = base + hours * 3_600;
        let paused = EventRepo::get(&transaction, event_id)?
            .is_some_and(|event| event.state == EventState::Paused);
        // Record what was granted: a later round move preserves it.
        if !AssignmentRepo::set_due(
            &transaction,
            &assignment.id,
            new_due,
            assignment.extension_secs + hours * 3_600,
            now,
        )? {
            return Err(EngineError::NoActiveAssignment);
        }
        // R3 M2: the new deadline gets its own reminders and, with auto-skip
        // on, its own skip time.
        DeadlineRepo::reset_reminders(&transaction, &assignment.id)?;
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
                content: crate::copy::extension_window_host_alert(hours, new_due + shift, paused),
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
                        "You have {} for {}. {}",
                        crate::copy::more_hours(hours),
                        crate::copy::turn_name(&transaction, &assignment).your(),
                        crate::copy::extension_window(new_due + shift, paused)
                    ),
                    file_ask: true,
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
                    "You asked for {}. You get a message here when the host decides.",
                    crate::copy::more_hours(hours)
                ),
                file_ask: false,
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
    // D-126/R10-1: every answer judges the window at the pause start. While
    // paused, the answer names no absolute time, because the resume moves the
    // stored deadline again.
    let clock = deadline_clock(&transaction, &decision.event_id, now)?;
    let shift = (now - clock).max(0);
    let paused = event.state == EventState::Paused;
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
                    content: crate::copy::no_more_extensions(
                        crate::copy::turn_name(&transaction, &assignment),
                        due_at,
                        now,
                        clock,
                        paused,
                    ),
                    file_ask: true,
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
        let clock = deadline_clock(&transaction, &decision.event_id, now)?;
        let new_due = due_at.max(clock) + hours * 3_600;
        // Record what was granted: a later round move preserves it.
        if !AssignmentRepo::set_due(
            &transaction,
            &assignment_id,
            new_due,
            assignment.extension_secs + hours * 3_600,
            now,
        )? {
            return Err(EngineError::NoActiveAssignment);
        }
        // R3 M2: as the host card path does, so the holder hears about the
        // new deadline and the new skip time.
        DeadlineRepo::reset_reminders(&transaction, &assignment_id)?;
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
                        "You got {} for {}. {}",
                        crate::copy::more_hours(hours),
                        crate::copy::turn_name(&transaction, &assignment).your(),
                        crate::copy::extension_window(new_due + shift, paused)
                    )
                } else {
                    format!(
                        "The host approved your extension for {}. {}",
                        crate::copy::turn_name(&transaction, &assignment).your(),
                        crate::copy::extension_window(new_due + shift, paused)
                    )
                },
                file_ask: true,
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
                if due_at > clock {
                    format!(
                        "You got no more time. Your deadline stays <t:{}:f>.",
                        due_at + shift
                    )
                } else {
                    "You got no more time. The edit deadline has passed. Send your file here now."
                        .to_string()
                }
            } else if due_at > clock {
                format!(
                    "The host said no to more time. Your deadline stays <t:{}:f>.",
                    due_at + shift
                )
            } else {
                "The host said no to more time. The edit deadline has passed. Send your file here now."
                    .to_string()
            },
            file_ask: true,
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

/// The claim reminder for one offer. The delivery worker rebuilds the text
/// at send time, so a held reminder names the deadline that the resume stored
/// (D-127).
pub(crate) fn claim_reminder_text(step: u8, deadline: i64) -> String {
    if step == 0 {
        format!(
            "Your offer is still unclaimed. Press Claim to take it, or Skip to let it go. The claim window ends at <t:{deadline}:f>."
        )
    } else {
        format!(
            "Your offer is still unclaimed. Press Claim to get the file. The offer ends <t:{deadline}:R>."
        )
    }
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
/// empty spot for the host; saying "the next person" there is false. A
/// stopped queue offers nothing again.
fn missed_track_line(
    conn: &Connection,
    event_id: &str,
    settings: &EventSettings,
) -> Result<&'static str, EngineError> {
    if settings.mode == crate::settings::Mode::Queue {
        if super::queue::queue_stopped_in(conn, event_id)? {
            Ok("The queue is stopped, so the track stays out.")
        } else {
            Ok("The track goes back to the queue.")
        }
    } else if settings.fill_in_flow == crate::settings::FillInFlow::AutoChain {
        Ok("The track goes on to its next person.")
    } else {
        Ok("The host chooses who takes the track next, or it goes on unchanged.")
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
            let clock = deadline_clock(&transaction, &assignment.event_id, now)?;
            let shift = (now - clock).max(0);
            let paused = event.state == EventState::Paused;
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
                            .max(clock + extra)
                    })
                    .unwrap_or(due_at.max(clock) + extra)
            } else {
                due_at.max(clock) + extra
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
                            "You got {hours} more {unit} for {}. {}",
                            crate::copy::turn_name(&transaction, &assignment).your(),
                            crate::copy::extension_window(new_due + shift, paused)
                        )
                    } else {
                        format!(
                            "The host gave you {hours} more {unit} for {}. {}",
                            crate::copy::turn_name(&transaction, &assignment).your(),
                            crate::copy::extension_window(new_due + shift, paused)
                        )
                    },
                    file_ask: true,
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
            let next =
                missed_track_line(&transaction, &assignment.event_id, &parse_settings(&event)?)?;
            enqueue_effect(
                &transaction,
                &assignment.event_id,
                &Effect::Dm {
                    user_id: assignment.participant_id.clone(),
                    content: if actor.is_cohost() {
                        format!(
                            "{} was marked missed. You do not need to send a file for it. {next}",
                            crate::copy::turn_name(&transaction, &assignment).your_start()
                        )
                    } else {
                        format!(
                            "The host marked {} as missed. You do not need to send a file for it. {next}",
                            crate::copy::turn_name(&transaction, &assignment).your()
                        )
                    },
                    file_ask: false,
                },
                now,
            )?;
            // R5 participant S5: a host miss or a host-card reassign closes
            // the person's card too.
            enqueue_turn_card(
                &transaction,
                &assignment.event_id,
                &assignment.participant_id,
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

/// Close one expired-offer decision from before D-117. Only "ignore" is left:
/// an expiry no longer opens a decision.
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
    // D-117: an expiry opens no new decision; a decision from before closes
    // with "ignore". Cooldown, pause, and a host re-offer are gone.
    match action {
        "ignore" => {
            HostDecisionRepo::close(&transaction, &decision.id, "addressed", now, action)?;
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

fn record_expired_pair(
    conn: &Connection,
    assignment: &AssignmentRecord,
    now: i64,
) -> Result<(), EngineError> {
    ExpiredPairRepo::record(
        conn,
        &ExpiredPairRecord {
            event_id: assignment.event_id.clone(),
            track_code: assignment.track_code.clone(),
            participant_id: assignment.participant_id.clone(),
            expiries: 1,
            last_expired_at: now,
            last_assignment_id: Some(assignment.id.clone()),
        },
    )?;
    Ok(())
}

/// The fixed expiry behaviour (D-117, D-118). The offer returns to the queue,
/// the pair comes back to this person only as a last resort, the person moves
/// down the fill-in ranking (the expiry count), and the host is told. Nothing
/// blocks the person's next offer: no cooldown, no pause, no penalty gate.
pub(crate) fn apply_expiry_policy(
    conn: &Connection,
    assignment: &AssignmentRecord,
    _settings: &EventSettings,
    now: i64,
) -> Result<(), EngineError> {
    let event_id = assignment.event_id.as_str();
    record_expired_pair(conn, assignment, now)?;
    let mut state = ExpiryStateRepo::get(conn, event_id, &assignment.participant_id)?
        .unwrap_or_else(|| ExpiryStateRecord {
            event_id: event_id.to_string(),
            participant_id: assignment.participant_id.clone(),
            updated_at: now,
            ..ExpiryStateRecord::default()
        });
    // The count only lowers the fill-in priority of the person.
    state.expiries = state.expiries.saturating_add(1);
    state.updated_at = now;
    ExpiryStateRepo::upsert(conn, &state)?;
    let name = ParticipantRepo::get(conn, event_id, &assignment.participant_id)?
        .map(|participant| participant.display_name)
        .unwrap_or_else(|| "A participant".to_string());
    enqueue_effect(
        conn,
        event_id,
        &Effect::HostAlert {
            key: format!("{}expiry:{}", crate::delivery::NOTICE_PREFIX, assignment.id),
            content: if super::queue::queue_stopped_in(conn, event_id)? {
                format!(
                    "{name} let the offer of {} expire. The queue is stopped, so the track stays out. {name} moves down the fill-in list.",
                    crate::copy::track_label(conn, event_id, &assignment.track_code)
                )
            } else {
                format!(
                    "{name} let the offer of {} expire. The track goes back to the queue, and {name} moves down the fill-in list.",
                    crate::copy::track_label(conn, event_id, &assignment.track_code)
                )
            },
        },
        now,
    )?;
    enqueue_effect(
        conn,
        event_id,
        &Effect::Dm {
            user_id: assignment.participant_id.clone(),
            content: expired_offer_text(super::queue::queue_stopped_in(conn, event_id)?),
            file_ask: false,
        },
        now,
    )?;
    Ok(())
}

pub fn tick_deadlines(db: &Db, now: i64) -> Result<DeadlineReport, EngineError> {
    let mut report = DeadlineReport::default();
    let mut first_error = None;
    for event in EventRepo::list_active(db.conn())? {
        let queue_mode = parse_settings(&event).map(|settings| settings.mode == Mode::Queue);
        let is_queue = matches!(queue_mode, Ok(true));
        let results = [
            match queue_mode {
                Ok(true) => dispatch_queue_release(db, &event.id, now).map(|_| ()),
                Ok(false) => Ok(()),
                Err(error) => Err(error),
            },
            tick_event(db, &event.id, now).map(|tick| report.add(tick)),
        ];
        for error in results.into_iter().filter_map(Result::err) {
            first_error.get_or_insert(error);
        }
        // D-125: a queue that has finished asks its final editors for a title
        // on the next tick. The ask runs once; `queue_done` is false while a
        // turn is open or a wave can still offer a track.
        if is_queue {
            match crate::engine::queue_done(db, &event.id, now) {
                Ok(true) => match crate::engine::start_queue_title_round(db, &event.id, now) {
                    Ok(outcome) => report.titles_asked += outcome.asked,
                    Err(error) => {
                        first_error.get_or_insert(error);
                    }
                },
                Ok(false) => {}
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
        status_post::refresh_quietly(db, &event.id, None, now);
    }
    // R11: a queue that finished before the pause opens its title round on
    // the next tick, so the final editors are asked even though the other
    // deadline work waits for the resume.
    for event in EventRepo::list_paused(db.conn())? {
        let is_queue = parse_settings(&event).is_ok_and(|settings| settings.mode == Mode::Queue);
        if !is_queue {
            continue;
        }
        match crate::engine::queue_done(db, &event.id, now) {
            Ok(true) => match crate::engine::start_queue_title_round(db, &event.id, now) {
                Ok(outcome) => report.titles_asked += outcome.asked,
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            },
            Ok(false) => {}
            Err(error) => {
                first_error.get_or_insert(error);
            }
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
        self.titles_asked += other.titles_asked;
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
        auto_skip_since: auto_skip_since(&transaction, event_id)?,
        round_model: EventRepo::round_model(&transaction, event_id)?,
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
            if classic_seeded || settings.mode == Mode::Queue {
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
    /// When the host turned auto-skip on after the roster lock (R3 host #3).
    auto_skip_since: Option<i64>,
    round_model: u32,
    holds: &'a [(String, i64, i64)],
    settings: &'a EventSettings,
    now: i64,
}

/// The meta key that holds when the host turned auto-skip on mid-event.
pub(crate) fn auto_skip_since_key(event_id: &str) -> String {
    format!("event.{event_id}.auto_skip_since")
}

fn auto_skip_since(conn: &Connection, event_id: &str) -> Result<Option<i64>, EngineError> {
    Ok(MetaRepo::get(conn, &auto_skip_since_key(event_id))?.and_then(|raw| raw.parse().ok()))
}

/// The time when auto-skip skips a turn with this deadline, or `None` when
/// auto-skip does not act on it (R3 S6, host #3).
pub fn auto_skip_at(db: &Db, event_id: &str, due_at: i64) -> Result<Option<i64>, EngineError> {
    auto_skip_at_in(db.conn(), event_id, due_at)
}

/// [`auto_skip_at`] on a connection, for a held row that rebuilds its text at
/// send time (R10-1).
pub(crate) fn auto_skip_at_in(
    conn: &Connection,
    event_id: &str,
    due_at: i64,
) -> Result<Option<i64>, EngineError> {
    let event = EventRepo::get(conn, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    let settings = parse_settings(&event)?;
    let since = auto_skip_since(conn, event_id)?;
    Ok(settings
        .auto_skip_grace_hours
        .filter(|_| since.is_none_or(|since| due_at >= since))
        .map(|grace| due_at + i64::from(grace) * 3_600))
}

impl EventTick<'_> {
    /// The auto-skip grace for a turn with this deadline. Auto-skip that the
    /// host turned on mid-event acts only on deadlines that pass after the
    /// change (R3 host #3). An older overdue turn stays with the host.
    fn auto_skip_grace(&self, due_at: i64) -> Option<u32> {
        self.settings
            .auto_skip_grace_hours
            .filter(|_| self.auto_skip_since.is_none_or(|since| due_at >= since))
    }

    /// Expire an open offer at its claim deadline, or send the queue claim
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
        } else if classic {
            self.offer_ladder(assignment, claim_deadline_at, report)?;
        } else if let Some(reminder_secs) = self.settings.claim_reminder_secs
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
                    content: claim_reminder_text(0, claim_deadline_at),
                    step: 0,
                },
                self.now,
            )?;
            report.reminders += 1;
        }
        Ok(())
    }

    /// The 50/80/95% reminders of an unclaimed rounds-mode offer, with Claim
    /// and Skip (R4 participant M1, REQ-DEADLINE-002). The offer ends at the
    /// round deadline. A claim resets these marks, so the edit ladder then
    /// runs its own 50/80/95 steps (R5 host M4).
    fn offer_ladder(
        &self,
        assignment: &AssignmentRecord,
        claim_deadline_at: i64,
        report: &mut DeadlineReport,
    ) -> Result<(), EngineError> {
        let total = claim_deadline_at - assignment.offered_at;
        if total <= 0 || self.now < assignment.offered_at {
            return Ok(());
        }
        let percent = ((self.now - assignment.offered_at) * 100) / total;
        let Some((step, column)) = [
            (95_u8, "reminded_95"),
            (80, "reminded_80"),
            (50, "reminded_50"),
        ]
        .into_iter()
        .find(|(step, _)| percent >= i64::from(*step)) else {
            return Ok(());
        };
        DeadlineRepo::ensure(self.conn, &assignment.id)?;
        if !DeadlineRepo::mark_reminder(self.conn, &assignment.id, column)? {
            return Ok(());
        }
        // A late tick sends only the latest step (MSW-251).
        for (_, earlier) in [(50, "reminded_50"), (80, "reminded_80")]
            .into_iter()
            .filter(|(earlier, _)| *earlier < step)
        {
            DeadlineRepo::mark_reminder(self.conn, &assignment.id, earlier)?;
        }
        enqueue_effect(
            self.conn,
            self.event_id,
            &Effect::ClaimReminder {
                user_id: assignment.participant_id.clone(),
                event_id: self.event_id.to_string(),
                assignment_id: assignment.id.clone(),
                content: claim_reminder_text(step, claim_deadline_at),
                step,
            },
            self.now,
        )?;
        report.reminders += 1;
        Ok(())
    }

    /// Resolve a claimed queue turn after the auto-skip grace (MSW-280,
    /// D-120). Seen means seen: the pair is recorded, the turn becomes a
    /// claimed skip, and the track goes back to the queue for the next holder.
    fn miss_claimed(
        &self,
        assignment: &AssignmentRecord,
        grace: u32,
        report: &mut DeadlineReport,
    ) -> Result<(), EngineError> {
        for kind in ["extension", "overdue"] {
            if let Some(open) =
                HostDecisionRepo::open_for_assignment(self.conn, &assignment.id, kind)?
            {
                HostDecisionRepo::close(
                    self.conn,
                    &open.id,
                    "addressed",
                    self.now,
                    "the auto-skip grace after the deadline passed",
                )?;
            }
        }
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
                "graceHours": grace,
            })
            .to_string(),
        )?;
        let queue_stopped = self.settings.mode == Mode::Queue
            && super::queue::queue_stopped_in(self.conn, self.event_id)?;
        enqueue_effect(
            self.conn,
            self.event_id,
            &Effect::Dm {
                user_id: assignment.participant_id.clone(),
                content: {
                    // S6, D-113: name the turn, in plain words.
                    let turn = crate::copy::turn_name(self.conn, assignment).your();
                    let missed = if queue_stopped {
                        format!(
                            "Your time on {turn} ran out. The queue is stopped, so the track stays out. You do not need to send a file."
                        )
                    } else {
                        format!(
                            "Your time on {turn} ran out, so the track goes to someone else. You do not need to send a file."
                        )
                    };
                    match self.settings.queue_claims_per_participant {
                        Some(cap) => {
                            format!(
                                "{missed} This turn counts as one of your {cap} track{}.",
                                if cap == 1 { "" } else { "s" }
                            )
                        }
                        None => missed,
                    }
                },
                file_ask: false,
            },
            self.now,
        )?;
        enqueue_effect(
            self.conn,
            self.event_id,
            &Effect::HostAlert {
                key: assignment.id.clone(),
                content: if queue_stopped {
                    format!(
                        "{} did not send {} in time. The bot passed it on {} after the deadline, as your auto-skip setting says. The queue is stopped, so the track stays out.",
                        ParticipantRepo::get(self.conn, self.event_id, &assignment.participant_id)?
                            .map(|person| person.display_name)
                            .unwrap_or_else(|| "A participant".to_string()),
                        crate::copy::track_label(self.conn, self.event_id, &assignment.track_code),
                        crate::copy::hours(i64::from(grace))
                    )
                } else {
                    format!(
                        "{} did not send {} in time. The bot passed it on {} after the deadline, as your auto-skip setting says. The queue offers it to someone else.",
                        ParticipantRepo::get(self.conn, self.event_id, &assignment.participant_id)?
                            .map(|person| person.display_name)
                            .unwrap_or_else(|| "A participant".to_string()),
                        crate::copy::track_label(self.conn, self.event_id, &assignment.track_code),
                        crate::copy::hours(i64::from(grace))
                    )
                },
            },
            self.now,
        )?;
        // R5 participant S5: close the stale card in the same transaction.
        enqueue_turn_card(
            self.conn,
            self.event_id,
            &assignment.participant_id,
            self.now,
        )?;
        report.missed_edits += 1;
        Ok(())
    }

    /// Skip one missed turn after the host's grace (D-117). The host gets a
    /// notice and the person one DM.
    fn auto_skip(
        &self,
        assignment: &AssignmentRecord,
        grace: u32,
        report: &mut DeadlineReport,
    ) -> Result<(), EngineError> {
        skip_in(
            self.conn,
            assignment,
            "the auto-skip grace after the deadline passed",
            self.now,
        )?;
        let name = ParticipantRepo::get(self.conn, self.event_id, &assignment.participant_id)?
            .map(|person| person.display_name)
            .unwrap_or_else(|| "A participant".to_string());
        AuditRepo::insert(
            self.conn,
            self.event_id,
            self.now,
            "worker",
            "Missed turn auto-skipped",
            Some(&name),
            &serde_json::json!({
                "assignmentId": assignment.id,
                "trackCode": assignment.track_code,
                "participantId": assignment.participant_id,
                "graceHours": grace,
                "reason": "The host chose to skip a missed turn after a grace period.",
            })
            .to_string(),
        )?;
        enqueue_effect(
            self.conn,
            self.event_id,
            &Effect::HostAlert {
                key: format!(
                    "{}auto-skip:{}",
                    crate::delivery::NOTICE_PREFIX,
                    assignment.id
                ),
                content: format!(
                    "{name} did not send {} in time. The bot skipped the turn {} after the deadline, as your auto-skip setting says.",
                    crate::copy::track_label(self.conn, self.event_id, &assignment.track_code),
                    crate::copy::hours(i64::from(grace))
                ),
            },
            self.now,
        )?;
        enqueue_effect(
            self.conn,
            self.event_id,
            &Effect::Dm {
                user_id: assignment.participant_id.clone(),
                content: crate::copy::auto_skipped(crate::copy::turn_name(self.conn, assignment)),
                file_ask: false,
            },
            self.now,
        )?;
        // R5 participant S5: close the stale card in the same transaction.
        enqueue_turn_card(
            self.conn,
            self.event_id,
            &assignment.participant_id,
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
            // D-117: the one host-chosen exception to invariant 5 (no silent
            // auto-advance). Only when the host set a grace, a missed claimed
            // or overdue turn is skipped that many hours after its deadline.
            // It counts as seen, like a skip after a claim. In queue mode the
            // track goes back to the queue (MSW-280, D-120).
            if let Some(grace) = self.auto_skip_grace(due_at)
                && self.now >= due_at + i64::from(grace) * 3_600
            {
                if self.settings.mode == Mode::Queue {
                    self.miss_claimed(assignment, grace, report)?;
                } else {
                    self.auto_skip(assignment, grace, report)?;
                }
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
                        "The edit deadline for {} has passed. Send your file here to finish, or press Extend for more time.",
                        crate::copy::turn_name(self.conn, assignment).your()
                    )
                } else {
                    crate::copy::no_more_extensions(
                        crate::copy::turn_name(self.conn, assignment),
                        due_at,
                        self.now,
                        self.now,
                        false,
                    )
                };
                // S6: with auto-skip on, say when the bot skips the turn.
                let content = match self.auto_skip_grace(due_at) {
                    Some(grace) => format!(
                        "{content} If no file arrives by <t:{}:F>, the bot skips this turn.",
                        due_at + i64::from(grace) * 3_600
                    ),
                    None => content,
                };
                let action = (extensions_left > 0).then(|| PromptAction::Extend {
                    assignment_id: assignment.id.clone(),
                    due_at,
                });
                let effect = match action {
                    Some(action) => Effect::Prompt {
                        user_id: assignment.participant_id.clone(),
                        event_id: self.event_id.to_string(),
                        content,
                        action: Some(action),
                        file_ask: true,
                    },
                    None => Effect::NoMoreExtensions {
                        user_id: assignment.participant_id.clone(),
                        event_id: self.event_id.to_string(),
                        assignment_id: assignment.id.clone(),
                        content,
                        file_ask: true,
                    },
                };
                enqueue_effect(self.conn, self.event_id, &effect, self.now)?;
                report.reminders += 1;
            }
            return Ok(());
        }
        let total = due_at - claimed_at;
        if total <= 0 || self.now < claimed_at {
            return Ok(());
        }
        let percent = ((self.now - claimed_at) * 100) / total;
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
        // A tick can find more than one step due: a restart or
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
        let turn = crate::copy::turn_name(self.conn, assignment);
        for (_step, column) in &pending {
            if !DeadlineRepo::mark_reminder(self.conn, &assignment.id, column)? {
                continue;
            }
            // The hour buttons disappear when the budget is used up. The
            // reminder that would offer them says why, once, and keeps no
            // action. A stale press is still refused by the engine.
            let (content, action) = if extensions_left > 0 {
                (
                    format!(
                        "{} is due <t:{due_at}:F> (<t:{due_at}:R>). Send your edited file here.",
                        turn.your_start()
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
                    crate::copy::no_more_extensions(turn, due_at, self.now, self.now, false),
                    None,
                )
            };
            enqueue_effect(
                self.conn,
                self.event_id,
                &match action {
                    Some(action) => Effect::Prompt {
                        user_id: assignment.participant_id.clone(),
                        event_id: self.event_id.to_string(),
                        content,
                        action: Some(action),
                        file_ask: true,
                    },
                    None => Effect::NoMoreExtensions {
                        user_id: assignment.participant_id.clone(),
                        event_id: self.event_id.to_string(),
                        assignment_id: assignment.id.clone(),
                        content,
                        file_ask: true,
                    },
                },
                self.now,
            )?;
            report.reminders += 1;
        }
        Ok(())
    }
}
