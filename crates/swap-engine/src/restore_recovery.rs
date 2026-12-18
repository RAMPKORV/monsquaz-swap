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
    self, FinishedRecovery, PendingRecovery, RecoveryBlock, RecoverySummary, TrackDelta,
};
use swap_db::{
    AssignmentRecord, AssignmentRepo, AuditRepo, Db, DeliveryRepo, FileRepo, ParticipantRepo,
    PlanRepo, SeenRepo, TrackRepo,
};
use swap_discord::{DiscordChannelId, DiscordError, DiscordPort, DiscordUserId, OwnHistory};

use crate::delivery::{NOTICE_PREFIX, PendingDelivery, enqueue_pending, enqueue_pending_once};
use crate::engine::{EngineError, begin, move_track, skip_in};

/// The check reads a little before the backup time, for clock skew.
const SINCE_MARGIN_SECS: i64 = 600;

/// The answer to a button or command while the bot checks its messages.
pub const PAUSE_TEXT: &str = "The bot is checking its messages. Try again in a few minutes.";

/// The leave message, a DM so that the check can read it (D-090). D-107: it
/// keeps the start that the check reads, promises the reveal message, and
/// offers the one press that asks the host for a restore.
pub const LEFT_TEXT: &str = "You are marked as left in the swap. Your seed and past credits stay. You get the reveal message at the end. The bot sends you nothing else before that, unless you or the host asks you back. Press Ask the host to restore me if you want back in.";

/// The return message after a restore invitation, a DM so that the check
/// can read it (D-090). The later of a leave and a return wins.
pub const WELCOME_TEXT: &str =
    "Welcome back. You get your planned turns again from the next round that opens.";

/// The return message in the queue, which has no rounds (S7).
pub const WELCOME_TEXT_QUEUE: &str =
    "Welcome back. Your next offer arrives in this chat when the queue has a track for you.";

/// The queue has stopped or finished: no offer can arrive.
pub const WELCOME_TEXT_QUEUE_OVER: &str = "Welcome back. You are in the event again. The queue is stopped or done, so no more offers come. The reveal message lists what you edited.";

/// The start that both return messages share; the check reads it.
const WELCOME_START: &str = "Welcome back.";

/// The return message for the event mode.
pub fn welcome_text(queue: bool, queue_over: bool) -> &'static str {
    if queue {
        if queue_over {
            WELCOME_TEXT_QUEUE_OVER
        } else {
            WELCOME_TEXT_QUEUE
        }
    } else {
        WELCOME_TEXT
    }
}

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

impl Evidence {
    fn byte(self) -> u8 {
        match self {
            Self::Claimed => b'c',
            Self::Submitted => b's',
            Self::Skipped => b'k',
        }
    }

    fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            b'c' => Some(Self::Claimed),
            b's' => Some(Self::Submitted),
            b'k' => Some(Self::Skipped),
            _ => None,
        }
    }
}

/// HMAC-SHA256 (RFC 2104) over the parts, with the event secret as the key.
fn hmac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let mut inner = Sha256::new();
    inner.update(block.map(|byte| byte ^ 0x36));
    for part in parts {
        inner.update(part);
    }
    let mut outer = Sha256::new();
    outer.update(block.map(|byte| byte ^ 0x5c));
    outer.update(inner.finalize());
    outer.finalize().into()
}

const TAG_BYTES: usize = 8;
const BASE64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn base64url(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let value = chunk.iter().enumerate().fold(0u32, |value, (index, byte)| {
            value | (u32::from(*byte) << (16 - 8 * index))
        });
        for index in 0..=chunk.len() {
            out.push(char::from(
                BASE64URL[((value >> (18 - 6 * index)) & 63) as usize],
            ));
        }
    }
    out
}

fn from_base64url(text: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut value = 0u32;
    let mut bits = 0;
    for character in text.bytes() {
        let digit = BASE64URL.iter().position(|known| *known == character)? as u32;
        value = (value << 6) | digit;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((value >> bits) as u8);
            value &= (1 << bits) - 1;
        }
    }
    Some(bytes)
}

