//! Restore recovery (D-090): after a restore of an event that is not
//! revealed, the bot reads its own Discord messages before it sends anything.
//!
//! A backup does not know the tracks that the bot sent after it. The bot's
//! DMs and fallback threads still hold them: the track file after a claim,
//! the receipt after a submission, the receipt after a skip, and the leave
//! message. The check reads each participant back to the backup time and
//! writes what it finds for that person: the seen pairs, the claims, and a
//! leave. While any person is unread, nothing is sent, unless the host chose
//! "Send to the others": then only the unread people wait. A file that a
//! participant sent after the backup is still in their DM; the DM backfill
//! reads it again once its turn is claimed. The check itself never sends.

use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;

use swap_core::{AssignmentStatus, Membership, TrackState};
use swap_db::restore_recovery::{
    self, FinishedRecovery, PendingRecovery, RecoveryBlock, RecoverySummary,
};
use swap_db::{
    AssignmentRecord, AssignmentRepo, AuditRepo, Db, DeliveryRepo, ParticipantRepo, PlanRepo,
    SeenRepo, TrackRepo,
};
use swap_discord::{DiscordChannelId, DiscordError, DiscordPort, DiscordUserId, OwnHistory};

use crate::delivery::{NOTICE_PREFIX, PendingDelivery, enqueue_pending};
use crate::engine::{EngineError, begin, move_track, skip_in};

/// The check reads a little before the backup time, for clock skew.
const SINCE_MARGIN_SECS: i64 = 600;

/// The answer to a button or command while the bot checks its messages.
pub const PAUSE_TEXT: &str = "The bot is checking its messages. Try again in a few minutes.";

/// The leave message, a DM so that the check can read it (D-090).
pub const LEFT_TEXT: &str = "You left the swap. The bot won't message you again.";

/// The return message after a restore invitation, a DM so that the check
/// can read it (D-090). The later of a leave and a return wins.
pub const WELCOME_TEXT: &str =
    "Welcome back. You get your planned turns again from the next round that opens.";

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
    /// The bot could not read every participant. Sending stays paused for
    /// all of them, or only for the unread people after "Send to the others".
    Blocked(RecoveryBlock),
}

/// Read one bot message about a track. Every caption form that the app has
/// sent is here; `the_parser_reads_every_caption_the_app_has_sent` lists
/// them. An offer alone is not evidence: a track only offered is not seen.
pub fn evidence(content: &str) -> Option<(String, Evidence)> {
    evidence_body(content).or_else(|| {
        // Every participant DM starts with the event name and a colon
        // (MSW-251), so the known captions can follow one prefix.
        content
            .split_once(": ")
            .and_then(|(_, rest)| evidence_body(rest))
    })
}

fn evidence_body(content: &str) -> Option<(String, Evidence)> {
    let (code, kind) = if let Some(rest) = content.strip_prefix("Track ") {
        // "Track X. Your turn: ..." and the older "Track X. Your turn. Due ..."
        // The late final receipt is also evidence for the same track.
        let (code, rest) = rest.split_once('.')?;
        if rest.starts_with(" Your turn") {
            (code, Evidence::Claimed)
        } else if rest.starts_with(" Your file is in;") {
            (code, Evidence::Submitted)
        } else {
            return None;
        }
    } else if let Some(rest) = content.strip_prefix("Received version ") {
        // "Received version N of track X. ..." (two older forms)
        let (_, rest) = rest.split_once(" of track ")?;
        (rest.split_once('.')?.0, Evidence::Submitted)
    } else if let Some(rest) = content.strip_prefix("Got your edit of track ") {
        (rest.split_once('.')?.0, Evidence::Submitted)
    } else {
        let rest = content.strip_prefix("You skipped track ")?;
        (rest.split_once('.')?.0, Evidence::Skipped)
    };
    is_code(code).then(|| (code.to_string(), kind))
}

/// True when a bot message says that the person left the event.
pub fn left_evidence(content: &str) -> bool {
    let content = content.split_once(": ").map_or(content, |(_, rest)| rest);
    content.starts_with("You left the swap.") || content.starts_with("You left the event.")
}

