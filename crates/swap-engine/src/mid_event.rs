//! Host mid-event tools (MSW-246): add a person, and nudge one holder.
//!
//! A nudge is one DM for the turn that the person holds now. It is limited to
//! one for each turn in [`NUDGE_WINDOW_SECS`], so a second press inside the
//! window sends nothing. Every sent nudge writes one audit entry, and the
//! state and the outbox row commit together.

use swap_core::{AssignmentStatus, EventState, Membership, Readiness, Role};
use swap_db::{
    AssignmentRecord, AssignmentRepo, AuditRepo, EventRepo, ParticipantRecord, ParticipantRepo,
    PlanRepo,
};

use crate::delivery::{PendingDelivery, enqueue_effect, enqueue_pending};
use crate::effects::Effect;
use crate::engine::{EngineError, begin, commit, load_event, plan_lock_check};

/// One nudge for each turn in this window. A turn is one assignment.
pub const NUDGE_WINDOW_SECS: i64 = 6 * 60 * 60;

/// Why a nudge is refused. The reason is the same in the row and the command.
pub const NUDGE_NO_TURN: &str = "No turn is due now.";
pub const NUDGE_FILE_IN: &str = "The file is already in.";
pub const NUDGE_UNCLAIMED: &str = "They have not claimed the offer yet.";
pub const NUDGE_RECENT: &str = "You nudged this turn recently. One nudge for each turn.";
pub const NUDGE_CLOSED: &str = "This turn is closed.";
pub const NUDGE_LEFT: &str = "This person left the event. Ask them back first.";

/// The nudge state of one person. `allowed` is false with a reason when there
/// is nothing to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NudgeState {
    pub allowed: bool,
    pub reason: Option<&'static str>,
    /// The last nudge for this turn, in UTC seconds.
    pub last_at: Option<i64>,
}

impl NudgeState {
    fn ready(last_at: Option<i64>) -> Self {
        Self {
            allowed: true,
            reason: None,
            last_at,
        }
    }

    fn refused(reason: &'static str, last_at: Option<i64>) -> Self {
        Self {
            allowed: false,
            reason: Some(reason),
            last_at,
        }
    }
}

/// The result of one nudge command.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NudgeOutcome {
    pub sent: bool,
    pub reason: Option<&'static str>,
    pub last_at: Option<i64>,
}

impl From<NudgeState> for NudgeOutcome {
    fn from(state: NudgeState) -> Self {
        Self {
            sent: state.allowed,
            reason: state.reason,
            last_at: state.last_at,
        }
    }
}

/// The turn that the person holds now: the latest active assignment.
fn holding(
    conn: &swap_db::Connection,
    event_id: &str,
    user_id: &str,
) -> Result<Option<AssignmentRecord>, EngineError> {
    Ok(AssignmentRepo::latest_for_participant(
        conn, event_id, user_id,
    )?)
}

/// The last nudge for each assignment, from one audit scan.
fn last_nudges(
    conn: &swap_db::Connection,
    event_id: &str,
) -> Result<std::collections::HashMap<String, i64>, EngineError> {
    let mut last = std::collections::HashMap::new();
    for entry in AuditRepo::list_for_event(conn, event_id)? {
        if entry.action != "Nudge sent" {
            continue;
        }
        let Ok(detail) = serde_json::from_str::<serde_json::Value>(&entry.detail_json) else {
            continue;
        };
        let Some(id) = detail.get("assignmentId").and_then(|value| value.as_str()) else {
            continue;
        };
        let at = last.entry(id.to_string()).or_insert(entry.at);
        *at = (*at).max(entry.at);
    }
    Ok(last)
}

fn state_for(
    membership: swap_core::Membership,
    assignment: Option<&AssignmentRecord>,
    last_at: Option<i64>,
    now: i64,
) -> NudgeState {
    if matches!(
        membership,
        swap_core::Membership::Left | swap_core::Membership::Removed
    ) {
        return NudgeState::refused(NUDGE_LEFT, None);
    }
    let Some(assignment) = assignment else {
        return NudgeState::refused(NUDGE_NO_TURN, None);
    };
    match assignment.status {
        AssignmentStatus::Submitted => NudgeState::refused(NUDGE_FILE_IN, last_at),
        AssignmentStatus::Offered => NudgeState::refused(NUDGE_UNCLAIMED, last_at),
        AssignmentStatus::Claimed | AssignmentStatus::Overdue => match last_at {
            Some(at) if now < at + NUDGE_WINDOW_SECS => NudgeState::refused(NUDGE_RECENT, last_at),
            _ => NudgeState::ready(last_at),
        },
        _ => NudgeState::refused(NUDGE_CLOSED, last_at),
    }
}

