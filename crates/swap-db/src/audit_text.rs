//! The text that every audit entry carries (MSW-218).
//!
//! `AuditRepo::insert` calls `text` before it hashes the row, so every entry
//! has a subject (what) and a reason (why) in the database. A row can never be
//! blank again. The host log reads these fields as plain text.

use serde_json::Value;

/// The subject and the reason for one action. The first value is the subject
/// when the caller gives none, the second is the reason.
fn copy_for(action: &str) -> Option<(&'static str, &'static str)> {
    Some(match action {
        "Async empty spot skipped" => ("Queue", "The queue skipped an empty spot."),
        "Async offer" => ("Queue", "The queue offered a track."),
        "Async release batch" => ("Queue release", "The bot sent a queue release batch."),
        "Async release batch failed" => (
            "Queue release",
            "The release batch failed. The bot retries the pending deliveries.",
        ),
        "Async batch sent" => ("Queue release", "The host sent a batch of queue offers."),
        "Availability added" => ("Away range", "The host added an away range."),
        "Availability removed" => ("Away range", "The host removed an away range."),
        "Backup restored" => ("Backup", "The host restored the event from a backup."),
        "Claim cap set" => ("Claim cap", "The host changed the claim cap."),
        "Deadline extended" => ("Deadline", "The host extended the deadline."),
        "Deadline kept open" => ("Deadline", "The host kept the deadline open."),
        "Deadline passed" => (
            "Deadline",
            "The deadline arrived with no submission. The host must decide.",
        ),
        "Deadlines extended after an outage" => {
            ("Outage", "The bot extended the deadlines after an outage.")
        }
        "Deadlines held after an outage" => {
            ("Outage", "The bot held the deadlines after an outage.")
        }
        "Outage window recorded" => (
            "Outage",
            "The bot recorded a gateway window with no held deadline.",
        ),
        "Deadlines shifted after a short outage" => (
            "Outage",
            "The bot moved the deadlines by a short gateway window.",
        ),
        "Offer re-offered after an outage" => (
            "Outage",
            "The offer never left the bot, so the bot offered the track again.",
        ),
        "Deliveries cancelled" => (
            "Delivery",
            "The person left, so the bot cancelled the pending deliveries.",
        ),
        "Delivery cancelled" => ("Delivery", "The delivery is no longer needed."),
        "Draft schedule invalidated" => (
            "Draft schedule",
            "The participants changed, so the draft schedule no longer fits.",
        ),
        "Event created" => ("Event", "The host created the event."),
        "Event deleted" => ("Event", "The host deleted the event and its local data."),
        "Event paused" => ("Event", "The host paused the event. Every deadline waits."),
        "Event resumed" => (
            "Event",
            "The host resumed the event. Every open deadline moved by the pause.",
        ),
        "Event revealed" => ("Event", "The host revealed the album to everyone."),
        "File imported by host with override" => (
            "Host import",
            "The host imported a file that the policy refused, and recorded why.",
        ),
        "Event started" => (
            "Event",
            "The host locked the schedule and started the event.",
        ),
        "Every backup deleted" => ("Backup", "The host deleted every backup."),
        "Expired pair re-offered" => ("Expired pair", "The bot offered the expired pair again."),
        "Expiry decided" => (
            "Expiry",
            "The host decided what happens to the expired turn.",
        ),
        "Expiry state reset" => ("Expiry", "The host reset the expiry state after a restore."),
        "Extension approved" => ("Extension", "The host approved the extension request."),
        "Extension refused" => ("Extension", "The host refused the extension request."),
        "Extension requested" => ("Extension", "A participant asked for more time."),
        "Fill-in chain stopped" => ("Fill-in", "The host stopped the fill-in chain."),
        "Fill-in list ordered" => ("Fill-in", "The host ordered a fill-in list."),
        "Fill-in offered" => ("Fill-in", "The host offered a fill-in turn."),
        "Fill-in passed unchanged" => (
            "Fill-in",
            "The person who took the fill-in passed the track without an edit.",
        ),
        "Keepsakes exported" => ("Keepsakes", "The host exported the personal keepsakes."),
        "Late seed accepted" => ("Late seed", "The host accepted the late seed."),
        "Late seed held" => (
            "Late seed",
            "The host held the late seed for a later decision.",
        ),
        "Late seed rejected" => ("Late seed", "The host rejected the late seed."),
        "Offer expired" => (
            "Offer",
            "The claim window ended before the offer was claimed.",
        ),
        "Pack uploaded" => ("Starter pack", "The host uploaded the starter pack."),
        "Participant auto-paused" => (
            "Participant",
            "The bot paused the participant after too many missed turns.",
        ),
        "Participant left" => ("Participant", "The participant left the event."),
        "Participant paused" => ("Participant", "The host paused the participant."),
        "Participant ready" => ("Participant", "The participant marked themselves ready."),
        "Participant skipped" => ("Turn", "The participant skipped the turn."),
        "Participant resumed" => ("Participant", "The host resumed the participant."),
        "Participant restored" => ("Participant", "The participant agreed to come back."),
        "Planned turn skipped" => ("Turn", "The person editing skipped the planned turn."),
        "Restore check finished" => ("Restore", "The bot finished the restore check."),
        "Restore check: send to the others" => (
            "Restore",
            "The restore found an unread turn, so the bot asked the others.",
        ),
        "Restore declined" => (
            "Participant",
            "The participant declined the restore request.",
        ),
        "Restore expired" => (
            "Restore",
            "The restore request expired before the person answered.",
        ),
        "Restore requested" => ("Restore", "The host asked the person to come back."),
        "Return found after restore" => (
            "Restore",
            "The bot found a submitted turn after the restore.",
        ),
        "Round deadline moved" => ("Deadline", "The host moved the round deadline."),
        "Round opened" => ("Round", "The host opened the round."),
        "Runbook exported" => ("Runbook", "The host exported the runbook."),
        "Schedule edited" => ("Schedule", "The host changed one planned assignment."),
        "Stepped in" => (
            "Participant",
            "The participant asked to be asked first for extra tracks.",
        ),
        "Step in undone" => (
            "Participant",
            "The participant no longer asks to be asked first for extra tracks.",
        ),
        "Schedule generated" => ("Schedule", "The planner generated a draft schedule."),
        "Track title set" => ("Track", "The person editing named the track."),
        "Seed deadline moved" => ("Seed round", "The host moved the seed deadline."),
        "Seed refused" => (
            "Seed",
            "The app refused a seed and told the person the reason.",
        ),
        "Seed replaced" => (
            "Seed",
            "The participant replaced their seed before the lock.",
        ),
        "Seed round closed and participants fixed" => (
            "Seed round",
            "The host closed the seed round and fixed the participants.",
        ),
        "Seed round opened" => ("Seed round", "The host opened the seed round."),
        "Seed round reopened" => ("Seed round", "The host reopened the seed round."),
        "Track comment added" => (
            "Track comment",
            "The person editing added a comment to the track.",
        ),
        "Track comment redacted" => ("Track comment", "The host redacted a track comment."),
        "Track quarantined" => (
            "Track",
            "The host took one version out of the album. The bytes stay on this computer.",
        ),
        "Track unquarantined" => ("Track", "The host put the version back in the album."),
        "Turn found after restore" => ("Restore", "The bot found the turn after the restore."),
        "Turn marked missed" => ("Turn", "The host marked the turn as missed."),
        "Writer takeover" => ("Database", "The app took the writer lock for the database."),
        "backfill.failed" => (
            "Direct message",
            "The bot could not backfill the direct message.",
        ),
        "delivery.failed" => ("Delivery", "The bot could not deliver the message."),
        "delivery.fallback" => (
            "Delivery",
            "The bot used the private thread after the direct message failed.",
        ),
        "Host alert without a channel" => (
            "Host alert",
            "No alert channel is set, so the alert stays in the host app.",
        ),
        "host_alert.skipped" => (
            "Host alert",
            "The bot skipped the host alert because no channel is set.",
        ),
        "host_alert.stale" => ("Host alert", "The bot replaced an earlier host alert."),
        "participant.deleted" => (
            "Participant",
            "The host deleted the participant data. The audit keeps a hash only.",
        ),
        _ => return None,
    })
}