/// The sealed track token on an evidence button (D-113). Participants never
/// see a track code, so restore recovery cannot read the code from the text.
/// The token holds the evidence kind and the code, encrypted with a stream
/// from the event secret, and a tag over the recipient. Only the app with the
/// secret can open it, and a token copied to another person does not open.
pub fn seal_evidence(secret: &str, user_id: &str, kind: Evidence, code: &str) -> String {
    let mut plain = vec![kind.byte()];
    plain.extend_from_slice(code.as_bytes());
    let tag = hmac(
        secret.as_bytes(),
        &[b"msw-seal-tag-v1:", user_id.as_bytes(), b":", &plain],
    );
    let tag = &tag[..TAG_BYTES];
    let stream = hmac(secret.as_bytes(), &[b"msw-seal-stream-v1:", tag]);
    let mut sealed = tag.to_vec();
    sealed.extend(
        plain
            .iter()
            .zip(stream.iter())
            .map(|(byte, key)| byte ^ key),
    );
    base64url(&sealed)
}

/// Open a sealed token for this recipient, or `None` when the secret, the
/// person, or the token does not match.
pub fn open_evidence(secret: &str, user_id: &str, token: &str) -> Option<(String, Evidence)> {
    let sealed = from_base64url(token)?;
    if sealed.len() <= TAG_BYTES + 1 || sealed.len() > TAG_BYTES + 32 {
        return None;
    }
    let (tag, body) = sealed.split_at(TAG_BYTES);
    let stream = hmac(secret.as_bytes(), &[b"msw-seal-stream-v1:", tag]);
    let plain: Vec<u8> = body
        .iter()
        .zip(stream.iter())
        .map(|(byte, key)| byte ^ key)
        .collect();
    let expected = hmac(
        secret.as_bytes(),
        &[b"msw-seal-tag-v1:", user_id.as_bytes(), b":", &plain],
    );
    // A plain compare is enough: the tag guards a restore read, not a login.
    if expected[..TAG_BYTES] != *tag {
        return None;
    }
    let kind = Evidence::from_byte(plain[0])?;
    let code = std::str::from_utf8(&plain[1..]).ok()?;
    is_code(code).then(|| (code.to_string(), kind))
}

/// The button that carries a sealed token. It is the Leave button that the
/// message shows anyway, so the token adds no noise (D-113). Without a secret
/// the button carries no token.
pub(crate) fn evidence_button(
    conn: &swap_db::Connection,
    event_id: &str,
    user_id: &str,
    kind: Evidence,
    code: &str,
) -> Vec<swap_discord::Button> {
    let secret = swap_db::EventRepo::secret_hex(conn, event_id)
        .ok()
        .flatten();
    evidence_button_with(event_id, secret.as_deref(), user_id, kind, code)
}

/// [`evidence_button`] with the secret already read.
pub(crate) fn evidence_button_with(
    event_id: &str,
    secret: Option<&str>,
    user_id: &str,
    kind: Evidence,
    code: &str,
) -> Vec<swap_discord::Button> {
    let token = secret.map(|secret| seal_evidence(secret, user_id, kind, code));
    swap_discord::CustomId::new(event_id, swap_discord::Action::Leave, token)
        .or_else(|_| swap_discord::CustomId::new(event_id, swap_discord::Action::Leave, None))
        .map(|custom_id| {
            vec![swap_discord::Button {
                custom_id: custom_id.to_string(),
                label: "Leave event".to_string(),
                style: swap_discord::ButtonStyle::Secondary,
            }]
        })
        .unwrap_or_default()
}

/// Read the sealed token of one message, for one person, with the secrets
/// of the restored events.
fn token_evidence(
    custom_ids: &[String],
    user_id: &str,
    secrets: &[String],
) -> Option<(String, Evidence)> {
    custom_ids.iter().find_map(|raw| {
        let custom_id = swap_discord::CustomId::parse(raw).ok()?;
        let token = custom_id.token()?;
        secrets
            .iter()
            .find_map(|secret| open_evidence(secret, user_id, token))
    })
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
    content.starts_with("You are marked as left in the swap.")
        || content.starts_with("You left the swap.")
        || content.starts_with("You left the event.")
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
    /// A skip with no claim in the DM. The skip happened after the backup,
    /// so the turn must not stay open (MSW-272).
    skipped_before_claim: bool,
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

/// One bot message with its place in time. Discord message ids grow with
/// time, so the digits of the id order the DM and the thread messages
/// together. The custom ids carry the sealed track token (D-113).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReadMessage {
    order: u64,
    content: String,
    custom_ids: Vec<String>,
}

type Timed = ReadMessage;