/// The nudge state of every person in the event, from one audit scan.
pub fn nudge_states(
    conn: &swap_db::Connection,
    event_id: &str,
    now: i64,
) -> Result<std::collections::HashMap<String, NudgeState>, EngineError> {
    let participants = ParticipantRepo::list_for_event(conn, event_id)?;
    let mut latest: std::collections::HashMap<String, AssignmentRecord> =
        std::collections::HashMap::new();
    for assignment in AssignmentRepo::list_for_event(conn, event_id)? {
        let entry = latest
            .entry(assignment.participant_id.clone())
            .or_insert_with(|| assignment.clone());
        if (assignment.round, assignment.created_at) >= (entry.round, entry.created_at) {
            *entry = assignment;
        }
    }
    let last = last_nudges(conn, event_id)?;
    Ok(participants
        .into_iter()
        .map(|participant| {
            let assignment = latest.get(&participant.user_id);
            let last_at = assignment.and_then(|row| last.get(&row.id).copied());
            (
                participant.user_id,
                state_for(participant.membership, assignment, last_at, now),
            )
        })
        .collect())
}

/// Read the nudge state of one person without a write.
pub fn nudge_state(
    conn: &swap_db::Connection,
    event_id: &str,
    user_id: &str,
    now: i64,
) -> Result<NudgeState, EngineError> {
    let Some(participant) = ParticipantRepo::get(conn, event_id, user_id)? else {
        return Ok(NudgeState::refused(NUDGE_NO_TURN, None));
    };
    let assignment = holding(conn, event_id, user_id)?;
    let last_at = match &assignment {
        Some(row) => last_nudges(conn, event_id)?.get(&row.id).copied(),
        None => None,
    };
    Ok(state_for(
        participant.membership,
        assignment.as_ref(),
        last_at,
        now,
    ))
}

/// The one DM: what is due, when, and the one action. While the event is
/// paused, the answer names no absolute time, because the resume moves the
/// stored deadline and the resume DM names the real time (R10-1).
fn nudge_text(
    conn: &swap_db::Connection,
    event_id: &str,
    assignment: &AssignmentRecord,
    now: i64,
) -> Result<String, EngineError> {
    let track = crate::copy::turn_name(conn, assignment).your();
    let clock = crate::engine::deadline_clock(conn, event_id, now)?;
    let shift = (now - clock).max(0);
    let paused =
        EventRepo::get(conn, event_id)?.is_some_and(|event| event.state == EventState::Paused);
    Ok(match assignment.due_at {
        Some(_) if paused => format!(
            "A nudge for {track}. The event is paused, so the deadline moves with the resume. Send the file in this chat. This is the one action."
        ),
        Some(due_at) => format!(
            "A nudge for {track}. Your edited file is due <t:{}:f>. Send the file in this chat. This is the one action.",
            due_at + shift
        ),
        None => format!(
            "A nudge for {track}. Send your edited file in this chat. This is the one action."
        ),
    })
}

/// Send one nudge to a person for the turn that they hold now. A second nudge
/// inside the window sends nothing and returns the reason.
pub fn nudge(
    db: &swap_db::Db,
    event_id: &str,
    user_id: &str,
    now: i64,
) -> Result<NudgeOutcome, EngineError> {
    nudge_as(db, event_id, user_id, now, &crate::cohost::Actor::Host)
}

pub fn nudge_as(
    db: &swap_db::Db,
    event_id: &str,
    user_id: &str,
    now: i64,
    actor: &crate::cohost::Actor,
) -> Result<NudgeOutcome, EngineError> {
    let transaction = begin(db)?;
    crate::engine::require_actor(&transaction, event_id, actor, now)?;
    let state = nudge_state(&transaction, event_id, user_id, now)?;
    if !state.allowed {
        commit(transaction)?;
        return Ok(state.into());
    }
    let assignment = holding(&transaction, event_id, user_id)?
        .ok_or_else(|| EngineError::AssignmentNotFound(user_id.to_string()))?;
    enqueue_effect(
        &transaction,
        event_id,
        &Effect::Dm {
            user_id: user_id.to_string(),
            content: nudge_text(&transaction, event_id, &assignment, now)?,
            file_ask: true,
        },
        now,
    )?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        &actor.label(),
        "Nudge sent",
        Some(&assignment.track_code),
        &crate::engine::with_actor(
            serde_json::json!({
                "assignmentId": assignment.id,
                "userId": user_id,
                "round": assignment.round + 2,
                "trackCode": assignment.track_code,
                "reason": "A host sent one nudge for this turn.",
            }),
            actor,
        ),
    )?;
    commit(transaction)?;
    Ok(NudgeOutcome {
        sent: true,
        reason: None,
        last_at: Some(now),
    })
}

