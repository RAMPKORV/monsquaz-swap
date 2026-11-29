//! The durable restore recovery state (D-090).
//!
//! A backup does not know the tracks that the bot sent after it. A restore
//! of an event past the roster lock therefore stops every send until the bot
//! reads its own Discord messages and marks those tracks as seen. The state
//! lives in the `meta` table of the restored database, so it survives a
//! restart and a later backup carries it.

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::DbError;
use crate::repos::MetaRepo;

/// The meta key of the pending state. No row means that sending can run.
pub const PENDING_KEY: &str = "restore_recovery.pending";
/// The meta key of the last finished recovery: its summary, the events, and
/// the backup time. A later join to such an event reads the DMs first.
pub const LAST_KEY: &str = "restore_recovery.last";
/// The meta key of the bot user id that this database belongs to.
pub const BOT_KEY: &str = "bot.user_id";

/// Why the bot could not finish the check. The host sees the matching text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryBlock {
    /// `offline`, `no_access`, `unreadable`, `partial`, or `other_bot`.
    pub reason: String,
    /// How many participants the bot could not read.
    pub participants: usize,
    pub at: i64,
}

/// One private fallback thread and the participant it was for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KnownThread {
    pub thread_id: String,
    pub user_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingRecovery {
    /// The events past the roster lock when the backup was made.
    pub events: Vec<String>,
    pub backup_at: i64,
    pub restored_at: i64,
    pub blocked: Option<RecoveryBlock>,
    /// The host chose "Send to the others": only `unread` people wait.
    #[serde(default)]
    pub send_to_others: bool,
    /// People whose DMs the check has not read yet. `None` until the first
    /// run lists them.
    #[serde(default)]
    pub unread: Option<Vec<String>>,
    /// Fallback threads from the replaced and the restored data.
    #[serde(default)]
    pub threads: Vec<KnownThread>,
    /// The counts so far; the summary at the end.
    #[serde(default)]
    pub found: RecoverySummary,
}

impl PendingRecovery {
    /// True when nothing may reach `user_id` yet.
    pub fn holds(&self, user_id: &str) -> bool {
        !self.send_to_others
            || self
                .unread
                .as_ref()
                .is_none_or(|unread| unread.iter().any(|user| user == user_id))
    }
}

/// What the recovery found. The host sees it as one summary.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoverySummary {
    /// Turns after the backup that the app now knows again.
    pub turns: usize,
    /// Files that participants sent after the backup. The app reads them again
    /// from the DMs when a turn is open for them.
    pub files: usize,
    /// Turns that need a host decision, for example in a round that the
    /// backup does not have.
    pub decisions: usize,
    /// People who left after the backup.
    #[serde(default)]
    pub left: usize,
    pub at: i64,
}

/// The last finished check, kept for a late join to the same events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FinishedRecovery {
    pub events: Vec<String>,
    pub backup_at: i64,
    pub summary: RecoverySummary,
    /// False for a restore before the roster lock: no check ran.
    #[serde(default)]
    pub checked: bool,
}