/// Return the subject and the detail JSON that the insert will store. The
/// detail gets a non-empty `reason`, and the subject is filled from the detail
/// or from the action table when the caller gives none.
pub fn text(action: &str, subject: Option<&str>, detail_json: &str) -> (Option<String>, String) {
    let mut detail = match serde_json::from_str::<Value>(detail_json) {
        Ok(Value::Object(map)) => Value::Object(map),
        Ok(_) | Err(_) if detail_json.trim().is_empty() => Value::Object(Default::default()),
        Ok(other) => serde_json::json!({ "note": other }),
        Err(_) => serde_json::json!({ "note": detail_json }),
    };
    let copy = copy_for(action);
    if let Some(object) = detail.as_object_mut() {
        let has_reason = object
            .get("reason")
            .and_then(Value::as_str)
            .is_some_and(|reason| !reason.trim().is_empty());
        if !has_reason {
            let reason = copy
                .map(|(_, reason)| reason)
                .unwrap_or("The app did not record a reason for this action.");
            object.insert("reason".to_string(), Value::String(reason.to_string()));
        }
    }
    let subject = subject
        .map(str::trim)
        .filter(|subject| !subject.is_empty())
        .map(str::to_string)
        .or_else(|| subject_from_detail(&detail))
        .or_else(|| copy.map(|(subject, _)| subject.to_string()));
    (subject, detail.to_string())
}

