//! Change the settings of the current event (MSW-202).
//!
//! Setup edits the current event. Before the roster lock every setting can
//! change. After the lock only the fields that keep the plan, the people, and
//! the stored files valid can change. Each changed field writes one audit
//! entry. The command refuses a change that would break stored data.

use std::collections::BTreeMap;

use swap_core::{EventState, RoundKind, RoundStatus};
use swap_db::{AuditRepo, Connection, EventRepo, FileRepo, PlanRepo, RoundRepo, TrackRepo};

use crate::engine::{EngineError, begin_transition, commit, parse_settings};
use crate::settings::{EventSettings, ExtensionPolicy, FillInFlow, Mode};
use crate::status_post;

/// When the settings of an event lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsLock {
    /// Draft and signup. Every setting changes.
    Open,
    /// Schedule review, active, or paused. Only the safe subset changes.
    RosterLocked,
    /// Reveal or archived. No setting changes.
    Revealed,
}

impl SettingsLock {
    pub fn of(state: EventState) -> Self {
        match state {
            EventState::Draft | EventState::Signup => Self::Open,
            EventState::ScheduleReview | EventState::Active | EventState::Paused => {
                Self::RosterLocked
            }
            EventState::Reveal | EventState::Archived => Self::Revealed,
        }
    }

    /// The plain phrase that says when the settings locked: the step the
    /// host closed (D-122).
    pub fn when(self, mode: Mode) -> Option<&'static str> {
        match self {
            Self::Open => None,
            Self::RosterLocked => Some(match mode {
                Mode::Classic => "after Round 1 closes",
                Mode::Queue => "after joining closes",
            }),
            Self::Revealed => Some("after the reveal"),
        }
    }
}

/// The fields that stay editable after the roster lock. A round length
/// applies to the rounds that are not open (MSW-114). The final round length
/// applies while the final round is not open. The extension policy acts on
/// later requests only. Auto-skip turned on after the lock acts only on the
/// deadlines that pass after the change (D-118, R3 host #3). The queue claim
/// window stays editable until the queue starts (D-033, R7 host M4); the
/// state check in `update_event_settings` enforces the start.
pub const EDITABLE_AFTER_LOCK: &[&str] = &[
    "round_length",
    "final_round_length",
    "claim_window",
    "extension_policy",
    "auto_skip",
];

/// Every editable field, with the noun that the refusal uses. The key is the
/// stable name in the audit detail and in the setup DTO.
const FIELDS: &[(&str, &str)] = &[
    ("name", "The event name"),
    ("mode", "The mode"),
    ("rounds", "The rounds"),
    ("claim_window", "The claim window"),
    ("round_length", "The round length"),
    ("final_round_length", "The final round length"),
    ("allowlist", "The allowlist"),
    ("group_mode", "The group mode"),
    ("group_count", "The group count"),
    ("group_size", "The group size"),
    ("rotation", "The rotation"),
    ("schedule_visibility", "The schedule visibility"),
    ("handoff_policy", "The participation"),
    ("claim_cap", "The claim cap"),
    ("release_time", "The release time"),
    ("host_timezone", "The host time zone"),
    ("claim_reminder", "The claim reminder"),
    ("extension_policy", "The extension policy"),
    ("auto_skip", "The auto-skip grace"),
    ("fill_in_window", "The fill-in edit window"),
    ("fill_in_claim_window", "The fill-in claim window"),
    ("fill_in_flow", "The fill-in flow"),
    ("status_post", "The status post"),
];

/// The fields that the classic planner reads. A change clears a plan.
const PLAN_FIELDS: &[&str] = &[
    "mode",
    "rounds",
    "group_count",
    "group_size",
    "rotation",
    "handoff_policy",
];

/// The outcome of a settings change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsUpdate {
    pub plan_cleared: bool,
    pub notice: Option<String>,
}

/// The field keys that the setup form can still change.
pub fn editable_fields(lock: SettingsLock) -> Vec<&'static str> {
    match lock {
        SettingsLock::Open => FIELDS.iter().map(|(key, _)| *key).collect(),
        SettingsLock::RosterLocked => EDITABLE_AFTER_LOCK.to_vec(),
        SettingsLock::Revealed => Vec::new(),
    }
}