fn order_of(message_id: &str) -> u64 {
    message_id
        .chars()
        .filter(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap_or(0)
}

fn timed(messages: &[swap_discord::ChannelMessage]) -> impl Iterator<Item = Timed> + '_ {
    messages.iter().map(|message| ReadMessage {
        order: order_of(&message.message_id.0),
        content: message.content.clone(),
        custom_ids: message.custom_ids.clone(),
    })
}

/// The messages in time order.
fn in_order(mut messages: Vec<Timed>) -> Vec<ReadMessage> {
    messages.sort_by_key(|message| message.order);
    messages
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
        match discord
            .fetch_own_channel_history(&DiscordChannelId::new(thread.clone()), since)
            .await
        {
            Ok(history) => {
                if !history.complete {
                    return Err("partial");
                }
                contents.extend(timed(&history.messages));
            }
            // A thread that the person deleted, or that Discord no longer
            // lets the bot read, holds no evidence. Skip it so the restore
            // check can finish; a transport or rate limit still blocks.
            Err(error) if thread_gone(&error) => {}
            Err(error) => return Err(block_reason(&error)),
        }
    }
    Ok(contents)
}

/// True when a stored fallback thread no longer exists. The live adapter maps
/// an unknown channel to the Discord code 10003.
fn thread_gone(error: &DiscordError) -> bool {
    matches!(
        error,
        DiscordError::MissingAccess | DiscordError::UnknownMessage
    ) || matches!(error, DiscordError::Other(message) if message.contains("10003"))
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
    let mut read: BTreeMap<String, Vec<ReadMessage>> = BTreeMap::new();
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
    let turns = turns_of(&read, &secrets(&transaction, &current.events)?);
    let applied = apply(&transaction, &current.events, &turns, now)?;
    let mut found = applied.summary;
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
    let reconciliation = swap_db::restore_recovery::reconcile(
        &current.baseline,
        &restore_recovery::track_versions(&transaction)?,
        &applied.resurrected,
        &[],
    );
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
                content: summary_text_with(&summary, &reconciliation, &|delta| {
                    crate::copy::track_label(&transaction, &delta.event_id, &delta.track_code)
                }),
            },
            now,
        )?;
        tell_affected(&transaction, event_id, &current.loss, now)?;
    }
    restore_recovery::finish(
        &transaction,
        &FinishedRecovery {
            events: current.events.clone(),
            backup_at: current.backup_at,
            summary,
            reconciliation,
            baseline: current.baseline.clone(),
            resurrected: applied.resurrected.clone(),
            checked: true,
            threads: current.threads.clone(),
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

/// The secrets of the restored events, to open sealed tokens (D-113).
fn secrets(conn: &swap_db::Connection, events: &[String]) -> Result<Vec<String>, EngineError> {
    let mut secrets = Vec::new();
    for event_id in events {
        secrets.extend(swap_db::EventRepo::secret_hex(conn, event_id)?);
    }
    Ok(secrets)
}

/// The claims, submissions, and skips per (person, track), in message order.
/// The sealed token wins; the text forms stay for messages sent before it.
fn turns_of(
    read: &BTreeMap<String, Vec<ReadMessage>>,
    secrets: &[String],
) -> BTreeMap<(String, String), Turn> {
    let mut turns: BTreeMap<(String, String), Turn> = BTreeMap::new();
    for (user, messages) in read {
        for message in messages {
            let Some((code, kind)) = token_evidence(&message.custom_ids, user, secrets)
                .or_else(|| evidence(&message.content))
            else {
                continue;
            };
            let turn = turns.entry((user.clone(), code)).or_default();
            match kind {
                Evidence::Claimed => {
                    turn.claimed = true;
                    turn.skipped_after_claim = false;
                    turn.skipped_before_claim = false;
                }
                Evidence::Submitted => {
                    turn.submitted = true;
                    turn.skipped_after_claim = false;
                    turn.skipped_before_claim = false;
                }
                Evidence::Skipped => {
                    turn.skipped_after_claim = turn.claimed && !turn.submitted;
                    turn.skipped_before_claim = !turn.claimed && !turn.submitted;
                }
            }
        }
    }
    turns
}

/// The last leave or return message: `Some(true)` for a leave.
fn last_membership(messages: &[ReadMessage]) -> Option<bool> {
    messages.iter().rev().find_map(|message| {
        let content = &message.content;
        if left_evidence(content) {
            Some(true)
        } else if after_event_name(content).starts_with(WELCOME_START) {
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
) -> Result<Option<Result<Vec<ReadMessage>, &'static str>>, EngineError> {
    let (backup_at, threads) = {
        let db = lock(db);
        if ParticipantRepo::get(db.conn(), event_id, user_id)?.is_some() {
            return Ok(None);
        }
        let pending = restore_recovery::pending(db.conn())?
            .filter(|pending| pending.events.iter().any(|event| event == event_id));
        let last = restore_recovery::last(db.conn())?
            .filter(|last| last.events.iter().any(|event| event == event_id));
        let backup_at = match pending.as_ref().map(|pending| pending.backup_at) {
            Some(backup_at) => Some(backup_at),
            None => last.as_ref().map(|last| last.backup_at),
        };
        let Some(backup_at) = backup_at else {
            return Ok(None);
        };
        // D-127: a person who joined after the backup with closed DMs has
        // their sealed claim in a private thread. The restored DB does not
        // know that thread, so the pending state carries the ids from the
        // replaced data. Read the stored row too, for a thread that exists in
        // the restored copy.
        let mut threads: Vec<String> = pending
            .as_ref()
            .map(|pending| {
                pending
                    .threads
                    .iter()
                    .filter(|thread| {
                        thread.user_id == user_id
                            && (thread.event_id.is_empty() || thread.event_id == event_id)
                    })
                    .map(|thread| thread.thread_id.clone())
                    .collect()
            })
            .unwrap_or_default();
        if let Some(last) = &last {
            threads.extend(
                last.threads
                    .iter()
                    .filter(|thread| {
                        thread.user_id == user_id
                            && (thread.event_id.is_empty() || thread.event_id == event_id)
                    })
                    .map(|thread| thread.thread_id.clone()),
            );
        }
        threads.extend(
            swap_db::FallbackThreadRepo::list_for_event(db.conn(), event_id)?
                .into_iter()
                .filter(|thread| thread.user_id == user_id)
                .map(|thread| thread.thread_id),
        );
        if let Some(thread) = DeliveryRepo::fallback_thread_for(db.conn(), event_id, user_id)? {
            threads.push(thread);
        }
        threads.sort();
        threads.dedup();
        // D-127: the live path must recognize the thread too. Store the
        // carried thread for this event unless a row already exists.
        if swap_db::FallbackThreadRepo::get(db.conn(), event_id, user_id)?.is_none()
            && let Some(thread) = threads.first()
        {
            swap_db::FallbackThreadRepo::insert(db.conn(), event_id, user_id, thread, backup_at)?;
        }
        (backup_at, threads)
    };
    Ok(Some(
        read_person(discord, user_id, &threads, backup_at - SINCE_MARGIN_SECS)
            .await
            .map(in_order),
    ))
}

/// Write what the DMs of a late joiner prove, after the join.
pub fn apply_after_join(
    db: &Db,
    event_id: &str,
    user_id: &str,
    contents: Vec<ReadMessage>,
    now: i64,
) -> Result<RecoverySummary, EngineError> {
    let read = BTreeMap::from([(user_id.to_string(), contents)]);
    let transaction = begin(db)?;
    let turns = turns_of(&read, &secrets(&transaction, &[event_id.to_string()])?);
    let found = apply(&transaction, &[event_id.to_string()], &turns, now)?;
    cancel_delivered_files(&transaction, &turns, now)?;
    transaction.commit().map_err(swap_db::DbError::from)?;
    Ok(found.summary)
}

/// What the messages prove, in the caller's transaction.
#[derive(Debug, Default)]
struct Applied {
    summary: RecoverySummary,
    /// Tracks where a skip after the backup left a turn that the rebuilt
    /// chain still holds open (MSW-272). The host decides.
    resurrected: Vec<String>,
}

/// Write what the messages prove, in the caller's transaction.
fn apply(
    transaction: &swap_db::Connection,
    events: &[String],
    turns: &BTreeMap<(String, String), Turn>,
    now: i64,
) -> Result<Applied, EngineError> {
    let mut applied = Applied {
        summary: RecoverySummary {
            at: now,
            ..RecoverySummary::default()
        },
        resurrected: Vec::new(),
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
            if !codes.contains(code) || !people.contains(user) {
                continue;
            }
            if turn.skipped_before_claim
                && !turn.claimed
                && !turn.submitted
                && !SeenRepo::has(transaction, event_id, code, user)?
                && AssignmentRepo::list_for_event(transaction, event_id)?
                    .into_iter()
                    .any(|assignment| {
                        &assignment.participant_id == user
                            && &assignment.track_code == code
                            && assignment.status == AssignmentStatus::Offered
                    })
                && !applied.resurrected.iter().any(|track| track == code)
            {
                // The skip is newer than the backup. Nothing is changed here:
                // the chain still holds the turn, so the host decides.
                applied.resurrected.push(code.clone());
                AuditRepo::insert(
                    transaction,
                    event_id,
                    now,
                    "worker",
                    "Skip found after restore",
                    Some(code),
                    &serde_json::json!({
                        "trackCode": code,
                        "participantId": user,
                        "reason": "The turn is still open in the restored copy.",
                    })
                    .to_string(),
                )?;
            }
            if !(turn.claimed || turn.submitted)
                || SeenRepo::has(transaction, event_id, code, user)?
            {
                continue;
            }
            let summary = &mut applied.summary;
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
    Ok(applied)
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

/// The host chooses which version is current for one track after the check
/// (MSW-272). `backup` keeps the version that the backup holds and removes the
/// versions that only the rebuilt chain has. `rebuilt` keeps the chain that
/// the DMs rebuilt. Nothing changes until the host calls this.
pub fn choose_version(
    db: &Db,
    track_code: &str,
    choice: &str,
    now: i64,
) -> Result<FinishedRecovery, EngineError> {
    if !matches!(choice, "rebuilt" | "backup") {
        return Err(EngineError::ChooseVersion);
    }
    let transaction = begin(db)?;
    let mut last = restore_recovery::last(&transaction)?.ok_or(EngineError::NoRestoreCheck)?;
    let live = reconciliation(&transaction)?;
    let Some(delta) = live
        .iter()
        .find(|delta| delta.track_code == track_code)
        .cloned()
    else {
        return Err(EngineError::NoTrackReconciliation(track_code.to_string()));
    };
    let event_id = delta.event_id.clone();
    let backup_version = delta.backup_version;
    let side = delta.direction.clone();
    if choice == "backup" && side == "ahead" {
        let dropped = FileRepo::delete_above(&transaction, &event_id, track_code, backup_version)?;
        AuditRepo::insert(
            &transaction,
            &event_id,
            now,
            "Host",
            "Restore reconciliation: backup version kept",
            Some(&crate::copy::track_label(
                &transaction,
                &event_id,
                track_code,
            )),
            &serde_json::json!({
                "trackCode": track_code,
                "backupVersion": backup_version,
                "direction": side,
                "droppedVersions": dropped.len(),
                "droppedFiles": dropped,
            })
            .to_string(),
        )?;
    } else if choice == "backup" && side == "behind" {
        // The rebuilt chain holds a turn that the DMs say is skipped. The
        // host keeps the backup, so the skip applies now (MSW-272).
        let open = AssignmentRepo::list_for_event(&transaction, &event_id)?
            .into_iter()
            .find(|assignment| {
                assignment.track_code == track_code
                    && assignment.status == AssignmentStatus::Offered
            });
        if let Some(assignment) = open {
            skip_in(
                &transaction,
                &assignment,
                "the host kept the backup version",
                now,
            )?;
        }
        AuditRepo::insert(
            &transaction,
            &event_id,
            now,
            "Host",
            "Restore reconciliation: backup version kept",
            Some(&crate::copy::track_label(
                &transaction,
                &event_id,
                track_code,
            )),
            &serde_json::json!({
                "trackCode": track_code,
                "direction": side,
                "skipApplied": true,
            })
            .to_string(),
        )?;
    } else {
        AuditRepo::insert(
            &transaction,
            &event_id,
            now,
            "Host",
            "Restore reconciliation: choice kept",
            Some(&crate::copy::track_label(
                &transaction,
                &event_id,
                track_code,
            )),
            &serde_json::json!({
                "trackCode": track_code,
                "choice": choice,
                "direction": side,
                "backupVersion": backup_version,
                "rebuiltVersion": delta.rebuilt_version,
            })
            .to_string(),
        )?;
    }
    last.reconciliation = live;
    if let Some(entry) = last
        .reconciliation
        .iter_mut()
        .find(|entry| entry.track_code == track_code)
    {
        entry.choice = Some(choice.to_string());
    }
    restore_recovery::remember_finished(&transaction, &last)?;
    transaction.commit().map_err(swap_db::DbError::from)?;
    Ok(last)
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

/// The live comparison of the chain rebuilt from the DMs with the backup
/// (MSW-272). A file that the DM backfill re-reads after the check changes the
/// answer, so the host asks again instead of trusting one stored list.
pub fn reconciliation(conn: &swap_db::Connection) -> Result<Vec<TrackDelta>, EngineError> {
    let Some(last) = restore_recovery::last(conn)? else {
        return Ok(Vec::new());
    };
    let rebuilt = restore_recovery::track_versions(conn)?;
    Ok(swap_db::restore_recovery::reconcile(
        &last.baseline,
        &rebuilt,
        &last.resurrected,
        &last.reconciliation,
    ))
}

/// Tell each person that a lost change named once, after the check (MSW-272).
/// The text names only that person's own changes.
fn tell_affected(
    conn: &swap_db::Connection,
    event_id: &str,
    loss: &swap_db::backup::LossReport,
    now: i64,
) -> Result<(), EngineError> {
    for person in &loss.people {
        let own: Vec<&swap_db::backup::LossEntry> = loss
            .entries
            .iter()
            .filter(|entry| entry.kind != "leave")
            .filter(|entry| entry.event_id == event_id)
            .filter(|entry| entry.participant_id.as_deref() == Some(person.user_id.as_str()))
            .collect();
        if own.is_empty() {
            continue;
        }
        // S11: an extension that went back names the deadline that holds now.
        let due_at =
            swap_db::AssignmentRepo::latest_for_participant(conn, event_id, &person.user_id)?
                .filter(|turn| {
                    matches!(
                        turn.status,
                        swap_core::AssignmentStatus::Claimed | swap_core::AssignmentStatus::Overdue
                    )
                })
                .and_then(|turn| turn.due_at);
        // The line that asks for the file again must carry the @mention line
        // in a private fallback thread (D-122, R5 participant M4).
        let asks_for_file = loss_asks_for_file(&own);
        // The restore time is the occurrence, so a second restore with the
        // same words still tells the person again (D-127).
        enqueue_pending_once(
            conn,
            event_id,
            &PendingDelivery::Dm {
                user_id: person.user_id.clone(),
                content: loss_dm_text(&own, due_at),
                file_ask: asks_for_file,
            },
            &format!("restore-loss:{now}"),
            now,
        )?;
    }
    Ok(())
}

/// The group of a lost change, in the words that the person reads, with
/// the one next step when there is one (S11).
fn loss_line(entry: &swap_db::backup::LossEntry, due_at: Option<i64>) -> String {
    let what = match entry.kind.as_str() {
        "extension" => "Your extension",
        "skip" => "Your skip",
        "reassignment" => "Your turn plan",
        "title" => "Your track title",
        "seed" => "Your seed change",
        "quarantine" => "The version you sent",
        "turn" => "Your turn",
        "delivery" => "A message to you",
        _ => "A change to you",
    };
    let next = match entry.kind.as_str() {
        "skip" => {
            "You hold this track again. Send your file or press Skip on its card.".to_string()
        }
        "turn" | "quarantine" => "Send your file again.".to_string(),
        "extension" => due_at.map_or_else(
            || "Your track card shows your deadline.".to_string(),
            |due_at| format!("Your deadline is <t:{due_at}:f>."),
        ),
        _ => String::new(),
    };
    // D-113: the line names the kind of change, never the track code.
    if next.is_empty() {
        format!("{what} went back.")
    } else {
        format!("{what} went back. {next}")
    }
}

/// True when the loss DM asks the person to send a file, so the thread copy
/// must carry the @mention line (D-122).
fn loss_asks_for_file(own: &[&swap_db::backup::LossEntry]) -> bool {
    own.iter()
        .any(|entry| matches!(entry.kind.as_str(), "skip" | "turn" | "quarantine"))
}

/// The one DM to a person that a restore touched (MSW-272).
fn loss_dm_text(own: &[&swap_db::backup::LossEntry], due_at: Option<i64>) -> String {
    let mut text = String::from(
        "The host restored the swap from an earlier copy. These changes to you went back:",
    );
    for entry in own.iter().take(5) {
        text.push_str("\n- ");
        text.push_str(&loss_line(entry, due_at));
    }
    if own.len() > 5 {
        text.push_str(&format!(
            "\n- {} more change{}.",
            own.len() - 5,
            if own.len() - 5 == 1 { "" } else { "s" }
        ));
    }
    text.push_str(" Ask the host if something looks wrong.");
    text
}

/// The one host summary after the check. This form names a track by its code;
/// the host alert uses [`summary_text_with`] and the seed owner (D-113).
pub fn summary_text(summary: &RecoverySummary, reconciliation: &[TrackDelta]) -> String {
    summary_text_with(summary, reconciliation, &|delta| delta.track_code.clone())
}

/// The host summary with a name for each track that differs.
pub fn summary_text_with(
    summary: &RecoverySummary,
    reconciliation: &[TrackDelta],
    label: &dyn Fn(&TrackDelta) -> String,
) -> String {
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
    if !reconciliation.is_empty() {
        let open = reconciliation
            .iter()
            .filter(|delta| delta.choice.is_none())
            .count();
        if open > 0 {
            text.push_str(&format!(
                " {} {} a version that differs from the backup. The host decides.",
                count(open, "track", "tracks"),
                if open == 1 { "has" } else { "have" },
            ));
            let named: Vec<String> = reconciliation
                .iter()
                .filter(|delta| delta.choice.is_none())
                .take(6)
                .map(|delta| format!("{} ({})", label(delta), delta.direction))
                .collect();
            let noun = if named.len() == 1 { "Track" } else { "Tracks" };
            text.push_str(&format!(" {noun} {}.", named.join(", ")));
        }
    }
    text.push_str(" The bot sends again now.");
    text
}

#[cfg(test)]
mod tests {
    // scenario: A restore loss DM gives the next step
    #[test]
    fn a_loss_line_gives_the_next_step() {
        let entry = |kind: &str| swap_db::backup::LossEntry {
            event_id: "evt-1".to_string(),
            kind: kind.to_string(),
            action: String::new(),
            at: 1,
            track_code: Some("S7F3A".to_string()),
            participant_id: Some("u1".to_string()),
            participant_name: None,
            subject: None,
        };
        let (skip, turn, extension, title) = (
            entry("skip"),
            entry("turn"),
            entry("extension"),
            entry("title"),
        );
        let text = super::loss_dm_text(&[&skip, &turn, &extension, &title], Some(99));
        assert!(
            text.contains("Your skip went back. You hold this track again. Send your file or press Skip on its card."),
            "{text}"
        );
        assert!(
            text.contains("Your turn went back. Send your file again."),
            "{text}"
        );
        assert!(
            text.contains("Your extension went back. Your deadline is <t:99:f>."),
            "{text}"
        );
        assert!(text.contains("Your track title went back."), "{text}");
        assert!(!text.contains("S7F3A"), "{text}");
        // Only a line that asks for a file carries the thread mention line.
        assert!(super::loss_asks_for_file(&[&skip]));
        assert!(super::loss_asks_for_file(&[&turn]));
        assert!(!super::loss_asks_for_file(&[&extension, &title]));
    }

    use super::*;

    #[test]
    fn the_summary_counts_turns_files_and_decisions() {
        let text = summary_text(
            &RecoverySummary {
                turns: 3,
                files: 1,
                decisions: 1,
                ..RecoverySummary::default()
            },
            &[],
        );
        assert_eq!(
            text,
            "Restore check finished. 3 turns after the backup are back in the app. The app reads 1 sent file again from the DMs. 1 turn needs a host decision. The bot sends again now."
        );
        let none = summary_text(&RecoverySummary::default(), &[]);
        assert!(none.starts_with("Restore check finished. 0 turns"));
    }

    #[test]
    fn the_summary_names_each_track_that_differs_and_its_direction() {
        let text = summary_text(
            &RecoverySummary::default(),
            &[
                TrackDelta {
                    event_id: "evt-1".to_string(),
                    track_code: "S7F3A".to_string(),
                    direction: "ahead".to_string(),
                    backup_version: 3,
                    rebuilt_version: 4,
                    reason: "A file that the bot read again is the latest version.".to_string(),
                    choice: None,
                },
                TrackDelta {
                    event_id: "evt-1".to_string(),
                    track_code: "SZH9NU".to_string(),
                    direction: "behind".to_string(),
                    backup_version: 2,
                    rebuilt_version: 2,
                    reason: "A skip after the backup left this turn open.".to_string(),
                    choice: None,
                },
            ],
        );
        assert!(
            text.contains("2 tracks have a version that differs from the backup"),
            "{text}"
        );
        assert!(
            text.contains("Tracks S7F3A (ahead), SZH9NU (behind)."),
            "{text}"
        );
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
