//! Restore recovery (D-090): after a restore of an event past the roster
//! lock, the bot reads its own Discord messages before it sends anything.
//!
//! A backup does not know the tracks that the bot sent after it. The bot's
//! DMs and fallback threads still hold them: the track file after a claim,
//! the receipt after a submission, and the receipt after a skip. The check
//! reads every participant first. Only when every read succeeds does it
//! write, in one transaction: the seen pairs, the claims, and one host
//! summary. Then sending resumes. A file that a participant sent after the
//! backup is still in their DM; the DM backfill reads it again once its turn
//! is claimed. The check itself never sends.

use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;

use swap_core::{AssignmentStatus, TrackState};
use swap_db::restore_recovery::{self, PendingRecovery, RecoveryBlock, RecoverySummary};
use swap_db::{
    AssignmentRecord, AssignmentRepo, AuditRepo, Db, DeliveryRepo, ParticipantRepo, PlanRepo,
    SeenRepo, TrackRepo,
};
use swap_discord::{DiscordChannelId, DiscordError, DiscordPort, DiscordUserId};

use crate::delivery::{NOTICE_PREFIX, PendingDelivery, enqueue_pending};
use crate::engine::{EngineError, begin, move_track, skip_in};

/// The words the host types to resume sending without a full check.
pub const SKIP_CONFIRMATION: &str = "SEND WITHOUT CHECK";

/// What one message from the bot proves about a track.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Evidence {
    /// The bot sent the track file after a claim.
    Claimed,
    /// The bot confirmed a submission.
    Submitted,
    /// The bot confirmed a skip.
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryOutcome {
    /// No restore check is waiting.
    NotNeeded,
    Finished(RecoverySummary),
    /// The bot could not read Discord. Sending stays paused.
    Blocked(RecoveryBlock),
}

/// Read one bot message. An offer alone is not evidence: a track that was
/// only offered is not seen.
pub fn evidence(content: &str) -> Option<(String, Evidence)> {
    if let Some(rest) = content.strip_prefix("Track ") {
        let (code, rest) = rest.split_once('.')?;
        return (rest.starts_with(" Your turn") && is_code(code))
            .then(|| (code.to_string(), Evidence::Claimed));
    }
    if let Some(rest) = content.strip_prefix("Received version ") {
        let (_, rest) = rest.split_once(" of track ")?;
        let (code, _) = rest.split_once('.')?;
        return is_code(code).then(|| (code.to_string(), Evidence::Submitted));
    }
    let rest = content.strip_prefix("You skipped track ")?;
    let (code, _) = rest.split_once('.')?;
    is_code(code).then(|| (code.to_string(), Evidence::Skipped))
}

fn is_code(code: &str) -> bool {
    !code.is_empty() && code.len() <= 16 && code.chars().all(|c| c.is_ascii_alphanumeric())
}

/// The last known state of one (participant, track) pair, in message order.
#[derive(Debug, Clone, Copy, Default)]
struct Turn {
    claimed: bool,
    submitted: bool,
    skipped_after_claim: bool,
}

fn block_reason(error: &DiscordError) -> &'static str {
    match error {
        DiscordError::RateLimited | DiscordError::Transport(_) => "offline",
        DiscordError::MissingAccess => "no_access",
        _ => "unreadable",
    }
}

fn lock(db: &Mutex<Db>) -> std::sync::MutexGuard<'_, Db> {
    db.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Run the restore check when one is waiting. `fallback` is the channel of