/// Change the name and the settings of an event. One audit entry for each
/// changed field. A schedule-shaping change clears a plan and returns a note.
pub fn update_event_settings(
    db: &swap_db::Db,
    event_id: &str,
    name: &str,
    next: &EventSettings,
    actor: &str,
    reason: crate::round_length::RoundLengthReason,
    now: i64,
) -> Result<SettingsUpdate, EngineError> {
    if name.trim().is_empty() {
        return Err(EngineError::EmptyEventName);
    }
    let transaction = begin_transition(db, event_id)?;
    let event = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    let current = parse_settings(&event)?;
    next.validate()?;
    // Compare like with like: an old event can store a value that the current
    // rules drop, such as a classic claim reminder (MSW-086).
    let next = &next.clone().normalized();
    let lock = SettingsLock::of(event.state);

    let before = setting_values(&event.name, &current);
    let after = setting_values(name.trim(), next);
    let changed: Vec<(&'static str, String, String)> = before
        .iter()
        .filter_map(|(key, old)| {
            let new = after.get(key)?;
            (old != new).then(|| (*key, old.clone(), new.clone()))
        })
        .collect();
    if changed.is_empty() {
        commit(transaction)?;
        return Ok(SettingsUpdate {
            plan_cleared: false,
            notice: None,
        });
    }

    if let Some(when) = lock.when(current.mode) {
        for (key, _, _) in &changed {
            // D-033: the claim window stays editable until the event starts.
            // Every other roster-locked field follows the one list.
            let editable = if *key == "claim_window" {
                lock == SettingsLock::RosterLocked && event.state == EventState::ScheduleReview
            } else {
                lock == SettingsLock::RosterLocked && EDITABLE_AFTER_LOCK.contains(key)
            };
            if !editable {
                return Err(EngineError::SettingsLocked {
                    label: field_label(key),
                    when: if *key == "claim_window" && lock == SettingsLock::RosterLocked {
                        if current.mode == Mode::Queue {
                            "after the queue starts"
                        } else {
                            "after the event starts"
                        }
                    } else {
                        when
                    },
                });
            }
        }
    }

    let changed_key = |key: &str| changed.iter().any(|(changed, _, _)| *changed == key);
    if changed_key("round_length") || changed_key("final_round_length") {
        crate::round_length::require_unlocked(event.state, &current)?;
    }
    if lock == SettingsLock::RosterLocked
        && changed_key("final_round_length")
        && RoundRepo::list_for_event(&transaction, event_id)?
            .iter()
            .any(|round| round.final_round && round.status != RoundStatus::Planned)
    {
        return Err(EngineError::SettingsLocked {
            label: field_label("final_round_length"),
            when: "after the final round opens",
        });
    }
    // MSW-114: a length change after the lock moves the deadlines of every
    // round that has not opened, with one audit entry and one announcement.
    let mut length_change = None;
    if lock == SettingsLock::RosterLocked && changed_key("round_length") {
        length_change = Some(crate::round_length::change_after_lock(
            &transaction,
            event_id,
            &current,
            next.round_window_secs,
            reason,
            actor,
            now,
        )?);
    }
    if changed_key("mode") && !TrackRepo::list_for_event(&transaction, event_id)?.is_empty() {
        return Err(EngineError::ModeHasSeeds);
    }
    let files = FileRepo::any_for_event(&transaction, event_id)?;
    if changed_key("allowlist") && files {
        return Err(EngineError::FormatHasFiles);
    }
    if changed_key("rounds") {
        let planned = PlanRepo::latest(&transaction, event_id)?
            .map(|plan| plan.rounds)
            .unwrap_or(0);
        let opened = opened_exchange_rounds(&transaction, event_id)?;
        let minimum = planned.max(opened);
        if let Some(rounds) = next.rounds
            && rounds < minimum
        {
            return Err(EngineError::RoundsBelowPlan { planned: minimum });
        }
    }

    let mut plan_cleared = false;
    let mut notice = None;
    if let Some(plan) = PlanRepo::latest(&transaction, event_id)?
        && let Some((key, _, _)) = changed.iter().find(|(key, _, _)| PLAN_FIELDS.contains(key))
    {
        PlanRepo::void(&transaction, event_id, plan.version, now)?;
        plan_cleared = true;
        notice = Some(format!(
            "The plan was cleared because the {} changed. Generate it again.",
            key.replace('_', " ")
        ));
    }

    for (key, old, new) in &changed {
        // The length change wrote its own entry, with the round range.
        if length_change.is_some() && *key == "round_length" {
            continue;
        }
        AuditRepo::insert(
            &transaction,
            event_id,
            now,
            actor,
            &format!("Settings changed: {} {old} -> {new}", key.replace('_', " ")),
            None,
            &serde_json::json!({ "field": key, "from": old, "to": new }).to_string(),
        )?;
    }

    // R3 host #3: auto-skip turned on after the lock acts only on the
    // deadlines that pass after this moment. A turn that is already overdue
    // stays with the host.
    if changed_key("auto_skip") {
        let key = crate::engine::auto_skip_since_key(event_id);
        match (current.auto_skip_grace_hours, next.auto_skip_grace_hours) {
            (None, Some(_)) if lock == SettingsLock::RosterLocked => {
                swap_db::MetaRepo::set(&transaction, &key, &now.to_string())?;
            }
            (_, None) => {
                swap_db::MetaRepo::remove(&transaction, &key)?;
            }
            _ => {}
        }
    }
    let settings_json = serde_json::to_string(next)?;
    EventRepo::set_setup(&transaction, event_id, name.trim(), &settings_json, now)?;
    // The length change already moved every planned round. A final round
    // change on top of it moves the final round only.
    let shift = if length_change.is_some() {
        changed_key("final_round_length").then(|| EventSettings {
            round_window_secs: next.round_window_secs,
            ..current.clone()
        })
    } else {
        (changed_key("round_length") || changed_key("final_round_length")).then(|| current.clone())
    };
    if let Some(old) = shift {
        let moved = shift_planned_deadlines(&transaction, event_id, &old, next)?;
        if moved > 0 {
            AuditRepo::insert(
                &transaction,
                event_id,
                now,
                actor,
                "Planned round deadlines shifted",
                None,
                &serde_json::json!({ "rounds": moved }).to_string(),
            )?;
        }
    }
    commit(transaction)?;
    status_post::refresh_quietly(db, event_id, None, now);
    Ok(SettingsUpdate {
        plan_cleared,
        notice,
    })
}

fn field_label(key: &str) -> &'static str {
    FIELDS
        .iter()
        .find(|(field, _)| *field == key)
        .map(|(_, label)| *label)
        .unwrap_or("This setting")
}