/// The text after an optional event name prefix.
fn after_event_name(content: &str) -> &str {
    content.split_once(": ").map_or(content, |(_, rest)| rest)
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

/// One message with its place in time. Discord message ids grow with time,
/// so the digits of the id order the DM and the thread messages together.
type Timed = (u64, String);

fn order_of(message_id: &str) -> u64 {
    message_id
        .chars()
        .filter(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap_or(0)
}

fn timed(messages: &[swap_discord::ChannelMessage]) -> impl Iterator<Item = Timed> + '_ {
    messages
        .iter()
        .map(|message| (order_of(&message.message_id.0), message.content.clone()))
}

/// The contents in time order.
fn in_order(mut messages: Vec<Timed>) -> Vec<String> {
    messages.sort_by_key(|(order, _)| *order);
    messages.into_iter().map(|(_, content)| content).collect()
}

/// One complete read, or why it is not complete.
fn take(
    history: Result<OwnHistory, DiscordError>,
    into: &mut Vec<Timed>,
) -> Result<(), &'static str> {
    let history = history.map_err(|error| block_reason(&error))?;
    if !history.complete {
        return Err("partial");
    }
    into.extend(timed(&history.messages));
    Ok(())
}

/// Read the bot's messages to one person: the DM and each stored fallback
/// thread, back to `since`.
async fn read_person(
    discord: &dyn DiscordPort,
    user: &str,
    threads: &[String],
    since: i64,
) -> Result<Vec<Timed>, &'static str> {
    let mut contents = Vec::new();
    take(
        discord
            .fetch_own_dms(&DiscordUserId::new(user.to_string()), since)
            .await,
        &mut contents,
    )?;
    for thread in threads {
        take(
            discord
                .fetch_own_channel_history(&DiscordChannelId::new(thread.clone()), since)
                .await,
            &mut contents,
        )?;
    }
    Ok(contents)
}

/// The people the check still has to read: every participant of the
/// restored events at the first run, also a person who left (they can have
/// returned after the backup). A later run drops a person who is left now:
/// the host removed them, and the bot sends them nothing.
fn unread_people(db: &Db, pending: &PendingRecovery) -> Result<Vec<String>, EngineError> {
    let mut people = Vec::new();
    let mut left = HashSet::new();
    for event_id in &pending.events {
        for participant in ParticipantRepo::list_for_event(db.conn(), event_id)? {
            if participant.membership == Membership::Left {
                left.insert(participant.user_id.clone());
            }
            if !people.contains(&participant.user_id) {
                people.push(participant.user_id);
            }
        }
    }
    Ok(match &pending.unread {
        None => people,
        Some(unread) => unread
            .iter()
            .filter(|user| !left.contains(*user))
            .cloned()
            .collect(),
    })
}