/// the private-thread fallback, when the host turned it on.
pub async fn recover(
    db: &Mutex<Db>,
    discord: &dyn DiscordPort,
    fallback: Option<&DiscordChannelId>,
    now: i64,
) -> Result<RecoveryOutcome, EngineError> {
    let (pending, users) = {
        let db = lock(db);
        let Some(pending) = restore_recovery::pending(db.conn())? else {
            return Ok(RecoveryOutcome::NotNeeded);
        };
        let mut users = Vec::new();
        for event_id in &pending.events {
            for participant in ParticipantRepo::list_for_event(db.conn(), event_id)? {
                if !users.contains(&participant.user_id) {
                    users.push(participant.user_id);
                }
            }
        }
        (pending, users)
    };

    // Read everything first. The lock is never held across a Discord call.
    let mut messages: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut failed = 0;
    let mut reason = None;
    for user in &users {
        match discord
            .fetch_own_dms(&DiscordUserId::new(user.clone()))
            .await
        {
            Ok(read) => messages
                .entry(user.clone())
                .or_default()
                .extend(read.into_iter().map(|message| message.content)),
            Err(error) => {
                failed += 1;
                reason.get_or_insert(block_reason(&error));
            }
        }
    }
    if let Some(channel) = fallback {
        match discord.fetch_own_threads(channel).await {
            Ok(threads) => {
                for thread in threads {
                    for member in thread.members {
                        if users.contains(&member.0) {
                            messages.entry(member.0).or_default().extend(
                                thread
                                    .messages
                                    .iter()
                                    .map(|message| message.content.clone()),
                            );
                        }
                    }
                }
            }
            Err(error) => {
                reason.get_or_insert(block_reason(&error));
            }
        }
    }
    if let Some(reason) = reason
        && !pending.skip_unreadable
    {
        let block = RecoveryBlock {
            reason: reason.to_string(),
            participants: failed,
            at: now,
        };
        let db = lock(db);
        // A host override or a finished check between the read and now wins.
        if let Some(current) = restore_recovery::pending(db.conn())?
            && !current.skip_unreadable
        {
            restore_recovery::set(
                db.conn(),
                &PendingRecovery {
                    blocked: Some(block.clone()),
                    ..current
                },
            )?;
        }
        return Ok(RecoveryOutcome::Blocked(block));
    }

    let mut turns: BTreeMap<(String, String), Turn> = BTreeMap::new();
    for (user, contents) in &messages {
        for content in contents {
            let Some((code, kind)) = evidence(content) else {
                continue;
            };
            let turn = turns.entry((user.clone(), code)).or_default();
            match kind {
                Evidence::Claimed => {
                    turn.claimed = true;
                    turn.skipped_after_claim = false;
                }
                Evidence::Submitted => {
                    turn.submitted = true;
                    turn.skipped_after_claim = false;
                }
                Evidence::Skipped => turn.skipped_after_claim = turn.claimed && !turn.submitted,
            }
        }
    }

    let db = lock(db);
    let transaction = begin(&db)?;
    // The host or another run may have finished the check meanwhile.
    let Some(pending) = restore_recovery::pending(&transaction)? else {
        return Ok(RecoveryOutcome::NotNeeded);
    };
    let mut summary = apply(&transaction, &pending, &turns, now)?;
    cancel_delivered_files(&transaction, &turns, now)?;
    summary.skipped = pending.skip_unreadable;
    summary.unread = if reason.is_some() { failed.max(1) } else { 0 };
    for event_id in &pending.events {
        AuditRepo::insert(
            &transaction,
            event_id,
            now,
            "worker",
            "Restore check finished",
            None,
            &serde_json::to_string(&summary).map_err(swap_db::DbError::from)?,
        )?;
        enqueue_pending(
            &transaction,
            event_id,
            &PendingDelivery::HostAlert {
                key: format!("{NOTICE_PREFIX}restore-check:{now}"),
                content: summary_text(&summary),
            },
            now,
        )?;
    }
    restore_recovery::finish(&transaction, &summary)?;
    transaction.commit().map_err(swap_db::DbError::from)?;
    Ok(RecoveryOutcome::Finished(summary))
}

/// Write what the messages prove, in the caller's transaction.
fn apply(
    transaction: &swap_db::Connection,
    pending: &PendingRecovery,
    turns: &BTreeMap<(String, String), Turn>,
    now: i64,
) -> Result<RecoverySummary, EngineError> {
    let mut summary = RecoverySummary {
        at: now,
        ..RecoverySummary::default()
    };
    for event_id in &pending.events {
        let codes: HashSet<String> = TrackRepo::list_for_event(transaction, event_id)?
            .into_iter()
            .map(|track| track.code)
            .collect();
        let people: HashSet<String> = ParticipantRepo::list_for_event(transaction, event_id)?
            .into_iter()
            .map(|participant| participant.user_id)
            .collect();
        let plan = match PlanRepo::latest(transaction, event_id)? {
            Some(plan) => PlanRepo::list_assignments(transaction, event_id, plan.version)?,
            None => Vec::new(),
        };
        for ((user, code), turn) in turns {
            if !(turn.claimed || turn.submitted)
                || !codes.contains(code)
                || !people.contains(user)
                || SeenRepo::has(transaction, event_id, code, user)?
            {
                continue;
            }
            let assignment = AssignmentRepo::list_for_event(transaction, event_id)?
                .into_iter()
                .filter(|assignment| {
                    &assignment.participant_id == user && &assignment.track_code == code
                })
                .max_by_key(|assignment| assignment.round);
            summary.turns += 1;
            let open_turn = assignment
                .as_ref()
                .is_some_and(|assignment| assignment.status == AssignmentStatus::Offered);
            match assignment {
                Some(assignment) if open_turn => {
                    claim_again(transaction, &assignment, turn, now)?;
                    if turn.submitted && !turn.skipped_after_claim {
                        summary.files += 1;
                    }
                }
                Some(assignment) => {
                    // The backup already closed this offer: the track is seen,
                    // and the host decides about a file that came after it.
                    SeenRepo::record(
                        transaction,
                        event_id,
                        code,
                        user,
                        &assignment.id,
                        "claim",
                        now,
                    )?;
                    if turn.submitted {
                        summary.decisions += 1;
                    }
                }
                None => {
                    // The round opened after the backup. The planned id makes
                    // the round open again with a gap for this cell.
                    let id = plan
                        .iter()
                        .find(|cell| &cell.participant_id == user && &cell.track_code == code)
                        .map(|cell| crate::ids::assignment_id(event_id, cell.round, code))
                        .unwrap_or_else(|| format!("restore-{code}-{user}"));
                    SeenRepo::record(transaction, event_id, code, user, &id, "claim", now)?;
                    summary.decisions += 1;
                }
            }
            AuditRepo::insert(
                transaction,
                event_id,
                now,
                "worker",
                "Turn found after restore",
                Some(code),
                &serde_json::json!({
                    "trackCode": code,
                    "participantId": user,
                    "submitted": turn.submitted,
                    "skipped": turn.skipped_after_claim,
                })
                .to_string(),
            )?;
        }
    }
    Ok(summary)
}

