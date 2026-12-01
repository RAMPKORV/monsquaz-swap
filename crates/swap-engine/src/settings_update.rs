//! Change the settings of the current event (MSW-202).
//!
//! Setup edits the current event. Before the roster lock every setting can
//! change. After the lock only the fields that keep the plan, the people, and
//! the stored files valid can change. Each changed field writes one audit
//! entry. The command refuses a change that would break stored data.

use std::collections::BTreeMap;

use swap_core::{EventState, RoundKind, RoundStatus};
use swap_db::{
    AuditRepo, Connection, EventRepo, FileRepo, PackRepo, PlanRepo, RoundRepo, TrackRepo,
};

use crate::engine::{EngineError, begin_transition, commit, parse_settings};
use crate::settings::{EventSettings, ExpiryProtection, FillInFlow, Mode, ReofferAfterExpiry};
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

    /// The plain phrase that says when the settings locked.
    pub fn when(self) -> Option<&'static str> {
        match self {
            Self::Open => None,
            Self::RosterLocked => Some("after the participants are fixed"),
            Self::Revealed => Some("after the reveal"),
        }
    }
}

/// The fields that stay editable after the roster lock. A round length
/// applies to the rounds that are not open (MSW-114). Quiet hours only move
/// reminders.
pub const EDITABLE_AFTER_LOCK: &[&str] = &["round_length", "quiet_hours"];

/// Every editable field, with the noun that the refusal uses. The key is the
/// stable name in the audit detail and in the setup DTO.
const FIELDS: &[(&str, &str)] = &[
    ("name", "The event name"),
    ("mode", "The mode"),
    ("rounds", "The rounds"),
    ("claim_window", "The claim window"),
    ("round_length", "The round length"),
    ("allowlist", "The allowlist"),
    ("pack_type", "The starter pack type"),
    ("pack_required", "The starter pack requirement"),
    ("group_mode", "The group mode"),
    ("group_count", "The group count"),
    ("group_size", "The group size"),
    ("rotation", "The rotation"),
    ("swap_cadence", "The swap cadence"),
    ("schedule_visibility", "The schedule visibility"),
    ("handoff_policy", "The participation"),
    ("async_expected_songs", "The expected songs"),
    ("claim_cap", "The claim cap"),
    ("release_time", "The release time"),
    ("late_seeds", "Late seeds"),
    ("host_timezone", "The host time zone"),
    ("claim_reminder", "The claim reminder"),
    ("expiry_protection", "The expiry protection"),
    ("reoffer_after_expiry", "The re-offer policy"),
    ("quiet_hours", "The quiet hours"),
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

    if let Some(when) = lock.when() {
        for (key, _, _) in &changed {
            let editable = lock == SettingsLock::RosterLocked && EDITABLE_AFTER_LOCK.contains(key);
            if !editable {
                return Err(EngineError::SettingsLocked {
                    label: field_label(key),
                    when,
                });
            }
        }
    }

    let changed_key = |key: &str| changed.iter().any(|(changed, _, _)| *changed == key);
    if changed_key("round_length") {
        crate::round_length::require_unlocked(event.state, &current)?;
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
    if changed_key("pack_type")
        && (files || PackRepo::get_for_event(&transaction, event_id)?.is_some())
    {
        return Err(EngineError::PackTypeHasFiles);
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

    let settings_json = serde_json::to_string(next)?;
    EventRepo::set_setup(&transaction, event_id, name.trim(), &settings_json, now)?;
    if changed_key("round_length") && length_change.is_none() {
        let moved = shift_planned_deadlines(&transaction, event_id, &current, next)?;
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
            settings.final_round_window_secs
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
            Mode::Async => "Async",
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
    values.insert("allowlist", settings.track_extensions().join(", "));
    values.insert(
        "pack_type",
        settings
            .pack_type
            .clone()
            .unwrap_or_else(|| "None".to_string()),
    );
    values.insert("pack_required", flag(settings.pack_required));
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
        "swap_cadence",
        settings
            .swap_cadence
            .clone()
            .unwrap_or_else(|| "K rounds".to_string()),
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
        "async_expected_songs",
        count(settings.async_expected_songs, "From the participants"),
    );
    values.insert(
        "claim_cap",
        count(
            settings.async_claims_per_participant,
            "From the participants",
        ),
    );
    values.insert(
        "release_time",
        settings
            .async_release_time
            .clone()
            .unwrap_or_else(|| "18:00".to_string()),
    );
    values.insert("late_seeds", flag(settings.async_late_seeds));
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
        "expiry_protection",
        match settings.expiry_protection {
            ExpiryProtection::StrikeCooldown => "Strike and cooldown",
            ExpiryProtection::CooldownOnly => "Cooldown only",
            ExpiryProtection::HostReview => "Host review",
            ExpiryProtection::None => "None",
        }
        .to_string(),
    );
    values.insert(
        "reoffer_after_expiry",
        match settings.reoffer_after_expiry {
            ReofferAfterExpiry::Never => "Never",
            ReofferAfterExpiry::AfterCooldown => "After cooldown",
            ReofferAfterExpiry::LastResort => "Last resort",
            ReofferAfterExpiry::HostDecides => "Host decides",
        }
        .to_string(),
    );
    values.insert(
        "quiet_hours",
        format!(
            "{}:00 to {}:00",
            settings.quiet_hours_start, settings.quiet_hours_end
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

fn flag(value: Option<bool>) -> String {
    match value {
        Some(true) => "On",
        Some(false) => "Off",
        None => "Default",
    }
    .to_string()
}