/// The exchange rounds that already opened. A length below them would drop a
/// round that holds data.
fn opened_exchange_rounds(conn: &Connection, event_id: &str) -> Result<u32, EngineError> {
    Ok(RoundRepo::list_for_event(conn, event_id)?
        .iter()
        .filter(|round| round.kind == RoundKind::Exchange && round.status != RoundStatus::Planned)
        .count() as u32)
}

/// Set each planned round from the previous deadline and the new length. A
/// round that is open or closed keeps its deadline.
fn shift_planned_deadlines(
    conn: &Connection,
    event_id: &str,
    old: &EventSettings,
    new: &EventSettings,
) -> Result<usize, EngineError> {
    let length = |settings: &EventSettings, final_round: bool| {
        if final_round {
            settings.final_round_secs()
        } else {
            settings.round_window_secs
        }
    };
    // The first planned round keeps its start. Later rounds chain from it with
    // the new length, so the rounds stay back to back.
    let mut previous: Option<i64> = None;
    let mut moved = 0;
    for round in RoundRepo::list_for_event(conn, event_id)? {
        if round.kind != RoundKind::Exchange || round.status != RoundStatus::Planned {
            continue;
        }
        let Some(deadline) = round.deadline_at else {
            continue;
        };
        let start = previous.unwrap_or(deadline - length(old, round.final_round));
        let kept = start + length(new, round.final_round);
        if kept != deadline
            && RoundRepo::set_planned_deadline(conn, event_id, round.round_no, kept)?
        {
            moved += 1;
            // The reveal follows the end of the final round.
            if round.final_round
                && let Some(reveal_at) = EventRepo::reveal_at(conn, event_id)?
            {
                EventRepo::set_reveal_at(conn, event_id, Some(reveal_at + kept - deadline))?;
            }
        }
        previous = Some(kept);
    }
    Ok(moved)
}

