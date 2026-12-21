//! The audit log view.

use serde::Serialize;
use swap_db::{
    AssignmentRepo, AuditRecord, AuditRepo, Db, EventRepo, LateSeedRepo, PackRepo, ParticipantRepo,
};
use swap_engine::{EventSettings, Mode};
use tauri::AppHandle;

use super::{
    AuditChangeDto, AuditEntryDto, AuditFieldDto, SettingsDto, current_event,
    format_full_local_time, format_local_time, open_db_read, read_settings,
};

/// The audit action as the host reads it. The stored action keeps its old
/// text, so a backup and an older app still match it; only the label says
/// "queue" (D-119) and "Round 1" (D-116). A queue event has no rounds, so its
/// Round 1 reads "Joining".
pub(super) fn audit_action_label(action: &str, queue: bool) -> String {
    let async_rest = action
        .strip_prefix("Async queue ")
        .or_else(|| action.strip_prefix("Async "));
    if let Some(rest) = async_rest {
        return format!("Queue {rest}");
    }
    let round_1 = if queue { "Joining" } else { "Round 1" };
    let seed_rest = action
        .strip_prefix("Seed round ")
        .or_else(|| action.strip_prefix("Seed intake "));
    if let Some(rest) = seed_rest {
        return format!("{round_1} {rest}");
    }
    if let Some(rest) = action.strip_prefix("Seed deadline ") {
        return format!("{round_1} deadline {rest}");
    }
    action.to_string()
}

/// A stored round subject as the host reads it: "R01", "R1", or "Seed round"
/// is "Round 1" (D-116). A queue event has no rounds: R1 is its joining step and a later
/// round code is the queue. Another subject returns `None`.
fn round_subject(subject: &str, queue: bool) -> Option<String> {
    if subject == "Seed round" {
        return Some(if queue { "Joining" } else { "Round 1" }.to_string());
    }
    if !is_round_code(subject) {
        return None;
    }
    let first = subject.trim_start_matches(['R', '0']) == "1";
    match (queue, first) {
        (true, true) => Some("Joining".to_string()),
        (true, false) => Some("The queue".to_string()),
        (false, true) => Some("Round 1".to_string()),
        (false, false) => None,
    }
}

#[tauri::command]
pub async fn host_audit_log(
    app: AppHandle,
    limit: Option<u32>,
    before_id: Option<i64>,
    query: Option<String>,
) -> Result<AuditPageDto, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let settings = read_settings(&app).unwrap_or_default();
        audit_page_matching(
            &db,
            &settings,
            limit.map(|limit| limit as usize).unwrap_or(AUDIT_PAGE_SIZE),
            before_id,
            query.as_deref(),
        )
    })
    .await
}

/// The default page of the audit log. The view loads older pages on request,
/// so it never renders or transfers the whole log (MSW-261).
pub(super) const AUDIT_PAGE_SIZE: usize = 200;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuditPageDto {
    pub(super) entries: Vec<AuditEntryDto>,
    pub(super) has_more: bool,
    pub(super) total: usize,
    /// Pass this to `host_audit_log` as `before_id` for the next older page.
    pub(super) next_before_id: Option<i64>,
}

#[cfg(test)]
pub(super) fn audit_page(
    db: &Db,
    settings: &SettingsDto,
    limit: usize,
    before_id: Option<i64>,
) -> Result<AuditPageDto, String> {
    audit_page_matching(db, settings, limit, before_id, None)
}

/// A page of the log, newest first. A search reads every entry before it
/// pages, so a match anywhere in the log is found and counted (MSW-285).
pub(super) fn audit_page_matching(
    db: &Db,
    settings: &SettingsDto,
    limit: usize,
    before_id: Option<i64>,
    query: Option<&str>,
) -> Result<AuditPageDto, String> {
    let Some(event) = current_event(db)? else {
        return Ok(AuditPageDto {
            entries: Vec::new(),
            has_more: false,
            total: 0,
            next_before_id: None,
        });
    };
    let limit = limit.clamp(1, 999);
    let needle = query
        .map(str::trim)
        .filter(|query| !query.is_empty())
        .map(str::to_lowercase);
    let Some(needle) = needle else {
        // One extra row tells whether an older page exists, with no count query.
        // The repository caps a page at 1000 rows, so the probe fits.
        let mut records = AuditRepo::page(db.conn(), &event.id, limit + 1, before_id)
            .map_err(|error| error.to_string())?;
        let has_more = records.len() > limit;
        records.truncate(limit);
        let next_before_id = records.last().map(|record| record.id);
        let total = AuditRepo::count(db.conn(), &event.id).map_err(|error| error.to_string())?;
        return Ok(AuditPageDto {
            entries: audit_entries(db, settings, &event.id, records)?,
            has_more,
            total,
            next_before_id,
        });
    };
    let records =
        AuditRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let ids: Vec<i64> = records.iter().map(|record| record.id).collect();
    let entries = audit_entries(db, settings, &event.id, records)?;
    let matched: Vec<(i64, AuditEntryDto)> = ids
        .into_iter()
        .zip(entries)
        .filter(|(_, entry)| audit_matches(entry, &needle))
        .collect();
    let total = matched.len();
    let mut page: Vec<(i64, AuditEntryDto)> = matched
        .into_iter()
        .filter(|(id, _)| before_id.is_none_or(|before| *id < before))
        .collect();
    let has_more = page.len() > limit;
    page.truncate(limit);
    let next_before_id = page.last().map(|(id, _)| *id);
    Ok(AuditPageDto {
        entries: page.into_iter().map(|(_, entry)| entry).collect(),
        has_more,
        total,
        next_before_id,
    })
}

