//! Pause, resume, and bot outage recovery.

use std::collections::{BTreeMap, HashMap};

use swap_core::{AssignmentStatus, EventState};
use swap_db::{
    AssignmentRecord, AssignmentRepo, AuditRepo, Connection, Db, DeliveryRepo, EventRepo,
    HostDecisionRecord, HostDecisionRepo, MetaRepo, OutageHoldRecord, OutageHoldRepo,
    OutageUndeliveredRecord, OutageUndeliveredRepo, ParticipantRepo, RoundRepo,
};
use swap_files::sha256_hex;

use super::{
    EngineError, PausedRelease, begin, begin_transition, commit, load_event, parse_settings,
    release_at_or_after,
};
use crate::delivery::{PendingDelivery, enqueue_effect};
use crate::effects::Effect;
use crate::settings::Mode;
use crate::status_post;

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
    /// The held tracks, named by their seed owners for the host (D-113).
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
pub(crate) fn outage_holds(
    conn: &Connection,
    event_id: &str,
) -> Result<Vec<(String, i64, i64)>, EngineError> {
    Ok(OutageHoldRepo::list_open(conn, event_id)?
        .into_iter()
        .map(|hold| (hold.decision_id, hold.offline_from, hold.offline_to))
        .collect())
}

pub(crate) fn is_held(holds: &[(String, i64, i64)], at: Option<i64>) -> bool {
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
        // The host card names each track by its seed owner (D-113).
        tracks.extend(
            held.iter()
                .map(|code| crate::copy::track_label(&transaction, &event.id, code)),
        );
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
        PendingDelivery::Offer { .. } => "an offer".to_string(),
        PendingDelivery::ClaimReminder { .. } => "a claim reminder".to_string(),
        PendingDelivery::Prompt { .. } | PendingDelivery::ActionPrompt { .. } => {
            "a deadline prompt".to_string()
        }
        PendingDelivery::File { .. } => "a track file".to_string(),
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
        let line = if assignment.status == AssignmentStatus::Offered {
            format!("Your offer is still open. Claim before <t:{new_claim}:f>.")
        } else {
            format!(
                "The edit deadline for {} moved to <t:{new_due}:f>. Send the file here before then.",
                crate::copy::turn_name(&transaction, &assignment).your()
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
        tracks.push(assignment.track_code.clone());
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
                file_ask: true,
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
/// bot cannot list the people it never answered. Only while joining is open
/// (R3 host #4): after that, `/swap join` refuses everyone.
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
    // R3 host #4: the note tells people to run /swap join again, so it
    // makes sense only while joining is open.
    let state = EventRepo::get(&transaction, &decision.event_id)?
        .ok_or_else(|| EngineError::EventNotFound(decision.event_id.clone()))?
        .state;
    if !matches!(state, EventState::Draft | EventState::Signup) {
        return Err(EngineError::JoiningClosed);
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

/// The time a deadline counts from. A pause stops the clock: the resume
/// shifts every open deadline by the whole pause, so every judgement during
/// the pause counts from the pause start, not from now (D-126).
pub(crate) fn deadline_clock(
    conn: &Connection,
    event_id: &str,
    now: i64,
) -> Result<i64, EngineError> {
    let paused =
        EventRepo::get(conn, event_id)?.is_some_and(|event| event.state == EventState::Paused);
    if !paused {
        return Ok(now);
    }
    Ok(MetaRepo::get(conn, &pause_key(event_id))?
        .and_then(|raw| serde_json::from_str::<PauseRecord>(&raw).ok())
        .map_or(now, |record| record.paused_at.min(now)))
}

pub(super) fn pause_key(event_id: &str) -> String {
    format!("event-pause:{event_id}")
}

/// True when the event is paused and the pause began from Signup. A paused
/// signup still takes people and seeds; a paused active event does not
/// (D-126).
pub(crate) fn paused_signup_in(
    conn: &Connection,
    event_id: &str,
    state: EventState,
) -> Result<bool, EngineError> {
    if state != EventState::Paused {
        return Ok(false);
    }
    Ok(MetaRepo::get(conn, &pause_key(event_id))?
        .and_then(|raw| serde_json::from_str::<PauseRecord>(&raw).ok())
        .is_some_and(|record| record.previous_state == EventState::Signup))
}

pub(super) fn pause_release_key(event_id: &str) -> String {
    format!("event-pause-release:{event_id}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct PauseRecord {
    paused_at: i64,
    pub(super) previous_state: EventState,
}

/// Pause the whole event (D-055, MSW-113). No offer, reminder, expiry, nudge,
/// or queue wave runs while the event is paused. The state and the pause start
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
    // R12: a queue that is already done opens its title round in the same
    // transaction, so the host cannot publish before the final editors are
    // asked. The deadline-bearing text then follows the normal resume shift.
    if next == EventState::Paused
        && parse_settings(&current)?.mode == Mode::Queue
        && super::queue::queue_done_in(&transaction, event_id, next, now)?
    {
        super::titles::start_queue_title_round_in(&transaction, event_id, now)?;
    }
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
    super::titles::shift_queue_title_deadline(&transaction, event_id, shift)?;
    shift_queue_release(&transaction, event_id, paused_at, shift, now)?;
    // D-055: every holder gets one DM with the new deadline. The card is
    // refreshed by the host command; this message is the durable record.
    let mut told = std::collections::BTreeSet::new();
    for assignment in AssignmentRepo::list_for_event(&transaction, event_id)? {
        // Only an open turn has a deadline to announce. An older submitted
        // turn must not mark the person as told.
        if !matches!(
            assignment.status,
            AssignmentStatus::Offered | AssignmentStatus::Claimed | AssignmentStatus::Overdue
        ) || !told.insert(assignment.participant_id.clone())
        {
            continue;
        }
        let turn = crate::copy::turn_name(&transaction, &assignment);
        let content = match assignment.status {
            AssignmentStatus::Claimed | AssignmentStatus::Overdue => assignment
                .due_at
                .map(|due| format!("The event resumed. {} is due <t:{due}:f>.", turn.your_start())),
            // An offer stays claimable through a pause, and the resume moved
            // its claim deadline. The old offer message keeps the old time.
            AssignmentStatus::Offered => assignment.claim_deadline_at.map(|claim| {
                format!(
                    "The event resumed. Your offer for {} is still open. Claim it by <t:{claim}:f>.",
                    turn.your()
                )
            }),
            _ => None,
        };
        if let Some(content) = content {
            enqueue_effect(
                &transaction,
                event_id,
                &Effect::Dm {
                    user_id: assignment.participant_id.clone(),
                    content,
                    file_ask: true,
                },
                now,
            )?;
        }
    }
    MetaRepo::remove(&transaction, &pause_key(event_id))?;
    EventRepo::set_state(&transaction, event_id, next, now)?;
    // A queue stopped during the pause opens its title round now, so the ask
    // and the stored deadline both name resume + 24 hours.
    if super::parse_settings(&current)?.mode == crate::settings::Mode::Queue
        && super::queue::queue_stopped_in(&transaction, event_id)?
    {
        super::titles::start_queue_title_round_in(&transaction, event_id, now)?;
    }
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

/// Move the pending queue release wall time by the pause length. The wave
/// keeps its own day key, so it still sends once (MSW-113).
fn shift_queue_release(
    conn: &Connection,
    event_id: &str,
    paused_at: i64,
    shift: i64,
    now: i64,
) -> Result<(), EngineError> {
    let event = EventRepo::get(conn, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    let settings = parse_settings(&event)?;
    if settings.mode != Mode::Queue {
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