/// The audit value of every editable field. The map key is the stable field
/// name. The value is the text that the host reads.
fn setting_values(name: &str, settings: &EventSettings) -> BTreeMap<&'static str, String> {
    let mut values = BTreeMap::new();
    values.insert("name", name.to_string());
    values.insert(
        "mode",
        match settings.mode {
            Mode::Classic => "Classic",
            Mode::Queue => "Queue",
        }
        .to_string(),
    );
    values.insert(
        "rounds",
        settings
            .rounds
            .map_or_else(|| "Automatic".to_string(), |rounds| rounds.to_string()),
    );
    values.insert("claim_window", hours(settings.claim_window_secs));
    values.insert("round_length", hours(settings.round_window_secs));
    values.insert(
        "final_round_length",
        settings
            .final_round_window_secs
            .map_or_else(|| "Same as the round length".to_string(), hours),
    );
    values.insert("allowlist", settings.track_extensions().join(", "));
    values.insert(
        "group_mode",
        settings
            .group_mode
            .clone()
            .unwrap_or_else(|| "Lookup".to_string()),
    );
    values.insert("group_count", count(settings.group_count, "Automatic"));
    values.insert("group_size", count(settings.group_size, "Balanced"));
    values.insert(
        "rotation",
        settings
            .rotation
            .clone()
            .unwrap_or_else(|| "Participants".to_string()),
    );
    values.insert(
        "schedule_visibility",
        settings
            .schedule_visibility
            .clone()
            .unwrap_or_else(|| "Hidden".to_string()),
    );
    values.insert(
        "handoff_policy",
        settings
            .handoff_policy
            .clone()
            .unwrap_or_else(|| "Strict".to_string()),
    );
    values.insert(
        "claim_cap",
        count(
            settings.queue_claims_per_participant,
            "From the participants",
        ),
    );
    values.insert(
        "release_time",
        settings
            .queue_release_time
            .clone()
            .unwrap_or_else(|| "18:00".to_string()),
    );
    values.insert(
        "host_timezone",
        settings
            .host_timezone
            .clone()
            .unwrap_or_else(|| "UTC".to_string()),
    );
    values.insert(
        "claim_reminder",
        settings
            .claim_reminder_secs
            .map_or_else(|| "None".to_string(), hours),
    );
    values.insert(
        "extension_policy",
        match settings.extension_policy {
            ExtensionPolicy::AskHost => "Always ask the host",
            ExtensionPolicy::AutoFirstSixHours => "Approve the first 6 hours at once",
        }
        .to_string(),
    );
    values.insert(
        "auto_skip",
        settings.auto_skip_grace_hours.map_or_else(
            || "Off".to_string(),
            |hours| {
                if hours == 1 {
                    "1 hour".to_string()
                } else {
                    format!("{hours} hours")
                }
            },
        ),
    );
    values.insert("fill_in_window", hours(settings.fill_in_window_secs));
    values.insert(
        "fill_in_claim_window",
        hours(settings.fill_in_claim_window_secs),
    );
    values.insert(
        "fill_in_flow",
        match settings.fill_in_flow {
            FillInFlow::HostAppoints => "Host appoints",
            FillInFlow::AutoChain => "Auto chain",
            FillInFlow::HostList => "Host list",
        }
        .to_string(),
    );
    values.insert(
        "status_post",
        if settings.status_post { "On" } else { "Off" }.to_string(),
    );
    values
}

fn hours(secs: i64) -> String {
    format!("{} h", secs / 3_600)
}

fn count(value: Option<u32>, fallback: &str) -> String {
    value.map_or_else(|| fallback.to_string(), |count| count.to_string())
}