/// Run the restore check when one is waiting. `fallback` is the channel of
/// the private-thread fallback, when the host turned it on.
pub async fn recover(
    db: &Mutex<Db>,
    discord: &dyn DiscordPort,
    fallback: Option<&DiscordChannelId>,
    now: i64,
) -> Result<RecoveryOutcome, EngineError> {
    let (pending, unread, stored_bot) = {
        let db = lock(db);
        let Some(pending) = restore_recovery::pending(db.conn())? else {
            return Ok(RecoveryOutcome::NotNeeded);
        };
        let unread = unread_people(&db, &pending)?;
        (pending, unread, restore_recovery::bot_user(db.conn())?)
    };
    let since = pending.backup_at - SINCE_MARGIN_SECS;

    // The DMs belong to the bot account. Another account sees none of them.
    let bot = match discord.current_user_id().await {
        Ok(bot) => bot.0,
        Err(error) => {
            return block(db, block_reason(&error), unread.len(), now);
        }
    };
    if stored_bot.as_ref().is_some_and(|stored| *stored != bot) {
        return block(db, "other_bot", unread.len(), now);
    }

    // Read first. The lock is never held across a Discord call.
    let mut listed: BTreeMap<String, Vec<Timed>> = BTreeMap::new();
    let mut listing_failed = None;
    if let Some(channel) = fallback {
        match discord.fetch_own_threads(channel, since).await {
            Ok(threads) => {
                for thread in threads {
                    if !thread.history.complete {
                        listing_failed = Some("partial");
                        continue;
                    }
                    for member in thread.members {
                        listed
                            .entry(member.0)
                            .or_default()
                            .extend(timed(&thread.history.messages));
                    }
                }
            }
            Err(error) => listing_failed = Some(block_reason(&error)),
        }
    }
    let mut read: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut reason = listing_failed;
    for user in &unread {
        if listing_failed.is_some() {
            break;
        }
        let threads: Vec<String> = pending
            .threads
            .iter()
            .filter(|thread| &thread.user_id == user)
            .map(|thread| thread.thread_id.clone())
            .collect();
        match read_person(discord, user, &threads, since).await {
            Ok(mut contents) => {
                contents.extend(listed.remove(user).unwrap_or_default());
                // A thread that both stores and lists can repeat a message.
                contents.sort();
                contents.dedup();
                read.insert(user.clone(), in_order(contents));
            }
            Err(why) => {
                reason.get_or_insert(why);
            }
        }
    }

    let db = lock(db);
    let transaction = begin(&db)?;
    // The host or another run may have changed the state meanwhile.
    let Some(mut current) = restore_recovery::pending(&transaction)? else {
        return Ok(RecoveryOutcome::NotNeeded);
    };
    let turns = turns_of(&read);
    let mut found = apply(&transaction, &current.events, &turns, now)?;
    cancel_delivered_files(&transaction, &turns, now)?;
    // The later of a leave and a return wins.
    let leavers: Vec<String> = read
        .iter()
        .filter(|(_, contents)| last_membership(contents) == Some(true))
        .map(|(user, _)| user.clone())
        .collect();
    let returners: Vec<String> = read
        .iter()
        .filter(|(_, contents)| last_membership(contents) == Some(false))
        .map(|(user, _)| user.clone())
        .collect();
    return_after_backup(&transaction, &current.events, &returners, now)?;
    found.left = leavers.len();
    add(&mut current.found, &found);
    let still: Vec<String> = unread
        .iter()
        .filter(|user| !read.contains_key(*user))
        .cloned()
        .collect();
    current.unread = Some(still.clone());
    if !still.is_empty() {
        let block = RecoveryBlock {
            reason: reason.unwrap_or("unreadable").to_string(),
            participants: still.len(),
            at: now,
        };
        current.blocked = Some(block.clone());
        restore_recovery::set(&transaction, &current)?;
        transaction.commit().map_err(swap_db::DbError::from)?;
        leave_after_backup(&db, &current.events, &leavers, now)?;
        return Ok(RecoveryOutcome::Blocked(block));
    }
    let summary = RecoverySummary {
        at: now,
        ..current.found
    };
    for event_id in &current.events {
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
    restore_recovery::finish(
        &transaction,
        &FinishedRecovery {
            events: current.events.clone(),
            backup_at: current.backup_at,
            summary,
            checked: true,
        },
    )?;
    restore_recovery::remember_bot_user(&transaction, &bot)?;
    transaction.commit().map_err(swap_db::DbError::from)?;
    leave_after_backup(&db, &current.events, &leavers, now)?;
    Ok(RecoveryOutcome::Finished(summary))
}

fn add(total: &mut RecoverySummary, found: &RecoverySummary) {
    total.turns += found.turns;
    total.files += found.files;
    total.decisions += found.decisions;
    total.left += found.left;
}

/// Keep the reason when nothing could be read at all.
fn block(
    db: &Mutex<Db>,
    reason: &str,
    participants: usize,
    now: i64,
) -> Result<RecoveryOutcome, EngineError> {
    let block = RecoveryBlock {
        reason: reason.to_string(),
        participants,
        at: now,
    };
    let db = lock(db);
    if let Some(current) = restore_recovery::pending(db.conn())? {
        restore_recovery::set(
            db.conn(),
            &PendingRecovery {
                blocked: Some(block.clone()),
                ..current
            },
        )?;
    }
    Ok(RecoveryOutcome::Blocked(block))
}

/// The claims, submissions, and skips per (person, track), in message order.
fn turns_of(read: &BTreeMap<String, Vec<String>>) -> BTreeMap<(String, String), Turn> {
    let mut turns: BTreeMap<(String, String), Turn> = BTreeMap::new();
    for (user, contents) in read {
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
    turns
}

/// The last leave or return message: `Some(true)` for a leave.
fn last_membership(contents: &[String]) -> Option<bool> {
    contents.iter().rev().find_map(|content| {
        if left_evidence(content) {
            Some(true)
        } else if after_event_name(content).starts_with(WELCOME_TEXT) {
            Some(false)
        } else {
            None
        }
    })
}

/// A person who returned after the backup is active again, as they were
/// then. A person who is not left in the restored data needs nothing.
fn return_after_backup(
    conn: &swap_db::Connection,
    events: &[String],
    returners: &[String],
    now: i64,
) -> Result<(), EngineError> {
    for user in returners {
        for event_id in events {
            let Some(mut participant) = ParticipantRepo::get(conn, event_id, user)? else {
                continue;
            };
            if participant.membership != Membership::Left {
                continue;
            }
            participant.membership = participant.membership.transition_to(Membership::Active)?;
            participant.updated_at = now;
            ParticipantRepo::upsert(conn, &participant)?;
            AuditRepo::insert(
                conn,
                event_id,
                now,
                "worker",
                "Return found after restore",
                Some(&participant.display_name),
                &serde_json::json!({ "participantId": user }).to_string(),
            )?;
        }
    }
    Ok(())
}

/// A person who left after the backup leaves again, as they did then. The
/// leave runs its own transaction: it skips open turns and alerts the host.
fn leave_after_backup(
    db: &Db,
    events: &[String],
    leavers: &[String],
    now: i64,
) -> Result<(), EngineError> {
    for user in leavers {
        for event_id in events {
            match crate::leave::leave_event(
                db,
                event_id,
                user,
                crate::leave::LeaveActor::Participant,
                now,
            ) {
                Ok(_)
                | Err(EngineError::ParticipantLeft)
                | Err(EngineError::ParticipantNotFound(_)) => {}
                Err(error) => return Err(error),
            }
        }
    }
    Ok(())
}

/// Read one person who was not in the restored roster before the join is
/// accepted (D-090). `None`: no read is needed. `Some(Err)`: the DMs could
/// not be read; refuse the join for now.
pub async fn read_before_join(
    db: &Mutex<Db>,
    discord: &dyn DiscordPort,
    event_id: &str,
    user_id: &str,
) -> Result<Option<Result<Vec<String>, &'static str>>, EngineError> {
    let backup_at = {
        let db = lock(db);
        if ParticipantRepo::get(db.conn(), event_id, user_id)?.is_some() {
            return Ok(None);
        }
        let pending = restore_recovery::pending(db.conn())?
            .filter(|pending| pending.events.iter().any(|event| event == event_id))
            .map(|pending| pending.backup_at);
        let last = restore_recovery::last(db.conn())?
            .filter(|last| last.events.iter().any(|event| event == event_id))
            .map(|last| last.backup_at);
        match pending.or(last) {
            Some(backup_at) => backup_at,
            None => return Ok(None),
        }
    };
    Ok(Some(
        read_person(discord, user_id, &[], backup_at - SINCE_MARGIN_SECS)
            .await
            .map(in_order),
    ))
}

/// Write what the DMs of a late joiner prove, after the join.
pub fn apply_after_join(
    db: &Db,
    event_id: &str,
    user_id: &str,
    contents: Vec<String>,
    now: i64,
) -> Result<RecoverySummary, EngineError> {
    let read = BTreeMap::from([(user_id.to_string(), contents)]);
    let turns = turns_of(&read);
    let transaction = begin(db)?;
    let found = apply(&transaction, &[event_id.to_string()], &turns, now)?;
    cancel_delivered_files(&transaction, &turns, now)?;
    transaction.commit().map_err(swap_db::DbError::from)?;
    Ok(found)
}

/// Write what the messages prove, in the caller's transaction.
fn apply(
    transaction: &swap_db::Connection,
    events: &[String],
    turns: &BTreeMap<(String, String), Turn>,
    now: i64,
) -> Result<RecoverySummary, EngineError> {
    let mut summary = RecoverySummary {
        at: now,
        ..RecoverySummary::default()
    };
    for event_id in events {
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

/// The host chose "Send to the others": the bot sends again to every person
/// it has read. The unread people stay paused until a read succeeds or the
/// host removes them.
pub fn send_to_others(db: &Db, now: i64) -> Result<(), EngineError> {
    let transaction = begin(db)?;
    let pending = restore_recovery::pending(&transaction)?.ok_or(EngineError::NoRestoreCheck)?;
    let waiting = pending.unread.as_ref().map_or(0, Vec::len);
    for event_id in &pending.events {
        AuditRepo::insert(
            &transaction,
            event_id,
            now,
            "Host",
            "Restore check: send to the others",
            None,
            &serde_json::json!({ "waiting": waiting }).to_string(),
        )?;
    }
    restore_recovery::set(
        &transaction,
        &PendingRecovery {
            send_to_others: true,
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
            " {} a host decision.",
            if summary.decisions == 1 {
                "1 turn needs".to_string()
            } else {
                format!("{} turns need", summary.decisions)
            }
        ));
    }
    if summary.left > 0 {
        text.push_str(&format!(
            " {} after the backup and {} out of the event.",
            if summary.left == 1 {
                "1 person left".to_string()
            } else {
                format!("{} people left", summary.left)
            },
            if summary.left == 1 { "stays" } else { "stay" },
        ));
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
            "Restore check finished. 3 turns after the backup are back in the app. The app reads 1 sent file again from the DMs. 1 turn needs a host decision. The bot sends again now."
        );
        let none = summary_text(&RecoverySummary::default());
        assert!(none.starts_with("Restore check finished. 0 turns"));
    }

    #[test]
    fn a_leave_message_is_read_and_a_reply_after_a_leave_is_not() {
        assert!(left_evidence(LEFT_TEXT));
        assert!(!left_evidence(
            "You left this event. Ask the host to return."
        ));
        assert!(!left_evidence(
            "You skipped track SAAAA. Someone else gets it."
        ));
    }
}
