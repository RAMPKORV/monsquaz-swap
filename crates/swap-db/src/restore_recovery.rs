//! The durable restore recovery state (D-090).
//!
//! A backup does not know the tracks that the bot sent after it. A restore
//! of an event past the roster lock therefore stops every send until the bot
//! reads its own Discord messages and marks those tracks as seen. The state
//! lives in the `meta` table of the restored database, so it survives a
//! restart and a later backup carries it.

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use crate::DbError;
use crate::repos::MetaRepo;

/// The meta key of the pending state. No row means that sending can run.
pub const PENDING_KEY: &str = "restore_recovery.pending";
/// The meta key of the summary of the last finished recovery.
pub const LAST_KEY: &str = "restore_recovery.last";

/// Why the bot could not read Discord. The host sees the matching text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryBlock {
    /// `offline`, `no_access`, or `unreadable`.
    pub reason: String,
    /// How many participants the bot could not read.
    pub participants: usize,
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingRecovery {
    /// The events past the roster lock when the backup was made.
    pub events: Vec<String>,
    pub backup_at: i64,
    pub restored_at: i64,
    pub blocked: Option<RecoveryBlock>,
    /// The host chose to send again without a full check: the next check
    /// keeps what it can read and finishes.
    #[serde(default)]
    pub skip_unreadable: bool,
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
    /// Turns in a round that the backup does not have. The track counts as
    /// seen; the host decides about the turn when the round opens again.
    pub decisions: usize,
    pub at: i64,
    /// True when the host resumed sending without a full check.
    pub skipped: bool,
    /// Participants or thread lists that the check could not read.
    #[serde(default)]
    pub unread: usize,
}

/// Mark every event past the roster lock as pending. Returns true when at
/// least one event needs the check.
pub fn mark_pending(conn: &Connection, backup_at: i64, now: i64) -> Result<bool, DbError> {
    let mut statement = conn.prepare(
        "SELECT id FROM events WHERE state IN ('active', 'paused') ORDER BY created_at, id",
    )?;
    let events = statement
        .query_map(params![], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    if events.is_empty() {
        return Ok(false);
    }
    set(
        conn,
        &PendingRecovery {
            events,
            backup_at,
            restored_at: now,
            blocked: None,
            skip_unreadable: false,
        },
    )?;
    Ok(true)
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

pub fn set(conn: &Connection, state: &PendingRecovery) -> Result<(), DbError> {
    let value = serde_json::to_string(state)?;
    MetaRepo::set(conn, PENDING_KEY, &value)
}

/// End the pending state and keep the summary for the host.
pub fn finish(conn: &Connection, summary: &RecoverySummary) -> Result<(), DbError> {
    conn.execute("DELETE FROM meta WHERE key = ?1", params![PENDING_KEY])?;
    let value = serde_json::to_string(summary)?;
    MetaRepo::set(conn, LAST_KEY, &value)
}

pub fn last(conn: &Connection) -> Result<Option<RecoverySummary>, DbError> {
    MetaRepo::get(conn, LAST_KEY)?
        .map(|value| serde_json::from_str(&value).map_err(DbError::from))
        .transpose()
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
        assert!(!mark_pending(db.conn(), 5, 10).unwrap());
        assert!(!is_pending(db.conn()).unwrap());
        db.conn()
            .execute_batch(
                "INSERT INTO events (id, name, state, seed, settings_json, created_at, updated_at)
                 VALUES ('live', 'L', 'active', 1, '{}', 2, 2);",
            )
            .unwrap();
        assert!(mark_pending(db.conn(), 5, 10).unwrap());
        let state = pending(db.conn()).unwrap().unwrap();
        assert_eq!(state.events, vec!["live".to_string()]);
        assert_eq!(state.backup_at, 5);
        finish(
            db.conn(),
            &RecoverySummary {
                turns: 1,
                ..RecoverySummary::default()
            },
        )
        .unwrap();
        assert!(!is_pending(db.conn()).unwrap());
        assert_eq!(last(db.conn()).unwrap().unwrap().turns, 1);
    }
}