fn subject_from_detail(detail: &Value) -> Option<String> {
    for key in [
        "trackCode",
        "track_code",
        "track",
        "participantId",
        "userId",
    ] {
        if let Some(value) = detail.get(key).and_then(Value::as_str)
            && !value.trim().is_empty()
        {
            return Some(value.to_string());
        }
    }
    if let Some(round) = detail.get("round").and_then(Value::as_u64) {
        return Some(format!("R{round:02}"));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_known_action_has_a_subject_and_a_reason() {
        let actions = [
            "Async empty spot skipped",
            "Async offer",
            "Async release batch",
            "Async release batch failed",
            "Async batch sent",
            "Availability added",
            "Availability removed",
            "Backup restored",
            "Claim cap set",
            "Deadline extended",
            "Deadline kept open",
            "Deadline passed",
            "Deadlines extended after an outage",
            "Deadlines held after an outage",
            "Outage window recorded",
            "Deadlines shifted after a short outage",
            "Offer re-offered after an outage",
            "Deliveries cancelled",
            "Delivery cancelled",
            "Draft schedule invalidated",
            "Event created",
            "Event paused",
            "Event resumed",
            "Event revealed",
            "Event started",
            "Every backup deleted",
            "Expired pair re-offered",
            "Expiry decided",
            "Expiry state reset",
            "Extension approved",
            "Extension refused",
            "Extension requested",
            "Fill-in chain stopped",
            "Fill-in list ordered",
            "Fill-in offered",
            "Fill-in passed unchanged",
            "Late seed accepted",
            "Keepsakes exported",
            "Late seed held",
            "Late seed rejected",
            "Offer expired",
            "Pack uploaded",
            "Participant auto-paused",
            "Participant left",
            "Participant paused",
            "Participant ready",
            "Participant skipped",
            "Participant resumed",
            "Participant restored",
            "Planned turn skipped",
            "Restore check finished",
            "Restore check: send to the others",
            "Restore declined",
            "Restore expired",
            "Restore requested",
            "Return found after restore",
            "Round deadline moved",
            "Round opened",
            "Runbook exported",
            "Schedule edited",
            "Schedule generated",
            "Step in undone",
            "Stepped in",
            "Seed deadline moved",
            "Seed refused",
            "Seed replaced",
            "Seed round closed and participants fixed",
            "Seed round opened",
            "Seed round reopened",
            "Track comment added",
            "Track comment redacted",
            "Track quarantined",
            "Track unquarantined",
            "Track title set",
            "Turn found after restore",
            "Turn marked missed",
            "Writer takeover",
            "backfill.failed",
            "delivery.failed",
            "delivery.fallback",
            "Host alert without a channel",
            "host_alert.skipped",
            "host_alert.stale",
            "participant.deleted",
        ];
        for action in actions {
            let (subject, reason) = copy_for(action).expect(action);
            assert!(!subject.trim().is_empty(), "{action} has no subject");
            assert!(!reason.trim().is_empty(), "{action} has no reason");
        }
    }

    #[test]
    fn an_empty_detail_gets_a_subject_and_a_reason() {
        let (subject, detail) = text("Deadline passed", None, "");
        assert_eq!(subject.as_deref(), Some("Deadline"));
        let detail: Value = serde_json::from_str(&detail).unwrap();
        assert_eq!(
            detail["reason"],
            "The deadline arrived with no submission. The host must decide."
        );
    }

    #[test]
    fn a_stored_reason_and_a_detail_subject_win() {
        let (subject, detail) = text(
            "Deadline passed",
            None,
            "{\"reason\":\"The host chose this.\",\"trackCode\":\"SA\"}",
        );
        assert_eq!(subject.as_deref(), Some("SA"));
        let detail: Value = serde_json::from_str(&detail).unwrap();
        assert_eq!(detail["reason"], "The host chose this.");
    }
}