/// End one overdue turn and open its slot for a new editor (MSW-281). The host
/// card says "Reassign": the track does not pass unchanged, it waits for the
/// person that the host picks in the app.
pub fn reassign_turn(
    db: &swap_db::Db,
    event_id: &str,
    assignment_id: &str,
    now: i64,
) -> Result<(), EngineError> {
    crate::engine::decide_deadline_as(
        db,
        assignment_id,
        "missed",
        0,
        "the host reassigned the turn",
        now,
        &crate::cohost::Actor::Host,
    )?;
    let assignment = AssignmentRepo::get(db.conn(), assignment_id)?
        .ok_or_else(|| EngineError::AssignmentNotFound(assignment_id.to_string()))?;
    let transaction = begin(db)?;
    crate::fill_in_chain::reassign_after_miss(&transaction, event_id, &assignment, now)?;
    commit(transaction)?;
    Ok(())
}

/// The phase that the welcome names (MSW-260): the round that is open, or the
/// state between rounds. A person added before the start reads that it has not
/// started, because it has not. D-125: a running queue never reads as "no
/// round is open".
fn phase_text(
    state: EventState,
    open: Option<&swap_db::EventRoundRecord>,
    queue: bool,
    queue_phase: Option<crate::engine::QueuePhase>,
) -> String {
    let text = match (open, state) {
        (Some(round), _) if round.kind == swap_core::RoundKind::Exchange => {
            format!(
                "The swap has already started: Round {} is open.",
                round.round_no
            )
        }
        // D-116: Round 1 is a normal round; the queue calls it joining.
        (Some(_), _) if queue => "The swap has already started: joining is open.".to_string(),
        (Some(round), _) => format!(
            "The swap has already started: Round {} is open.",
            round.round_no
        ),
        // R4 participant S7: Round 1 already ran (D-116); the queue has no
        // schedule and no rounds.
        (None, EventState::ScheduleReview) if queue => {
            "Joining is closed. The host starts the queue soon.".to_string()
        }
        (None, EventState::ScheduleReview) => {
            "Round 1 is closed. The host is building the schedule.".to_string()
        }
        (None, EventState::Active) if queue => crate::copy::queue_phase_text(
            queue_phase.unwrap_or(crate::engine::QueuePhase::Running),
            "The queue is running.",
        )
        .to_string(),
        (None, EventState::Paused) if queue => crate::copy::queue_phase_text(
            queue_phase.unwrap_or(crate::engine::QueuePhase::Running),
            "The swap has already started. It is paused now.",
        )
        .to_string(),
        (None, EventState::Paused) => {
            "The swap has already started. It is paused between rounds now.".to_string()
        }
        (None, _) => "The swap has already started. No round is open now.".to_string(),
    };
    // An open round would otherwise hide the pause from a new fill-in.
    if state == EventState::Paused && open.is_some() {
        format!("{text} The swap is paused now.")
    } else {
        text
    }
}