/// The text that the audit view searches: the words the host reads. A round
/// code is also matched as words, because the view renders "R01" as "Round 1".
fn audit_matches(entry: &AuditEntryDto, needle: &str) -> bool {
    let text = [
        entry.actor.as_str(),
        entry.action.as_str(),
        entry.subject.as_str(),
        entry.reason.as_str(),
        entry.code.as_str(),
    ]
    .join(" ")
    .to_lowercase();
    text.contains(needle) || round_words(&text).contains(needle)
}

/// The view's round text, applied to a lower-case search string.
fn round_words(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('r') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let digits: String = rest[1..]
            .chars()
            .take_while(|character| character.is_ascii_digit())
            .collect();
        if digits.is_empty() || digits.len() > 2 {
            out.push('r');
            rest = &rest[1..];
            continue;
        }
        let number = digits.parse::<u32>().unwrap_or(0);
        out.push_str(&format!("round {number}"));
        rest = &rest[1 + digits.len()..];
    }
    out.push_str(rest);
    out
}

/// Every entry of the current event, for the tests. The audit view loads one
/// page at a time through `audit_page`.
#[cfg(test)]
pub(super) fn audit_log(db: &Db, settings: &SettingsDto) -> Result<Vec<AuditEntryDto>, String> {
    let Some(event) = current_event(db)? else {
        return Ok(Vec::new());
    };
    let records =
        AuditRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    audit_entries(db, settings, &event.id, records)
}

pub(super) fn audit_entries(
    db: &Db,
    settings: &SettingsDto,
    event_id: &str,
    entries: Vec<AuditRecord>,
) -> Result<Vec<AuditEntryDto>, String> {
    let names: std::collections::HashMap<String, String> =
        ParticipantRepo::list_for_event(db.conn(), event_id)
            .map_err(|error| error.to_string())?
            .into_iter()
            .map(|participant| (participant.user_id, participant.display_name))
            .collect();
    let pack_id = PackRepo::get_for_event(db.conn(), event_id)
        .ok()
        .flatten()
        .map(|pack| pack.id);
    // The event's own zone is what the page names. The setting is the
    // fallback for an event that has none.
    let event_settings = EventRepo::get(db.conn(), event_id)
        .ok()
        .flatten()
        .and_then(|event| serde_json::from_str::<EventSettings>(&event.settings_json).ok());
    // A queue event has batches, not rounds: its detail rows drop the round.
    let queue_event = event_settings
        .as_ref()
        .is_some_and(|settings| settings.mode == Mode::Queue);
    let zone = event_settings
        .as_ref()
        .and_then(|settings| settings.host_timezone.clone())
        .unwrap_or_else(|| settings.timezone.clone());
    // D-113: a track reads as its seed owner ("Mira's track"), never as a code.
    let owners = super::track_owners(db, event_id);
    // A deadline row names its assignment: the seed owner, the holder, and the
    // round (rounds mode) or the track's step (queue mode). The code stays in
    // the detail view.
    let assignments: std::collections::HashMap<String, (String, String)> =
        AssignmentRepo::list_for_event(db.conn(), event_id)
            .map_err(|error| error.to_string())?
            .into_iter()
            .map(|assignment| {
                let name = names
                    .get(&assignment.participant_id)
                    .cloned()
                    .unwrap_or_else(|| assignment.participant_id.clone());
                let step = if queue_event {
                    format!("step {}", assignment.round + 1)
                } else {
                    format!("Round {}", assignment.round + 2)
                };
                (
                    assignment.id,
                    (
                        format!(
                            "{} · {name} ({step})",
                            super::track_label(&owners, &assignment.track_code)
                        ),
                        assignment.track_code,
                    ),
                )
            })
            .collect();
    Ok(entries
        .into_iter()
        .map(|entry| {
            let detail = serde_json::from_str::<serde_json::Value>(&entry.detail_json)
                .unwrap_or(serde_json::Value::Null);
            let subject = entry
                .subject
                .or_else(|| audit_subject(&entry.detail_json))
                .unwrap_or_default();
            let assignment = detail
                .get("assignmentId")
                .and_then(serde_json::Value::as_str)
                .and_then(|id| assignments.get(id));
            // The raw subject can be a track code; the host reads the seed.
            let track_code = assignment
                .map(|(_, code)| code.clone())
                .or_else(|| owners.contains_key(&subject).then(|| subject.clone()));
            let shown = |subject: &str| {
                if owners.contains_key(subject) {
                    super::track_label(&owners, subject)
                } else {
                    round_subject(subject, queue_event).unwrap_or_else(|| subject.to_string())
                }
            };
            // A held late seed has no owner row yet: name its sender (D-113).
            let late_sender = detail
                .get("lateSeedId")
                .and_then(serde_json::Value::as_str)
                .and_then(|id| LateSeedRepo::get(db.conn(), event_id, id).ok().flatten())
                .filter(|late| late.track_code == subject && !owners.contains_key(&subject))
                .map(|late| late.display_name);
            let subject = assignment
                .map(|(label, _)| label.clone())
                .or_else(|| {
                    late_sender
                        .as_ref()
                        .map(|name| format!("{name}'s late seed"))
                })
                .or_else(|| {
                    // A skipped turn carries the participant in the detail,
                    // not the assignment. Name the person next to the track.
                    let participant_id = detail
                        .get("participantId")
                        .and_then(serde_json::Value::as_str)?;
                    let name = names.get(participant_id)?;
                    if subject.is_empty()
                        || subject == participant_id
                        || names.values().any(|candidate| candidate == &subject)
                    {
                        Some(name.clone())
                    } else {
                        Some(format!("{} · {name}", shown(&subject)))
                    }
                })
                .unwrap_or_else(|| readable_subject(&shown(&subject), &names, pack_id.as_deref()));
            let mut details = audit_details(&detail, &zone, &names, queue_event);
            if let Some(code) = track_code
                && !details.iter().any(|field| field.value == code)
            {
                details.push(AuditFieldDto {
                    label: "Track code".to_string(),
                    value: code,
                });
            }
            let actor = audit_actor(&entry.actor, &names);
            let reason = round_1_reason(&audit_reason(&entry.detail_json), queue_event);
            let changes = audit_changes(&detail, &zone, &names);
            // The names this entry shows, so Hide names can mask each one.
            let people = names
                .values()
                .chain(late_sender.iter())
                .filter(|name| {
                    let shows = |text: &str| text.contains(name.as_str());
                    shows(&subject)
                        || shows(&actor)
                        || shows(&reason)
                        || changes
                            .iter()
                            .any(|change| shows(&change.before) || shows(&change.after))
                        || details.iter().any(|field| shows(&field.value))
                })
                .cloned()
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            AuditEntryDto {
                id: format!("audit-{}", entry.id),
                at: format_local_time(entry.at, &zone),
                at_full: format_full_local_time(entry.at, &zone),
                at_seconds: entry.at,
                actor,
                action: audit_action_label(&entry.action, queue_event),
                subject,
                reason,
                changes,
                details,
                people,
                code: format!("A-{:04}", entry.id),
            }
        })
        .collect())
}

