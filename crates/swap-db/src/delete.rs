//! Delete one event from this computer (MSW-152).
//!
//! The event owns every row that carries its id. A delete removes the event
//! row, and SQLite removes the dependent rows through the foreign keys. The
//! audit log no longer cascades, so the delete removes the old entries by
//! hand and appends one entry that survives the event. Content-addressed
//! blobs are not rows: the report lists the hashes that no other event
//! references, and the caller removes those files from the store.

use std::collections::BTreeSet;

use rusqlite::{Connection, OptionalExtension, params};
use swap_core::EventState;
use thiserror::Error;

use crate::db::{Db, DbError};
use crate::repos::{AuditRepo, EventRecord, EventRepo, RoundRepo};
use crate::{Transaction, TransactionBehavior};

/// What the delete removed, in the words the host UI shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventDeleteReport {
    pub event_id: String,
    pub event_name: String,
    /// Stored file hashes that no other event references. The caller removes
    /// these blobs and their previews.
    pub removable_blobs: Vec<String>,
    pub audit_hash: String,
}

#[derive(Debug, Error)]
pub enum EventDeleteError {
    #[error("the event does not exist")]
    NotFound,
    #[error("the event has an open round. Finish the round, then delete the event.")]
    OpenRound,
    #[error("the event has a live offer. Finish the round, then delete the event.")]
    LiveOffer,
    #[error(transparent)]
    Db(#[from] DbError),
}

impl From<rusqlite::Error> for EventDeleteError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Db(DbError::from(error))
    }
}

/// Delete one event after the host typed its name (D-126). The name check is
/// part of the destructive call, so no caller can delete by one click. The
/// host maps the string to its own dialog error.
pub fn delete_event_confirmed(
    db: &Db,
    event_id: &str,
    typed_name: &str,
    now: i64,
) -> Result<EventDeleteReport, String> {
    let transaction = Transaction::new_unchecked(db.conn(), TransactionBehavior::Immediate)
        .map_err(|error| DbError::from(error).to_string())?;
    let event = EventRepo::get(&transaction, event_id)
        .map_err(|error| EventDeleteError::from(error).to_string())?
        .ok_or_else(|| EventDeleteError::NotFound.to_string())?;
    if event.name.trim() != typed_name.trim() {
        return Err("Type the event name to delete this event.".to_string());
    }
    let report = delete_loaded(&transaction, event, now).map_err(|error| error.to_string())?;
    transaction
        .commit()
        .map_err(|error| EventDeleteError::from(error).to_string())?;
    Ok(report)
}

fn delete_loaded(
    conn: &Connection,
    event: EventRecord,
    now: i64,
) -> Result<EventDeleteReport, EventDeleteError> {
    refuse_live_work(conn, &event)?;

    let hashes = event_blobs(conn, &event.id)?;
    purge_event(conn, &event.id)?;
    let audit_hash = AuditRepo::insert(
        conn,
        &event.id,
        now,
        "Host",
        "Event deleted",
        None,
        &serde_json::json!({ "name": event.name }).to_string(),
    )?;
    let mut removable_blobs = Vec::new();
    for hash in hashes {
        if ok_to_remove(conn, &hash)? {
            removable_blobs.push(hash);
        }
    }

    Ok(EventDeleteReport {
        event_id: event.id,
        event_name: event.name,
        removable_blobs,
        audit_hash,
    })
}

fn refuse_live_work(conn: &Connection, event: &EventRecord) -> Result<(), EventDeleteError> {
    // R4 host M2: while Round 1 is open (people can still join, paused or
    // not), only seeds exist and no turn is live, so the host can delete the
    // event behind the UI confirm. A Round 1 with fewer than two seeds is
    // otherwise a dead end.
    let joining = matches!(event.state, EventState::Signup | EventState::Paused);
    if RoundRepo::open_for_event(conn, &event.id)?
        .is_some_and(|round| !(joining && round.round_no == 1))
    {
        return Err(EventDeleteError::OpenRound);
    }
    let live: Option<String> = conn
        .query_row(
            "SELECT status FROM assignments
         WHERE event_id = ?1 AND status IN ('offered', 'claimed', 'overdue')
         LIMIT 1",
            params![event.id],
            |row| row.get(0),
        )
        .optional()?;
    if live.is_some() {
        return Err(EventDeleteError::LiveOffer);
    }
    Ok(())
}

/// Remove the event row and the rows that do not cascade from it. A recovery
/// copy calls this too, so the copy loses the same data.
pub fn purge_event(conn: &Connection, event_id: &str) -> Result<(), DbError> {
    conn.execute(
        "DELETE FROM audit_log WHERE event_id = ?1",
        params![event_id],
    )?;
    conn.execute(
        "DELETE FROM meta
         WHERE (key = 'host.current_event' AND value = ?1)
            OR key = 'privacy.deletion_salt.' || ?1
            OR key LIKE 'participant.card.' || ?1 || '.%'
            OR key LIKE 'claim-cap-dm:' || ?1 || ':%'
            OR key LIKE 'async-release:' || ?1 || ':%'
            OR key = 'queue-batches:' || ?1
            OR key LIKE 'status_post.%.' || ?1
            OR key = 'event-pause:' || ?1
            OR key = 'event-pause-release:' || ?1
            OR key = 'event.' || ?1 || '.auto_skip_since'
            OR key = 'async-stop:' || ?1
            OR key = 'queue_titles:' || ?1
            OR key LIKE 'file.source:' || ?1 || ':%'",
        params![event_id],
    )?;
    // The restore state names the events and the people of the replaced
    // data. An event that is gone must not stay in it.
    crate::restore_recovery::forget_event(conn, event_id)?;
    // Every child table references the event row with ON DELETE CASCADE.
    conn.execute("DELETE FROM events WHERE id = ?1", params![event_id])?;
    Ok(())
}

fn event_blobs(conn: &Connection, event_id: &str) -> Result<BTreeSet<String>, DbError> {
    let mut statement = conn.prepare(
        "SELECT sha256 FROM files WHERE event_id = ?1
         UNION SELECT original_sha256 FROM files
               WHERE event_id = ?1 AND original_sha256 IS NOT NULL
         UNION SELECT sha256 FROM packs WHERE event_id = ?1
         UNION SELECT sha256 FROM event_album_art WHERE event_id = ?1
         UNION SELECT sha256 FROM late_seeds WHERE event_id = ?1
         UNION SELECT original_sha256 FROM late_seeds
               WHERE event_id = ?1 AND original_sha256 IS NOT NULL",
    )?;
    let rows = statement.query_map(params![event_id], |row| row.get::<_, String>(0))?;
    Ok(rows.collect::<Result<BTreeSet<_>, _>>()?)
}

/// True when no event still references the hash in a file, pack, or late seed.
fn ok_to_remove(conn: &Connection, hash: &str) -> Result<bool, DbError> {
    let remains: i64 = conn.query_row(
        "SELECT EXISTS (
             SELECT 1 FROM files WHERE sha256 = ?1 OR original_sha256 = ?1
             UNION ALL SELECT 1 FROM packs WHERE sha256 = ?1
             UNION ALL SELECT 1 FROM event_album_art WHERE sha256 = ?1
             UNION ALL SELECT 1 FROM late_seeds
                        WHERE sha256 = ?1 OR original_sha256 = ?1
         )",
        params![hash],
        |row| row.get(0),
    )?;
    Ok(remains == 0)
}