/// Queue the welcome for a person that the host adds (MSW-260). The message is
/// the join DM that a signup gets: the event name, the derived maximum, the one
/// change path, and the starter pack with its three steps. The person joins as
/// a fill-in with no seed, so nothing asks them for one. One join DM and one
/// pack, on the same outbox keys as a signup, so a retry sends nothing. A person
/// who left or was removed gets nothing.
pub fn welcome_fill_in(
    conn: &swap_db::Connection,
    event_id: &str,
    user_id: &str,
    now: i64,
) -> Result<(), EngineError> {
    let event = swap_db::EventRepo::get(conn, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    let settings = crate::engine::parse_settings(&event)?;
    let open = swap_db::RoundRepo::open_for_event(conn, event_id)?;
    let pack = crate::engine::event_pack(conn, event_id)?;
    let queue = settings.mode == crate::settings::Mode::Queue;
    let tracks = swap_db::TrackRepo::list_for_event(conn, event_id)?.len();
    // D-125: the welcome names the real queue cap, never the rounds bound.
    // A fill-in is outside the plan, so the host's cap is the one that holds.
    let maximum = if queue {
        crate::preferences::queue_claim_cap(&settings, tracks)
    } else {
        Some(
            swap_db::ParticipantRepo::get(conn, event_id, user_id)?
                .map(|person| person.max_handoffs)
                .unwrap_or_else(|| crate::preferences::maximum_tracks(&settings)),
        )
    };
    let queue_phase = queue
        .then(|| crate::engine::queue_phase_in(conn, event_id, event.state, now))
        .transpose()?;
    let content = crate::delivery::fill_in_welcome(
        &event.name,
        maximum,
        &phase_text(event.state, open.as_ref(), queue, queue_phase),
        pack.is_some(),
        settings.schedule_visibility.as_deref() == Some("Open"),
        queue && settings.queue_claims_per_participant.is_none(),
    );
    enqueue_pending(
        conn,
        event_id,
        &PendingDelivery::Dm {
            user_id: user_id.to_string(),
            content,
            file_ask: false,
        },
        now,
    )?;
    if let Some(pack) = pack {
        let filename = crate::engine::delivered_pack_name(conn, &event, user_id, &pack.filename)?;
        enqueue_pending(
            conn,
            event_id,
            &PendingDelivery::Pack {
                user_id: user_id.to_string(),
                filename: filename.clone(),
                sha256: pack.sha256.clone(),
                caption: crate::engine::fill_in_pack_caption(
                    &filename,
                    &settings.track_extensions(),
                ),
            },
            now,
        )?;
    }
    Ok(())
}

/// The welcome for a person the host adds before the roster lock. The seed
/// ask waits until Round 1 opens, so a Draft add does not promise a round that
/// is not open.
pub fn welcome_signed_up(
    conn: &swap_db::Connection,
    event_id: &str,
    user_id: &str,
    now: i64,
) -> Result<(), EngineError> {
    let event = swap_db::EventRepo::get(conn, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    let settings = crate::engine::parse_settings(&event)?;
    let round = swap_db::RoundRepo::get(conn, event_id, 1)?;
    let open = round
        .as_ref()
        .is_some_and(|row| row.status == swap_core::RoundStatus::Open);
    let pack = crate::engine::event_pack(conn, event_id)?;
    let rules = crate::copy::join_rules(settings.schedule_visibility.as_deref() == Some("Open"));
    let extensions = settings.track_extensions();
    let seed = match extensions.as_slice() {
        [only] => format!("one track you made (.{only})"),
        _ => format!(
            "one track you made ({})",
            crate::copy::format_list(&extensions)
        ),
    };
    // D-126: a paused signup shows the deadline as it will stand after the
    // resume, and the drop rule names the step that closes.
    let clock = crate::engine::deadline_clock(conn, event_id, now)?;
    let shift = (now - clock).max(0);
    let drop = crate::copy::drop_rule(settings.mode == crate::settings::Mode::Queue);
    let deadline_at = round.as_ref().and_then(|row| row.deadline_at);
    let ask = if open {
        let deadline = deadline_at
            .map(|at| {
                if at <= clock {
                    format!(
                        " The {} passed; a seed you send now waits for the host.",
                        crate::copy::first_deadline(settings.mode == crate::settings::Mode::Queue)
                    )
                } else {
                    format!(" before <t:{}:f>", at + shift)
                }
            })
            .unwrap_or_default();
        // The pack caption carries these when a pack is sent.
        let working = if pack.is_none() {
            format!(
                " Use a tracker such as OpenMPT (free, openmpt.org). {}",
                crate::copy::LINK_TIP
            )
        } else {
            String::new()
        };
        format!(
            "The host added you to the swap. Send one seed file here{deadline}; your seed is {seed}. {} {drop}{working}\n{}",
            crate::copy::NAME_RULE,
            rules
        )
    } else {
        format!(
            "The host added you to the swap. {} Wait for the host. {drop}\n{}",
            if settings.mode == crate::settings::Mode::Queue {
                "Joining has not opened yet."
            } else {
                "Round 1 has not started yet."
            },
            rules
        )
    };
    enqueue_pending(
        conn,
        event_id,
        &PendingDelivery::Dm {
            user_id: user_id.to_string(),
            content: ask,
            file_ask: true,
        },
        now,
    )?;
    if open && let Some(pack) = pack {
        let filename = crate::engine::delivered_pack_name(conn, &event, user_id, &pack.filename)?;
        enqueue_pending(
            conn,
            event_id,
            &PendingDelivery::Pack {
                user_id: user_id.to_string(),
                sha256: pack.sha256.clone(),
                caption: crate::engine::pack_caption(
                    &filename,
                    deadline_at.map(|at| at + shift).unwrap_or(now),
                    now,
                    &extensions,
                ),
                filename,
            },
            now,
        )?;
    }
    Ok(())
}

/// Add one person for the rounds that have not opened (MSW-246, MSW-117).
/// The host app and a co-host use the same command. The timezone is the event
/// zone, because the app already knows it (D-077).
pub fn add_person_as(
    db: &swap_db::Db,
    event_id: &str,
    user_id: &str,
    display_name: &str,
    timezone: &str,
    now: i64,
    actor: &crate::cohost::Actor,
) -> Result<(), EngineError> {
    let event = load_event(db, event_id)?;
    if !matches!(
        event.state,
        EventState::ScheduleReview | EventState::Active | EventState::Paused
    ) {
        return Err(EngineError::PersonCannotJoin(
            "The participants are fixed in this event state.".to_string(),
        ));
    }
    let name = display_name.trim().to_string();
    if name.is_empty() {
        return Err(EngineError::PersonCannotJoin(
            "The person needs a name.".to_string(),
        ));
    }
    // D-110: the host lifts the block before adding the person.
    if crate::blocks::is_blocked(db.conn(), event_id, user_id)? {
        return Err(EngineError::PersonCannotJoin(format!(
            "{name} is on the block list. Unblock them in Settings first."
        )));
    }
    if let Some(existing) = ParticipantRepo::get(db.conn(), event_id, user_id)? {
        // A person who left or was removed gets no welcome (MSW-260).
        let reason = match existing.membership {
            Membership::Left => format!("{name} left this event. Ask them back first."),
            Membership::Removed => format!("The host removed {name}. Ask them back first."),
            _ => format!("{name} is already in this event."),
        };
        return Err(EngineError::PersonCannotJoin(reason));
    }
    let transaction = begin(db)?;
    crate::engine::require_actor(&transaction, event_id, actor, now)?;
    ParticipantRepo::upsert(
        &transaction,
        &ParticipantRecord {
            event_id: event_id.to_string(),
            user_id: user_id.to_string(),
            display_name: name.clone(),
            role: Role::FillIn,
            membership: Membership::Active,
            readiness: Readiness::Ready,
            timezone: timezone.to_string(),
            max_handoffs: 20,
            created_at: now,
            updated_at: now,
        },
    )?;
    if let Some(block) = plan_lock_check(db, event_id)? {
        return Err(EngineError::PersonCannotJoin(format!(
            "The current plan cannot take {name}. {block}"
        )));
    }
    let voided = if event.state == EventState::ScheduleReview {
        match PlanRepo::latest(&transaction, event_id)? {
            Some(plan) => PlanRepo::void(&transaction, event_id, plan.version, now)?,
            None => false,
        }
    } else {
        false
    };
    let start_round = AssignmentRepo::list_for_event(&transaction, event_id)?
        .iter()
        .map(|assignment| assignment.round + 2)
        .max()
        .unwrap_or(2);
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        &actor.label(),
        "Participant added",
        Some(&name),
        &crate::engine::with_actor(
            serde_json::json!({
                "userId": user_id,
                "startRound": start_round,
                "draftVoided": voided,
                "reason": "A host added a person for the rounds that have not opened.",
            }),
            actor,
        ),
    )?;
    if voided {
        AuditRepo::insert(
            &transaction,
            event_id,
            now,
            &actor.label(),
            "Draft schedule invalidated",
            Some(&name),
            &crate::engine::with_actor(
                serde_json::json!({
                    "participantId": user_id,
                    "reason": "a host added a person to the event",
                }),
                actor,
            ),
        )?;
    }
    // MSW-260: the person's first contact is the welcome, not an offer for a
    // track nobody told them about.
    welcome_fill_in(&transaction, event_id, user_id, now)?;
    commit(transaction)?;
    Ok(())
}

/// Nudge every person who needs it. Returns how many DMs were queued.
pub fn nudge_needing(db: &swap_db::Db, event_id: &str, now: i64) -> Result<usize, EngineError> {
    let participants = ParticipantRepo::list_for_event(db.conn(), event_id)?;
    let mut sent = 0;
    for participant in participants {
        if participant.membership != swap_core::Membership::Active {
            continue;
        }
        if nudge(db, event_id, &participant.user_id, now)?.sent {
            sent += 1;
        }
    }
    Ok(sent)
}

#[cfg(test)]
mod tests {
    use super::*;
    use swap_core::{EventState, Membership, Readiness, Role};
    use swap_db::{
        AssignmentRecord, Db, EventRecord, EventRepo, ParticipantRecord, ParticipantRepo,
    };

    // R4 participant S7: a fill-in added during schedule review reads that
    // Round 1 is closed, not that the swap has not started.
    #[test]
    fn the_welcome_phase_follows_the_mode() {
        let review = phase_text(EventState::ScheduleReview, None, false, None);
        assert_eq!(
            review,
            "Round 1 is closed. The host is building the schedule."
        );
        let queue = phase_text(EventState::ScheduleReview, None, true, None);
        assert!(!queue.contains("schedule"), "{queue}");
        assert!(!phase_text(EventState::Paused, None, true, None).contains("rounds"));
        // D-125: a running queue never reads as "No round is open now".
        let running = phase_text(
            EventState::Active,
            None,
            true,
            Some(crate::engine::QueuePhase::Running),
        );
        assert_eq!(running, "The queue is running.");
    }

    fn event(db: &Db) {
        EventRepo::insert(
            db.conn(),
            &EventRecord {
                id: "evt".to_string(),
                name: "Nudge test".to_string(),
                state: EventState::Active,
                seed: 42,
                settings_json: "{}".to_string(),
                created_at: 100,
                updated_at: 100,
            },
        )
        .unwrap();
        for (id, name) in [
            ("u-mira", "Mira"),
            ("u-bo", "Bo"),
            ("u-owner1", "Owner 1"),
            ("u-owner2", "Owner 2"),
        ] {
            ParticipantRepo::upsert(
                db.conn(),
                &ParticipantRecord {
                    event_id: "evt".to_string(),
                    user_id: id.to_string(),
                    display_name: name.to_string(),
                    role: Role::Participant,
                    membership: Membership::Active,
                    readiness: Readiness::Ready,
                    timezone: "UTC".to_string(),
                    max_handoffs: 20,
                    created_at: 100,
                    updated_at: 100,
                },
            )
            .unwrap();
        }
        for (code, owner) in [("S7F3A", "u-owner1"), ("S8B4C", "u-owner2")] {
            swap_db::TrackRepo::insert(
                db.conn(),
                &swap_db::TrackRecord {
                    event_id: "evt".to_string(),
                    code: code.to_string(),
                    owner_id: owner.to_string(),
                    state: swap_core::TrackState::Seeded,
                    created_at: 100,
                },
            )
            .unwrap();
        }
    }

    /// An event that a person can be added to mid-event (MSW-260): a pack, a
    /// maximum, and Round 2 open.
    fn welcome_fixture(db: &Db) {
        EventRepo::insert(
            db.conn(),
            &EventRecord {
                id: "evt".to_string(),
                name: "Welcome Swap".to_string(),
                state: EventState::Active,
                seed: 42,
                settings_json: serde_json::to_string(&crate::settings::EventSettings {
                    rounds: Some(4),
                    ..Default::default()
                })
                .unwrap(),
                created_at: 100,
                updated_at: 100,
            },
        )
        .unwrap();
        swap_db::PackRepo::insert(
            db.conn(),
            &swap_db::PackRecord {
                id: "pack1".to_string(),
                event_id: "evt".to_string(),
                filename: "pack.zip".to_string(),
                sha256: "a".repeat(64),
                size: 10,
                storage_path: "pack1".to_string(),
                created_at: 100,
                locked_at: None,
            },
        )
        .unwrap();
        swap_db::RoundRepo::insert(
            db.conn(),
            &swap_db::EventRoundRecord {
                event_id: "evt".to_string(),
                round_no: 2,
                kind: swap_core::RoundKind::Exchange,
                status: swap_core::RoundStatus::Open,
                opened_at: Some(100),
                closed_at: None,
                deadline_at: Some(2_000),
                original_deadline_at: Some(2_000),
                final_round: false,
                deadline_moves: 0,
            },
        )
        .unwrap();
        for (id, name) in [("u-mira", "Mira"), ("u-bo", "Bo")] {
            ParticipantRepo::upsert(
                db.conn(),
                &ParticipantRecord {
                    event_id: "evt".to_string(),
                    user_id: id.to_string(),
                    display_name: name.to_string(),
                    role: Role::Participant,
                    membership: Membership::Active,
                    readiness: Readiness::Ready,
                    timezone: "UTC".to_string(),
                    max_handoffs: 20,
                    created_at: 100,
                    updated_at: 100,
                },
            )
            .unwrap();
        }
    }

    /// The text of every pending message of one kind, decoded from the outbox.
    fn pending_text(db: &Db, kind: &str) -> Vec<String> {
        swap_db::DeliveryRepo::pending_of_kind(db.conn(), kind, 10)
            .unwrap()
            .into_iter()
            .map(|row| match PendingDelivery::decode(&row.payload).unwrap() {
                PendingDelivery::Dm { content, .. } => content,
                PendingDelivery::Pack { caption, .. } => caption,
                other => panic!("unexpected delivery {other:?}"),
            })
            .collect()
    }

    #[test]
    fn an_added_person_gets_one_welcome_with_the_pack() {
        let db = Db::open_in_memory().unwrap();
        welcome_fixture(&db);
        add_person_as(
            &db,
            "evt",
            "u-new",
            "Mira N",
            "UTC",
            1_000,
            &crate::cohost::Actor::Host,
        )
        .unwrap();
        let dms = pending_text(&db, "dm");
        assert_eq!(dms.len(), 1, "{dms:?}");
        let text = &dms[0];
        assert!(text.starts_with("Welcome Swap: "), "{text}");
        assert!(
            text.contains("You will edit up to 20 tracks. The host sets this number."),
            "{text}"
        );
        assert!(text.contains("You are a fill-in."), "{text}");
        assert!(text.contains("Do not send a seed"), "{text}");
        assert!(
            text.contains("your name stays secret from other participants until the reveal"),
            "{text}"
        );
        assert!(!text.contains("the host links it"), "{text}");
        assert!(text.contains("Round 2 is open"), "{text}");
        let packs = pending_text(&db, "pack");
        assert_eq!(packs.len(), 1, "{packs:?}");
        let caption = &packs[0];
        for step in [
            "Use a tracker such as OpenMPT",
            "A tracker is a music app",
            "\n1. ",
            "\n2. ",
            "\n3. ",
            "when your track arrives",
        ] {
            assert!(caption.contains(step), "{caption}");
        }
        // They have no seed, so nothing asks for one.
        assert!(!caption.contains("seed"), "{caption}");
    }

    #[test]
    fn a_retry_of_the_add_sends_nothing() {
        let db = Db::open_in_memory().unwrap();
        welcome_fixture(&db);
        add_person_as(
            &db,
            "evt",
            "u-new",
            "Mira N",
            "UTC",
            1_000,
            &crate::cohost::Actor::Host,
        )
        .unwrap();
        assert!(
            add_person_as(
                &db,
                "evt",
                "u-new",
                "Mira N",
                "UTC",
                1_001,
                &crate::cohost::Actor::Host,
            )
            .is_err()
        );
        // A rerun of the welcome is one row per key, whatever the clock says.
        welcome_fill_in(db.conn(), "evt", "u-new", 1_002).unwrap();
        assert_eq!(pending_text(&db, "dm").len(), 1);
        assert_eq!(pending_text(&db, "pack").len(), 1);
    }

    #[test]
    fn a_removed_person_gets_no_welcome() {
        let db = Db::open_in_memory().unwrap();
        welcome_fixture(&db);
        for (membership, name) in [(Membership::Removed, "Removed"), (Membership::Left, "Left")] {
            ParticipantRepo::upsert(
                db.conn(),
                &ParticipantRecord {
                    event_id: "evt".to_string(),
                    user_id: format!("u-{}", name.to_lowercase()),
                    display_name: name.to_string(),
                    role: Role::FillIn,
                    membership,
                    readiness: Readiness::Ready,
                    timezone: "UTC".to_string(),
                    max_handoffs: 20,
                    created_at: 100,
                    updated_at: 100,
                },
            )
            .unwrap();
        }
        for user in ["u-removed", "u-left"] {
            assert!(
                add_person_as(
                    &db,
                    "evt",
                    user,
                    "Someone",
                    "UTC",
                    1_000,
                    &crate::cohost::Actor::Host,
                )
                .is_err()
            );
            // The outbox refuses the same person too (D-051).
            welcome_fill_in(db.conn(), "evt", user, 1_000).unwrap();
        }
        assert!(pending_text(&db, "dm").is_empty());
        assert!(pending_text(&db, "pack").is_empty());
    }

    #[test]
    fn the_welcome_names_no_control_that_does_not_exist() {
        let text = crate::delivery::fill_in_welcome(
            "Welcome Swap",
            Some(4),
            "The swap has already started: Round 2 is open.",
            true,
            false,
            false,
        );
        for banned in ["time button", "handoff", "assignment", "roster"] {
            assert!(!text.to_lowercase().contains(banned), "{banned}: {text}");
        }
    }

    #[test]
    fn the_fill_in_welcome_names_the_queue_cap() {
        let db = Db::open_in_memory().unwrap();
        EventRepo::insert(
            db.conn(),
            &EventRecord {
                id: "evt".to_string(),
                name: "Queue Welcome".to_string(),
                state: EventState::Active,
                seed: 42,
                settings_json: serde_json::to_string(&crate::settings::EventSettings {
                    mode: crate::settings::Mode::Queue,
                    queue_claims_per_participant: Some(2),
                    ..Default::default()
                })
                .unwrap(),
                created_at: 100,
                updated_at: 100,
            },
        )
        .unwrap();
        for (code, owner) in [("S7F3A", "u-owner1"), ("S8B4C", "u-owner2")] {
            swap_db::TrackRepo::insert(
                db.conn(),
                &swap_db::TrackRecord {
                    event_id: "evt".to_string(),
                    code: code.to_string(),
                    owner_id: owner.to_string(),
                    state: swap_core::TrackState::Seeded,
                    created_at: 100,
                },
            )
            .unwrap();
            ParticipantRepo::upsert(
                db.conn(),
                &ParticipantRecord {
                    event_id: "evt".to_string(),
                    user_id: owner.to_string(),
                    display_name: owner.to_string(),
                    role: Role::Participant,
                    membership: Membership::Active,
                    readiness: Readiness::Ready,
                    timezone: "UTC".to_string(),
                    max_handoffs: 20,
                    created_at: 100,
                    updated_at: 100,
                },
            )
            .unwrap();
        }
        welcome_fill_in(db.conn(), "evt", "u-new", 1_000).unwrap();
        let text = pending_text(&db, "dm").join("\n");
        assert!(text.contains("You will edit up to 2 tracks."), "{text}");
        assert!(!text.contains("No round is open now"), "{text}");
        assert!(text.contains("The queue is running."), "{text}");
    }

    fn assignment(db: &Db, id: &str, user: &str, status: AssignmentStatus) {
        AssignmentRepo::insert(
            db.conn(),
            &AssignmentRecord {
                id: id.to_string(),
                event_id: "evt".to_string(),
                track_code: if id == "a1" { "S7F3A" } else { "S8B4C" }.to_string(),
                participant_id: user.to_string(),
                round: 1,
                status,
                offered_at: 100,
                claimed_at: None,
                due_at: Some(2_000),
                submitted_at: None,
                created_at: 100,
                updated_at: 100,
                extension_secs: 0,
                claim_deadline_at: None,
                late_by_host: false,
            },
        )
        .unwrap();
    }

    #[test]
    fn a_person_without_a_turn_has_nothing_to_nudge() {
        let db = Db::open_in_memory().unwrap();
        event(&db);
        let state = nudge_state(db.conn(), "evt", "u-mira", 1_000).unwrap();
        assert!(!state.allowed);
        assert_eq!(state.reason, Some(NUDGE_NO_TURN));
        assert!(!nudge(&db, "evt", "u-mira", 1_000).unwrap().sent);
    }

    #[test]
    fn a_submitted_turn_has_nothing_to_nudge() {
        let db = Db::open_in_memory().unwrap();
        event(&db);
        assignment(&db, "a1", "u-mira", AssignmentStatus::Submitted);
        assert_eq!(
            nudge_state(db.conn(), "evt", "u-mira", 1_000)
                .unwrap()
                .reason,
            Some(NUDGE_FILE_IN)
        );
    }

    #[test]
    fn an_offer_is_not_a_turn_to_nudge() {
        let db = Db::open_in_memory().unwrap();
        event(&db);
        assignment(&db, "a1", "u-mira", AssignmentStatus::Offered);
        let state = nudge_state(db.conn(), "evt", "u-mira", 1_000).unwrap();
        assert!(!state.allowed);
        assert_eq!(state.reason, Some(NUDGE_UNCLAIMED));
    }

    #[test]
    fn one_nudge_for_each_turn_in_the_window() {
        let db = Db::open_in_memory().unwrap();
        event(&db);
        assignment(&db, "a1", "u-mira", AssignmentStatus::Claimed);
        assert!(nudge(&db, "evt", "u-mira", 1_000).unwrap().sent);
        // The audit records the nudge, so a later read sees it.
        assert_eq!(
            nudge_state(db.conn(), "evt", "u-mira", 1_001)
                .unwrap()
                .last_at,
            Some(1_000)
        );
        let second = nudge(&db, "evt", "u-mira", 1_001).unwrap();
        assert!(!second.sent);
        assert_eq!(second.reason, Some(NUDGE_RECENT));
        // After the window the person can get one more nudge for this turn.
        assert!(
            nudge(&db, "evt", "u-mira", 1_000 + NUDGE_WINDOW_SECS)
                .unwrap()
                .sent
        );
        let audits: Vec<_> = AuditRepo::list_for_event(db.conn(), "evt")
            .unwrap()
            .into_iter()
            .filter(|entry| entry.action == "Nudge sent")
            .collect();
        assert_eq!(audits.len(), 2);
    }

    #[test]
    fn a_nudge_queues_one_dm_with_the_due_time_and_the_file() {
        let db = Db::open_in_memory().unwrap();
        event(&db);
        assignment(&db, "a1", "u-mira", AssignmentStatus::Claimed);
        nudge(&db, "evt", "u-mira", 1_000).unwrap();
        let pending = swap_db::DeliveryRepo::pending(db.conn(), 10).unwrap();
        assert_eq!(pending.len(), 1);
        let payload = String::from_utf8(pending[0].payload.clone()).unwrap();
        assert!(!payload.contains("S7F3A"), "{payload}");
        assert!(payload.contains("your Round"), "{payload}");
        assert!(payload.contains("<t:2000:f>"), "{payload}");
        assert!(payload.contains("Send the file"), "{payload}");
    }

    #[test]
    fn a_bulk_nudge_counts_only_the_people_who_need_one() {
        let db = Db::open_in_memory().unwrap();
        event(&db);
        assignment(&db, "a1", "u-mira", AssignmentStatus::Claimed);
        assignment(&db, "a2", "u-bo", AssignmentStatus::Submitted);
        assert_eq!(nudge_needing(&db, "evt", 1_000).unwrap(), 1);
        assert_eq!(nudge_needing(&db, "evt", 1_001).unwrap(), 0);
    }
}