/// The stored reason as the host reads it: "the seed round" is Round 1, or
/// joining in a queue event (D-116). The stored text stays.
fn round_1_reason(reason: &str, queue: bool) -> String {
    let (round, deadline) = if queue {
        ("joining", "the joining deadline")
    } else {
        ("Round 1", "the Round 1 deadline")
    };
    reason
        .replace("the seed round", round)
        .replace("the seed deadline", deadline)
}

/// "R2" or "R01": a stored round subject.
fn is_round_code(subject: &str) -> bool {
    subject
        .strip_prefix('R')
        .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
}

/// The worker stores the offer or skip reason in the audit detail. The host
/// log and the CSV export show it in the Reason column.
fn audit_subject(detail_json: &str) -> Option<String> {
    let detail = serde_json::from_str::<serde_json::Value>(detail_json).ok()?;
    ["trackCode", "track_code", "track"]
        .into_iter()
        .find_map(|key| detail.get(key).and_then(serde_json::Value::as_str))
        .map(str::to_string)
}

/// The background worker acts as the bot. The host knows "Bot", not "worker".
/// A participant is named when the roster knows the display name.
fn audit_actor(actor: &str, names: &std::collections::HashMap<String, String>) -> String {
    // A co-host acts by id. The roster name is the readable part; the id
    // stays in the detail.
    if let Some(id) = actor.strip_prefix("Co-host ") {
        return names
            .get(id)
            .map(|name| format!("Co-host {name}"))
            .unwrap_or_else(|| "Co-host".to_string());
    }
    match actor {
        "worker" | "engine" | "system" => "Bot".to_string(),
        "host" | "Host" => "Host".to_string(),
        other => names
            .get(other)
            .cloned()
            .unwrap_or_else(|| other.to_string()),
    }
}

/// An audit subject the host can read: a participant name instead of a
/// Discord ID, "Starter pack" instead of the pack ID.
fn readable_subject(
    subject: &str,
    names: &std::collections::HashMap<String, String>,
    pack_id: Option<&str>,
) -> String {
    if let Some(name) = names.get(subject) {
        return name.clone();
    }
    if pack_id == Some(subject) {
        return "Starter pack".to_string();
    }
    // A raw Discord id identifies nobody on screen (D-077).
    if subject.len() >= 15 && subject.chars().all(|character| character.is_ascii_digit()) {
        return "a Discord account".to_string();
    }
    subject.to_string()
}