fn events_in(conn: &Connection, states: &str) -> Result<Vec<String>, DbError> {
    let mut statement = conn.prepare(&format!(
        "SELECT id FROM events WHERE state IN ({states}) ORDER BY created_at, id"
    ))?;
    let events = statement
        .query_map(params![], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(events)
}

/// Mark every event past the roster lock as pending. Returns true when at
/// least one event needs the check. An event before the roster lock needs
/// no check; it is kept as restored, so a later join reads the DMs first.
pub fn mark_pending(
    conn: &Connection,
    backup_at: i64,
    now: i64,
    threads: Vec<KnownThread>,
) -> Result<bool, DbError> {
    let events = events_in(conn, "'active', 'paused'")?;
    if events.is_empty() {
        let early = events_in(conn, "'draft', 'signup', 'schedule_review'")?;
        if !early.is_empty() {
            let value = serde_json::to_string(&FinishedRecovery {
                events: early,
                backup_at,
                summary: RecoverySummary {
                    at: now,
                    ..RecoverySummary::default()
                },
                checked: false,
            })?;
            MetaRepo::set(conn, LAST_KEY, &value)?;
        }
        return Ok(false);
    }
    let mut threads = threads;
    threads.extend(known_threads(conn)?);
    threads.sort_by(|left, right| left.thread_id.cmp(&right.thread_id));
    threads.dedup_by(|left, right| left.thread_id == right.thread_id);
    set(
        conn,
        &PendingRecovery {
            events,
            backup_at,
            restored_at: now,
            threads,
            ..PendingRecovery::default()
        },
    )?;
    Ok(true)
}

/// Every fallback thread that a delivery row names, with its recipient.
pub fn known_threads(conn: &Connection) -> Result<Vec<KnownThread>, DbError> {
    let mut statement = conn.prepare(
        "SELECT DISTINCT fallback_thread_id, recipient_id FROM deliveries
         WHERE fallback_thread_id IS NOT NULL AND fallback_thread_id <> ''
           AND recipient_id IS NOT NULL
         ORDER BY fallback_thread_id",
    )?;
    let rows = statement
        .query_map(params![], |row| {
            Ok(KnownThread {
                thread_id: row.get(0)?,
                user_id: row.get(1)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn pending(conn: &Connection) -> Result<Option<PendingRecovery>, DbError> {
    MetaRepo::get(conn, PENDING_KEY)?
        .filter(|value| !value.is_empty())
        .map(|value| serde_json::from_str(&value).map_err(DbError::from))
        .transpose()
}

pub fn is_pending(conn: &Connection) -> Result<bool, DbError> {
    Ok(pending(conn)?.is_some())
}

/// True when nothing may reach `user_id`: a check waits for all, or for
/// this person after "Send to the others".
pub fn holds(conn: &Connection, user_id: &str) -> Result<bool, DbError> {
    Ok(pending(conn)?.is_some_and(|pending| pending.holds(user_id)))
}

pub fn set(conn: &Connection, state: &PendingRecovery) -> Result<(), DbError> {
    let value = serde_json::to_string(state)?;
    MetaRepo::set(conn, PENDING_KEY, &value)
}

/// End the pending state and keep the summary for the host.
pub fn finish(conn: &Connection, finished: &FinishedRecovery) -> Result<(), DbError> {
    conn.execute("DELETE FROM meta WHERE key = ?1", params![PENDING_KEY])?;
    let value = serde_json::to_string(finished)?;
    MetaRepo::set(conn, LAST_KEY, &value)
}

pub fn last(conn: &Connection) -> Result<Option<FinishedRecovery>, DbError> {
    // An older format without events is not usable for a late join.
    Ok(MetaRepo::get(conn, LAST_KEY)?.and_then(|value| serde_json::from_str(&value).ok()))
}

pub fn bot_user(conn: &Connection) -> Result<Option<String>, DbError> {
    Ok(conn
        .query_row(
            "SELECT value FROM meta WHERE key = ?1",
            params![BOT_KEY],
            |row| row.get(0),
        )
        .optional()?)
}

/// Store the bot user id when none is stored yet.
pub fn remember_bot_user(conn: &Connection, user_id: &str) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO NOTHING",
        params![BOT_KEY, user_id],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Db;

    #[test]
    fn only_an_event_past_the_roster_lock_is_pending() {
        let db = Db::open_in_memory().unwrap();
        db.conn()
            .execute_batch(
                "INSERT INTO events (id, name, state, seed, settings_json, created_at, updated_at)
                 VALUES ('draft', 'D', 'signup', 1, '{}', 1, 1);",
            )
            .unwrap();
        assert!(!mark_pending(db.conn(), 5, 10, Vec::new()).unwrap());
        assert!(!is_pending(db.conn()).unwrap());
        // A restore before the roster lock is kept for a later join.
        let early = last(db.conn()).unwrap().unwrap();
        assert_eq!(early.events, vec!["draft".to_string()]);
        assert!(!early.checked);
        db.conn()
            .execute_batch(
                "INSERT INTO events (id, name, state, seed, settings_json, created_at, updated_at)
                 VALUES ('live', 'L', 'active', 1, '{}', 2, 2);",
            )
            .unwrap();
        let thread = KnownThread {
            thread_id: "t-1".to_string(),
            user_id: "u-1".to_string(),
        };
        assert!(mark_pending(db.conn(), 5, 10, vec![thread.clone()]).unwrap());
        let state = pending(db.conn()).unwrap().unwrap();
        assert_eq!(state.events, vec!["live".to_string()]);
        assert_eq!(state.backup_at, 5);
        assert_eq!(state.threads, vec![thread]);
        assert!(holds(db.conn(), "anyone").unwrap());
        finish(
            db.conn(),
            &FinishedRecovery {
                events: state.events,
                backup_at: 5,
                summary: RecoverySummary {
                    turns: 1,
                    ..RecoverySummary::default()
                },
                checked: true,
            },
        )
        .unwrap();
        assert!(!is_pending(db.conn()).unwrap());
        assert_eq!(last(db.conn()).unwrap().unwrap().summary.turns, 1);
    }

    #[test]
    fn after_send_to_the_others_only_unread_people_wait() {
        let state = PendingRecovery {
            send_to_others: true,
            unread: Some(vec!["u-2".to_string()]),
            ..PendingRecovery::default()
        };
        assert!(!state.holds("u-1"));
        assert!(state.holds("u-2"));
    }

    #[test]
    fn the_bot_user_is_stored_once() {
        let db = Db::open_in_memory().unwrap();
        assert_eq!(bot_user(db.conn()).unwrap(), None);
        remember_bot_user(db.conn(), "bot-a").unwrap();
        remember_bot_user(db.conn(), "bot-b").unwrap();
        assert_eq!(bot_user(db.conn()).unwrap().as_deref(), Some("bot-a"));
    }
}