/// A track file that waited in the outbox at backup time and reached the DM
/// after it must not go out a second time.
fn cancel_delivered_files(
    conn: &swap_db::Connection,
    turns: &BTreeMap<(String, String), Turn>,
    now: i64,
) -> Result<(), EngineError> {
    for row in DeliveryRepo::pending(conn, 100_000)? {
        if row.kind != "file" {
            continue;
        }
        let Ok(PendingDelivery::File {
            user_id,
            track_code,
            ..
        }) = PendingDelivery::decode(&row.payload)
        else {
            continue;
        };
        if turns
            .get(&(user_id, track_code))
            .is_some_and(|turn| turn.claimed)
        {
            DeliveryRepo::cancel(conn, &row.id, now, "the file is already in the DM")?;
        }
    }
    Ok(())
}

/// Claim an offer that the backup still has as open, as the participant did
/// after the backup. A later skip runs the normal skip after the claim.
fn claim_again(
    conn: &swap_db::Connection,
    assignment: &AssignmentRecord,
    turn: &Turn,
    now: i64,
) -> Result<(), EngineError> {
    let due_at = assignment.due_at.unwrap_or(now);
    AssignmentRepo::claim(conn, &assignment.id, now, due_at, now)?;
    crate::fill_in_chain::on_claimed(conn, assignment, now)?;
    SeenRepo::record(
        conn,
        &assignment.event_id,
        &assignment.track_code,
        &assignment.participant_id,
        &assignment.id,
        "claim",
        now,
    )?;
    move_track(
        conn,
        &assignment.event_id,
        &assignment.track_code,
        TrackState::InCustody,
    )?;
    if turn.skipped_after_claim {
        let claimed = AssignmentRepo::get(conn, &assignment.id)?
            .ok_or_else(|| EngineError::AssignmentNotFound(assignment.id.clone()))?;
        skip_in(
            conn,
            &claimed,
            "the participant skipped after the backup",
            now,
        )?;
    }
    Ok(())
}

/// The host chose to send again without a full check. The next check reads
/// what it can and finishes; an unreadable participant is a known risk.
pub fn skip_check(db: &Db, confirmation: &str, now: i64) -> Result<(), EngineError> {
    if confirmation.trim() != SKIP_CONFIRMATION {
        return Err(EngineError::Confirmation(SKIP_CONFIRMATION));
    }
    let transaction = begin(db)?;
    let pending = restore_recovery::pending(&transaction)?.ok_or(EngineError::NoRestoreCheck)?;
    for event_id in &pending.events {
        AuditRepo::insert(
            &transaction,
            event_id,
            now,
            "Host",
            "Restore check skipped",
            None,
            "{\"risk\":\"a participant can get a track again\"}",
        )?;
    }
    restore_recovery::set(
        &transaction,
        &PendingRecovery {
            skip_unreadable: true,
            ..pending
        },
    )?;
    transaction.commit().map_err(swap_db::DbError::from)?;
    Ok(())
}

fn count(value: usize, one: &str, many: &str) -> String {
    if value == 1 {
        format!("1 {one}")
    } else {
        format!("{value} {many}")
    }
}

/// The one host summary after the check.
pub fn summary_text(summary: &RecoverySummary) -> String {
    let mut text = format!(
        "Restore check finished. {} after the backup {} back in the app.",
        count(summary.turns, "turn", "turns"),
        if summary.turns == 1 { "is" } else { "are" },
    );
    if summary.files > 0 {
        text.push_str(&format!(
            " The app reads {} again from the DMs.",
            count(summary.files, "sent file", "sent files")
        ));
    }
    if summary.decisions > 0 {
        text.push_str(&format!(
            " {} a decision: open the host app.",
            if summary.decisions == 1 {
                "1 turn needs".to_string()
            } else {
                format!("{} turns need", summary.decisions)
            }
        ));
    }
    if summary.skipped {
        text.push_str(" You chose to send without a full check. The app could not read some DMs.");
    }
    text.push_str(" The bot sends again now.");
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_counts_turns_files_and_decisions() {
        let text = summary_text(&RecoverySummary {
            turns: 3,
            files: 1,
            decisions: 1,
            ..RecoverySummary::default()
        });
        assert_eq!(
            text,
            "Restore check finished. 3 turns after the backup are back in the app. The app reads 1 sent file again from the DMs. 1 turn needs a decision: open the host app. The bot sends again now."
        );
        let none = summary_text(&RecoverySummary::default());
        assert!(none.starts_with("Restore check finished. 0 turns"));
    }

    #[test]
    fn a_skip_after_a_claim_wins_until_a_submission() {
        assert_eq!(
            evidence("You skipped track SAAAA. The track returns to the pool unchanged."),
            Some(("SAAAA".to_string(), Evidence::Skipped))
        );
    }
}