fn audit_reason(detail_json: &str) -> String {
    serde_json::from_str::<serde_json::Value>(detail_json)
        .ok()
        .and_then(|detail| {
            detail
                .get("reason")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_default()
}

/// The before and after values of the action, when it changed a value.
fn audit_changes(
    detail: &serde_json::Value,
    timezone: &str,
    names: &std::collections::HashMap<String, String>,
) -> Vec<AuditChangeDto> {
    let mut changes = Vec::new();
    if let Some(list) = detail.get("changes").and_then(serde_json::Value::as_array) {
        for change in list {
            let label = change
                .get("label")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("Value");
            changes.push(AuditChangeDto {
                label: label.to_string(),
                before: audit_value(change.get("before"), timezone),
                after: audit_value(change.get("after"), timezone),
            });
        }
    }
    // Older rows store the moved deadlines as two keys. Read them the same way.
    if changes.is_empty()
        && let (Some(before), Some(after)) =
            (detail.get("oldDeadlineAt"), detail.get("newDeadlineAt"))
    {
        changes.push(AuditChangeDto {
            label: "Deadline".to_string(),
            before: audit_value(Some(before), timezone),
            after: audit_value(Some(after), timezone),
        });
    }
    // A schedule edit records the old and the new holder. Show their names.
    if changes.is_empty()
        && let Some(after) = detail.get("to").and_then(serde_json::Value::as_str)
    {
        let name = |id: &str| {
            names
                .get(id)
                .cloned()
                .unwrap_or_else(|| "Nobody".to_string())
        };
        let before = detail
            .get("from")
            .and_then(serde_json::Value::as_str)
            .filter(|id| !id.is_empty())
            .map(name)
            .unwrap_or_else(|| "Nobody".to_string());
        changes.push(AuditChangeDto {
            label: "Holder".to_string(),
            before,
            after: name(after),
        });
    }
    changes
}

/// The other recorded values, as text. A tooltip never carries information
/// that the detail view does not show (MSW-218).
fn audit_details(
    detail: &serde_json::Value,
    timezone: &str,
    names: &std::collections::HashMap<String, String>,
    queue_event: bool,
) -> Vec<AuditFieldDto> {
    let Some(object) = detail.as_object() else {
        return Vec::new();
    };
    object
        .iter()
        .filter(|(key, value)| {
            !value.is_null()
                && (!queue_event || key.as_str() != "round")
                && !matches!(
                    key.as_str(),
                    "reason"
                        | "subject"
                        | "changes"
                        | "oldDeadlineAt"
                        | "newDeadlineAt"
                        // The channel name is enough; the id is not a host word.
                        | "channelId"
                        | "channel_id"
                        | "actorUserId"
                        | "actorRole"
                        | "from"
                        | "to"
                        | "commitment"
                )
        })
        .map(|(key, value)| {
            let label = audit_label(key);
            // A list of accounts reads as names too.
            if matches!(key.as_str(), "accounts" | "removed")
                && let Some(list) = value.as_array()
            {
                let value = list
                    .iter()
                    .filter_map(|item| item.as_str())
                    .map(|id| {
                        names
                            .get(id)
                            .cloned()
                            .unwrap_or_else(|| "a Discord account".to_string())
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                return AuditFieldDto { label, value };
            }
            // D-077: a person reads as a name, never as a Discord ID.
            let person = matches!(
                key.as_str(),
                "participant"
                    | "participantId"
                    | "participant_id"
                    | "userId"
                    | "user_id"
                    | "linkedId"
                    | "holderId"
                    | "actor"
            );
            let value = value
                .as_str()
                .filter(|_| person)
                .and_then(|id| names.get(id).cloned())
                .or_else(|| {
                    // A person key with an unknown id still names no id.
                    value
                        .as_str()
                        .filter(|id| {
                            id.len() >= 15 && id.chars().all(|character| character.is_ascii_digit())
                        })
                        .map(|_| "a Discord account".to_string())
                })
                .unwrap_or_else(|| audit_value(Some(value), timezone));
            AuditFieldDto { label, value }
        })
        .filter(|field| !field.value.is_empty())
        .collect()
}

fn audit_value(value: Option<&serde_json::Value>, timezone: &str) -> String {
    match value {
        None | Some(serde_json::Value::Null) => String::new(),
        Some(serde_json::Value::String(text)) => text.clone(),
        Some(serde_json::Value::Bool(flag)) => {
            if *flag {
                "Yes".to_string()
            } else {
                "No".to_string()
            }
        }
        Some(serde_json::Value::Number(number)) => match number.as_i64() {
            // A time is an epoch second. A small number is a count.
            Some(seconds) if seconds >= 1_000_000_000 => format_local_time(seconds, timezone),
            _ => number.to_string(),
        },
        Some(serde_json::Value::Array(items)) => items
            .iter()
            .map(|item| audit_value(Some(item), timezone))
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join(", "),
        Some(other) => other.to_string(),
    }
}

/// A key from the detail JSON as a plain label.
fn audit_label(key: &str) -> String {
    let known = match key {
        "assignmentId" => "Assignment",
        "trackCode" => "Track code",
        "claimCap" => "Claim cap",
        "hours" => "Extra hours",
        "sha256" => "File hash",
        "size" => "File size",
        "filename" => "File",
        "userId" => "Participant",
        "deadlineAt" => "Deadline",
        "round" => "Round",
        "wave" => "Batch",
        "action" => "Decision",
        "moved" => "Turns moved",
        "announced" => "Posted in the channel",
        "acceptedHoles" => "Empty spots that the host confirmed",
        "kind" => "Kind",
        "key" => "Alert key",
        // Settings rows are stored with their engine keys. Name the unit and
        // the plain word, so the audit never shows a raw field name.
        "round_window_secs" => "Round length (seconds)",
        "final_round_window_secs" => "Final round length (seconds)",
        "claim_window_secs" => "Claim window (seconds)",
        "seed_window_secs" => "Seed window (seconds)",
        "fill_in_window_secs" => "Fill-in window (seconds)",
        "fill_in_claim_window_secs" => "Fill-in claim window (seconds)",
        "max_file_bytes" => "Maximum file size (bytes)",
        // The queue settings keep their stored `async_` keys (D-119).
        "async_wave_offset_secs" => "Batch offset (seconds)",
        "async_release_time" => "Release time",
        // D-122 retired the setting; an old audit row keeps a plain name.
        "async_expected_songs" => "Track target (retired setting)",
        "async_claims_per_participant" => "Claim cap",
        "pack_id" => "Starter pack",
        "participant_id" => "Participant",
        "fill_ins" => "Fill-ins",
        "fill_in_flow" => "Fill-in flow",
        "handoff_policy" => "Handoff policy",
        "swap_cadence" => "Release cadence",
        "async_late_seeds" => "Late seeds in batch events",
        "reoffer_after_expiry" => "Reoffer after an expired offer",
        "track_format" => "Track format",
        "roundWindowSecs" => "Round length (seconds)",
        "finalRoundWindowSecs" => "Final round length (seconds)",
        "claimWindowSecs" => "Claim window (seconds)",
        "seedWindowSecs" => "Seed window (seconds)",
        "fillInWindowSecs" => "Fill-in window (seconds)",
        "fillInClaimWindowSecs" => "Fill-in claim window (seconds)",
        "maxFileBytes" => "Maximum file size (bytes)",
        "asyncWaveOffsetSecs" => "Batch offset (seconds)",
        "packId" => "Starter pack",
        "participantId" => "Participant",
        "fillIns" => "Fill-ins",
        "fillInFlow" => "Fill-in flow",
        "handoffPolicy" => "Handoff policy",
        "swapCadence" => "Release cadence",
        "asyncLateSeeds" => "Late seeds in batch events",
        "reofferAfterExpiry" => "Reoffer after an expired offer",
        "trackFormat" => "Track format",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_string();
    }
    let mut label = String::new();
    for (index, character) in key.chars().enumerate() {
        if character == '_' {
            label.push(' ');
            continue;
        }
        if character.is_uppercase() && index > 0 {
            label.push(' ');
        }
        if label.is_empty() {
            for upper in character.to_uppercase() {
                label.push(upper);
            }
        } else {
            label.push(character);
        }
    }
    label
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::tests::{seed_person, seed_track, synthetic_event, test_db};
    use crate::host::{
        EventDraftDto, SettingsDto, create_host_event, default_draft, mission_control, now_secs,
        set_participant_paused,
    };
    use std::fs;
    use swap_db::AuditRepo;
    use swap_engine::extend_seed_deadline;

    #[test]
    fn the_audit_log_names_the_bot_and_readable_subjects() {
        let names = std::collections::HashMap::from([
            ("284019376583657203".to_string(), "Mira".to_string()),
            ("u-2".to_string(), "Kwame".to_string()),
        ]);
        assert_eq!(audit_actor("worker", &names), "Bot");
        assert_eq!(audit_actor("Host", &names), "Host");
        assert_eq!(audit_actor("host", &names), "Host");
        // A participant action is named, not called "Bot".
        assert_eq!(audit_actor("u-2", &names), "Kwame");
        assert_eq!(audit_actor("Participant", &names), "Participant");
        assert_eq!(readable_subject("284019376583657203", &names, None), "Mira");
        assert_eq!(
            readable_subject("p2ca5cdf90a43e080", &names, Some("p2ca5cdf90a43e080")),
            "Starter pack"
        );
        assert_eq!(readable_subject("SCZ7MH", &names, None), "SCZ7MH");
    }

    #[test]
    fn audit_details_name_the_person_and_drop_the_queue_round() {
        // R1 #9 / D-077: a detail row never shows a Discord ID, and a queue
        // event has batches, not rounds.
        let names = std::collections::HashMap::from([(
            "284019376583657203".to_string(),
            "Noor".to_string(),
        )]);
        let detail = serde_json::json!({
            "participantId": "284019376583657203",
            "round": 0,
        });
        let queue = audit_details(&detail, "UTC", &names, true);
        assert!(
            queue
                .iter()
                .any(|field| field.label == "Participant" && field.value == "Noor")
        );
        assert!(!queue.iter().any(|field| field.label == "Round"));
        let rounds = audit_details(&detail, "UTC", &names, false);
        assert!(rounds.iter().any(|field| field.label == "Round"));
        assert!(!rounds.iter().any(|field| field.value.contains("2840193")));
    }

    // D-119: the audit names a stored `async_` key in queue words.
    #[test]
    fn the_audit_names_the_stored_queue_keys_without_async() {
        for key in [
            "async_wave_offset_secs",
            "async_release_time",
            "async_expected_songs",
            "async_claims_per_participant",
        ] {
            let label = audit_label(key);
            assert!(!label.to_lowercase().contains("async"), "{key}: {label}");
        }
    }

    // scenario: The audit log shows the offer reason
    #[test]
    fn the_audit_log_shows_the_offer_reason() {
        let (db, directory) = test_db("audit-reason");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Audit Reason".to_string(),
                mode: "Queue".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        AuditRepo::insert(
            db.conn(),
            &created.id,
            100,
            "worker",
            "Async offer",
            Some("T01"),
            &serde_json::json!({
                "round": 0,
                "trackCode": "T01",
                "participantId": "u-01",
                "reason": "re-offer as a last resort",
            })
            .to_string(),
        )
        .unwrap();

        let entries = audit_log(&db, &SettingsDto::default()).unwrap();
        let entry = entries
            .iter()
            .find(|entry| entry.action == "Queue offer")
            .expect("the audit row is shown to the host");
        assert_eq!(entry.reason, "re-offer as a last resort");

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    /// MSW-218: every audited action writes a subject and a reason, and a
    /// changed value writes its before and after values.
    // scenario: The audit log records an override
    #[test]
    fn every_audited_action_records_what_and_why() {
        let (db, directory) = test_db("audit-text");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Audit Text".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        seed_person(&db, &created.id, "u-alice", "Alice");
        seed_track(&db, &created.id, "A1", "u-alice");
        let now = now_secs();
        extend_seed_deadline(&db, &created.id, now + 8 * 86_400, now).unwrap();
        swap_engine::preferences::set_participant_tracks(&db, &created.id, "u-alice", 3, now)
            .unwrap();
        set_participant_paused(&db, "u-alice", true).unwrap();
        set_participant_paused(&db, "u-alice", false).unwrap();

        let entries = audit_log(&db, &SettingsDto::default()).unwrap();
        assert!(entries.len() >= 6, "{} entries", entries.len());
        for entry in &entries {
            assert!(
                !entry.subject.trim().is_empty(),
                "{} has no subject",
                entry.action
            );
            assert!(
                !entry.reason.trim().is_empty(),
                "{} has no reason",
                entry.action
            );
        }
        let moved = entries
            .iter()
            .find(|entry| entry.action == "Round 1 deadline moved")
            .expect("the deadline move is audited");
        assert_eq!(moved.actor, "Host");
        assert!(!moved.at.is_empty() && moved.at_seconds == now);
        assert!(!moved.reason.trim().is_empty());
        assert_eq!(moved.changes.len(), 1);
        assert_eq!(moved.changes[0].label, "Deadline");
        assert_ne!(moved.changes[0].before, moved.changes[0].after);
        assert!(!moved.changes[0].before.is_empty());
        let cap = entries
            .iter()
            .find(|entry| entry.action == "Claim cap set")
            .expect("the claim cap is audited");
        assert_eq!(cap.changes[0].label, "Claim cap");
        assert_ne!(cap.changes[0].before, cap.changes[0].after);
        let _ = fs::remove_dir_all(directory);
    }

    /// MSW-261: the audit log loads a page, and older pages continue where
    /// the last one stopped. The mission activity never loads the whole log.
    #[test]
    fn the_audit_log_loads_a_page_and_older_pages_continue() {
        let (db, directory) = test_db("msw261-audit-page");
        let event_id = synthetic_event(&db, 2);
        let now = now_secs();
        for index in 0..250 {
            AuditRepo::insert(
                db.conn(),
                &event_id,
                now + 100 + index,
                "Host",
                "Deadline kept",
                None,
                &serde_json::json!({ "note": format!("entry {index}") }).to_string(),
            )
            .unwrap();
        }
        let settings = SettingsDto::default();
        let total = AuditRepo::count(db.conn(), &event_id).unwrap();
        assert!(total > AUDIT_PAGE_SIZE && total <= 2 * AUDIT_PAGE_SIZE);
        let first = audit_page(&db, &settings, AUDIT_PAGE_SIZE, None).unwrap();
        assert_eq!(first.entries.len(), AUDIT_PAGE_SIZE);
        assert!(first.has_more);
        assert_eq!(first.total, total);
        let older = audit_page(&db, &settings, AUDIT_PAGE_SIZE, first.next_before_id).unwrap();
        assert_eq!(older.entries.len(), total - AUDIT_PAGE_SIZE);
        assert!(!older.has_more);

        // The pages are the newest rows, in the same order and content as the
        // full log, with no row repeated or lost.
        let all = audit_log(&db, &settings).unwrap();
        assert_eq!(all.len(), total);
        let mut pages: Vec<String> = first
            .entries
            .iter()
            .chain(older.entries.iter())
            .map(|entry| entry.id.clone())
            .collect();
        let all_ids: Vec<String> = all.iter().map(|entry| entry.id.clone()).collect();
        assert_eq!(pages, all_ids);
        pages.sort();
        pages.dedup();
        assert_eq!(pages.len(), total);

        let mission = mission_control(&db, &settings).unwrap();
        assert_eq!(mission.activity.len(), 6);
        assert_eq!(
            mission.activity[0].action,
            all.first()
                .map(|entry| entry.action.clone())
                .unwrap_or_default()
        );
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // The search covers the whole log, not only the page on screen, and it
    // pages and counts the matches.
    #[test]
    fn the_audit_search_filters_the_whole_log_before_it_pages() {
        let (db, directory) = test_db("audit-search");
        let event_id = synthetic_event(&db, 2);
        let now = now_secs();
        for index in 0..250 {
            AuditRepo::insert(
                db.conn(),
                &event_id,
                now + 100 + index,
                "Host",
                if index < 3 {
                    "Mira note"
                } else {
                    "Deadline kept"
                },
                Some("R01"),
                &serde_json::json!({ "reason": "A reason that is searchable." }).to_string(),
            )
            .unwrap();
        }
        let settings = SettingsDto::default();
        // The first page alone cannot see a match at the oldest row when the
        // log is longer than a page.
        let first = audit_page(&db, &settings, AUDIT_PAGE_SIZE, None).unwrap();
        assert!(first.has_more);
        let all = audit_page_matching(&db, &settings, 999, None, Some("mira")).unwrap();
        assert_eq!(all.total, 3);
        assert_eq!(all.entries.len(), 3);
        assert!(!all.has_more);
        assert!(all.entries.iter().all(|entry| entry.action == "Mira note"));

        let page = audit_page_matching(&db, &settings, 2, None, Some("Mira")).unwrap();
        assert_eq!(page.total, 3);
        assert_eq!(page.entries.len(), 2);
        assert!(page.has_more);
        let older =
            audit_page_matching(&db, &settings, 2, page.next_before_id, Some("Mira")).unwrap();
        assert_eq!(older.total, 3);
        assert_eq!(older.entries.len(), 1);
        assert!(!older.has_more);

        // The search reads the text the host sees: the round is words, not R01.
        let round = audit_page_matching(&db, &settings, 10, None, Some("Round 1")).unwrap();
        assert!(round.total >= 250, "{} matches", round.total);

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    /// R2 M3 / D-113: a deadline row names the seed owner, not the track
    /// code, and a queue row names the step, not a round. The code stays in
    /// the detail view. The entry lists the names it shows, so the view can
    /// hide them for screen sharing.
    fn deadline_row(mode: &str) -> AuditEntryDto {
        let (db, directory) = test_db(&format!("audit-subject-{mode}"));
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Subjects".to_string(),
                mode: mode.to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        seed_person(&db, &created.id, "u-mira", "Mira");
        seed_person(&db, &created.id, "u-kwame", "Kwame");
        seed_track(&db, &created.id, "S7F3A", "u-mira");
        AssignmentRepo::insert(
            db.conn(),
            &swap_db::AssignmentRecord {
                id: "assign-1".to_string(),
                event_id: created.id.clone(),
                track_code: "S7F3A".to_string(),
                participant_id: "u-kwame".to_string(),
                round: 1,
                status: swap_core::AssignmentStatus::Offered,
                offered_at: 100,
                claimed_at: None,
                due_at: Some(200),
                submitted_at: None,
                created_at: 100,
                updated_at: 100,
                extension_secs: 0,
                claim_deadline_at: None,
                late_by_host: false,
            },
        )
        .unwrap();
        AuditRepo::insert(
            db.conn(),
            &created.id,
            300,
            "Host",
            "Deadline extended",
            Some("S7F3A"),
            &serde_json::json!({ "assignmentId": "assign-1", "reason": "Kwame asked." })
                .to_string(),
        )
        .unwrap();
        AuditRepo::insert(
            db.conn(),
            &created.id,
            301,
            "worker",
            "Track returned",
            None,
            &serde_json::json!({ "trackCode": "S7F3A", "reason": "The offer expired." })
                .to_string(),
        )
        .unwrap();
        let entries = audit_log(&db, &SettingsDto::default()).unwrap();
        let returned = entries
            .iter()
            .find(|entry| entry.action == "Track returned")
            .unwrap();
        assert_eq!(returned.subject, "Mira's track");
        // Mission control's Recent activity reads the same subjects and lists
        // the same names, so Hide names can mask them there too.
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        for row in &mission.activity {
            assert!(!row.subject.contains("S7F3A"), "{}", row.subject);
            let audit = entries
                .iter()
                .find(|entry| entry.action == row.action)
                .unwrap();
            assert_eq!(row.subject, audit.subject);
            assert_eq!(row.people, audit.people);
        }
        assert!(
            mission
                .activity
                .iter()
                .any(|row| row.subject == "Mira's track")
        );
        let entry = entries
            .into_iter()
            .find(|entry| entry.action == "Deadline extended")
            .unwrap();
        drop(db);
        fs::remove_dir_all(directory).unwrap();
        entry
    }

    // scenario: Recent activity names a track by its seed owner
    #[test]
    fn a_late_seed_row_names_the_sender_and_never_the_track_code() {
        let (db, directory) = test_db("audit-late-seed");
        let event_id = synthetic_event(&db, 2);
        swap_db::LateSeedRepo::insert(
            db.conn(),
            &swap_db::LateSeedRecord {
                id: "late-1".to_string(),
                event_id: event_id.clone(),
                user_id: "u-lea".to_string(),
                display_name: "Lea".to_string(),
                timezone: "UTC".to_string(),
                max_handoffs: 3,
                track_code: "SZCHAD".to_string(),
                filename: "seed.it".to_string(),
                sha256: "00".repeat(32),
                original_sha256: "00".repeat(32),
                size: 4,
                extension: "it".to_string(),
                storage_path: "files/x".to_string(),
                original_storage_path: None,
                audio_verified: false,
                scrub_summary_json: "{}".to_string(),
                status: "pending".to_string(),
                created_at: 100,
                decided_at: None,
            },
        )
        .unwrap();
        AuditRepo::insert(
            db.conn(),
            &event_id,
            now_secs() + 10,
            "Participant",
            "Late seed held",
            Some("SZCHAD"),
            &serde_json::json!({ "userId": "u-lea", "lateSeedId": "late-1" }).to_string(),
        )
        .unwrap();
        let entries = audit_log(&db, &SettingsDto::default()).unwrap();
        let held = entries
            .iter()
            .find(|entry| entry.action == "Late seed held")
            .unwrap();
        assert_eq!(held.subject, "Lea's late seed");
        assert_eq!(held.people, vec!["Lea".to_string()]);
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        assert_eq!(mission.activity[0].subject, "Lea's late seed");
        assert_eq!(mission.activity[0].people, vec!["Lea".to_string()]);
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: The audit log names a track by its seed owner
    #[test]
    fn an_audit_subject_names_the_seed_owner_and_never_the_track_code() {
        let rounds = deadline_row("Classic");
        assert_eq!(rounds.subject, "Mira's track · Kwame (Round 3)");
        assert!(
            rounds
                .details
                .iter()
                .any(|field| field.label == "Track code" && field.value == "S7F3A")
        );
        assert!(rounds.people.contains(&"Mira".to_string()));
        assert!(rounds.people.contains(&"Kwame".to_string()));

        let queue = deadline_row("Queue");
        assert_eq!(queue.subject, "Mira's track · Kwame (step 2)");
        assert!(!queue.subject.contains("S7F3A") && !queue.subject.contains("(R"));
    }

    // D-116: Round 1 is a normal round. The stored seed-round actions keep
    // their text; the label names Round 1, or joining in a queue event.
    #[test]
    fn the_audit_label_names_round_1_for_an_old_seed_round_action() {
        for (stored, classic, queue) in [
            (
                "Seed round closed and participants fixed",
                "Round 1 closed and participants fixed",
                "Joining closed and participants fixed",
            ),
            ("Seed round closed", "Round 1 closed", "Joining closed"),
            ("Seed round opened", "Round 1 opened", "Joining opened"),
            (
                "Seed round reopened",
                "Round 1 reopened",
                "Joining reopened",
            ),
            (
                "Seed intake closed and participants fixed",
                "Round 1 closed and participants fixed",
                "Joining closed and participants fixed",
            ),
            ("Seed intake opened", "Round 1 opened", "Joining opened"),
            (
                "Seed intake reopened",
                "Round 1 reopened",
                "Joining reopened",
            ),
            (
                "Seed deadline moved",
                "Round 1 deadline moved",
                "Joining deadline moved",
            ),
        ] {
            assert_eq!(audit_action_label(stored, false), classic);
            assert_eq!(audit_action_label(stored, true), queue);
        }
        assert_eq!(audit_action_label("Seed replaced", false), "Seed replaced");
        assert_eq!(round_subject("R01", false).as_deref(), Some("Round 1"));
        assert_eq!(round_subject("R1", false).as_deref(), Some("Round 1"));
        assert_eq!(round_subject("R2", false), None);
        assert_eq!(round_subject("R01", true).as_deref(), Some("Joining"));
        assert_eq!(round_subject("R3", true).as_deref(), Some("The queue"));
        assert_eq!(round_subject("Mira", false), None);
        assert_eq!(
            round_subject("Seed round", false).as_deref(),
            Some("Round 1")
        );
        assert_eq!(
            round_subject("Seed round", true).as_deref(),
            Some("Joining")
        );
        assert_eq!(
            round_1_reason(
                "The host closed the seed round and fixed the participants.",
                false
            ),
            "The host closed Round 1 and fixed the participants."
        );
        assert_eq!(
            round_1_reason("The host opened the seed round.", true),
            "The host opened joining."
        );
        assert_eq!(
            round_1_reason("The host moved the seed deadline.", false),
            "The host moved the Round 1 deadline."
        );
    }

    #[test]
    fn the_audit_label_says_queue_for_an_old_async_action() {
        assert_eq!(audit_action_label("Async offer", true), "Queue offer");
        assert_eq!(
            audit_action_label("Async queue stopped", true),
            "Queue stopped"
        );
        assert_eq!(audit_action_label("Round opened", false), "Round opened");
        // S13: every stored "Async" action that the engine writes reads "Queue".
        for stored in [
            "Async queue stopped",
            "Async release batch",
            "Async release batch failed",
            "Async empty spot skipped",
            "Async offer",
            "Async batch sent",
        ] {
            let label = audit_action_label(stored, true);
            assert!(label.starts_with("Queue "), "{stored}: {label}");
            assert!(!label.contains("Async"), "{stored}: {label}");
        }
    }
}
