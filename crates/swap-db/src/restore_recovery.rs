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
use crate::backup::LossReport;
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
    /// The event that the thread belonged to. An older state has no value,
    /// so it is ignored when the staged database is built (D-127).
    #[serde(default)]
    pub event_id: String,
}

/// The latest file version of one track in the backup (MSW-272).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackVersion {
    pub event_id: String,
    pub track_code: String,
    pub version: i64,
    /// The bytes of that version. A re-read file repeats the same bytes.
    pub sha256: String,
}

/// One track whose latest version in the rebuilt chain differs from the
/// backup (MSW-272). Nothing is replaced until the host chooses.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrackDelta {
    pub event_id: String,
    pub track_code: String,
    /// `ahead`: the rebuilt chain has a version that the backup does not.
    /// `behind`: the rebuilt chain stops before the backup, or a skip after
    /// the backup left a turn that the rebuilt chain still holds open.
    pub direction: String,
    pub backup_version: i64,
    pub rebuilt_version: i64,
    /// Why the direction was chosen, in the host's words.
    pub reason: String,
    /// `rebuilt` or `backup` after the host chooses; `None` waits.
    #[serde(default)]
    pub choice: Option<String>,
}

/// The latest file version of every track. A track with no file is not here.
pub fn track_versions(conn: &Connection) -> Result<Vec<TrackVersion>, DbError> {
    let mut statement = conn.prepare(
        "SELECT f.event_id, f.track_code, f.version, f.sha256 FROM files f
         WHERE f.version = (
             SELECT MAX(version) FROM files
             WHERE event_id = f.event_id AND track_code = f.track_code
         )
         ORDER BY f.event_id, f.track_code",
    )?;
    let rows = statement
        .query_map(params![], |row| {
            Ok(TrackVersion {
                event_id: row.get(0)?,
                track_code: row.get(1)?,
                version: row.get(2)?,
                sha256: row.get(3)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Compare the latest version of each track in the chain rebuilt from the DMs
/// with the version that the backup holds (MSW-272). A track that differs is
/// marked; nothing is replaced until the host chooses. `previous` keeps the
/// choices that the host already made.
pub fn reconcile(
    baseline: &[TrackVersion],
    rebuilt: &[TrackVersion],
    resurrected: &[String],
    previous: &[TrackDelta],
) -> Vec<TrackDelta> {
    let mut deltas: Vec<TrackDelta> = Vec::new();
    for base in baseline {
        let current = rebuilt
            .iter()
            .find(|track| track.event_id == base.event_id && track.track_code == base.track_code);
        let rebuilt_version = current.map_or(0, |track| track.version);
        if rebuilt_version == base.version {
            continue;
        }
        // A longer chain is only a rebuild artefact when the newest bytes are
        // the same bytes: a re-read file. A real edit is new work.
        let re_read = current.is_some_and(|track| track.sha256 == base.sha256);
        if rebuilt_version > base.version && !re_read {
            continue;
        }
        deltas.push(TrackDelta {
            event_id: base.event_id.clone(),
            track_code: base.track_code.clone(),
            direction: if rebuilt_version > base.version {
                "ahead".to_string()
            } else {
                "behind".to_string()
            },
            backup_version: base.version,
            rebuilt_version,
            reason: if rebuilt_version > base.version {
                "A file that the bot read again is the latest version.".to_string()
            } else {
                "The rebuilt chain stops before the backup's latest version.".to_string()
            },
            choice: None,
        });
    }
    for track in resurrected {
        if deltas.iter().any(|delta| &delta.track_code == track) {
            continue;
        }
        let Some(base) = baseline.iter().find(|base| &base.track_code == track) else {
            continue;
        };
        deltas.push(TrackDelta {
            event_id: base.event_id.clone(),
            track_code: track.clone(),
            direction: "behind".to_string(),
            backup_version: base.version,
            rebuilt_version: base.version,
            reason: "A skip after the backup left this turn open.".to_string(),
            choice: None,
        });
    }
    for delta in &mut deltas {
        delta.choice = previous
            .iter()
            .find(|known| known.track_code == delta.track_code && known.event_id == delta.event_id)
            .and_then(|known| known.choice.clone());
    }
    deltas
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingRecovery {
    /// The events that were not revealed when the backup was made.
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
    /// The latest version of each track in the backup. The check compares the
    /// chain rebuilt from the DMs with this (MSW-272).
    #[serde(default)]
    pub baseline: Vec<TrackVersion>,
    /// The changes that the restore removed. The bot tells each named person
    /// once, after the check (MSW-272).
    #[serde(default)]
    pub loss: LossReport,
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
    /// The tracks whose rebuilt latest version differs from the backup. The
    /// host chooses which version is current (MSW-272).
    #[serde(default)]
    pub reconciliation: Vec<TrackDelta>,
    /// The latest version of each track in the backup, so a later check can
    /// compare the rebuilt chain again (MSW-272).
    #[serde(default)]
    pub baseline: Vec<TrackVersion>,
    /// Tracks where a skip after the backup left a turn open (MSW-272).
    #[serde(default)]
    pub resurrected: Vec<String>,
    /// False for a restore before the roster lock: no check ran.
    #[serde(default)]
    pub checked: bool,
    /// The private fallback threads that the replaced data knew (D-127). A
    /// person who joins after the check must still be read from their thread.
    #[serde(default)]
    pub threads: Vec<KnownThread>,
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

/// Mark every event that is not revealed as pending (D-090). The bot may
/// have sent a track after the backup time even when the backup is from
/// before the roster lock, so the restored state does not decide. Returns
/// true when at least one event needs the check.
pub fn mark_pending(
    conn: &Connection,
    backup_at: i64,
    now: i64,
    threads: Vec<KnownThread>,
    baseline: Vec<TrackVersion>,
    loss: LossReport,
) -> Result<bool, DbError> {
    let events = events_in(
        conn,
        "'draft', 'signup', 'schedule_review', 'active', 'paused'",
    )?;
    if events.is_empty() {
        return Ok(false);
    }
    let mut threads = threads;
    threads.extend(known_threads(conn)?);
    threads.sort_by(|left, right| left.thread_id.cmp(&right.thread_id));
    threads.dedup_by(|left, right| left.thread_id == right.thread_id);
    // D-127/R10-1: the check covers only the events that are still open here.
    // A thread of a revealed or deleted event never belongs in its state.
    threads.retain(|thread| thread.event_id.is_empty() || events.contains(&thread.event_id));
    // D-127: the restored database must know the threaded claim of a person
    // who joined after the backup. Carry each thread into the staged table
    // only for an event that the backup holds.
    for thread in &threads {
        if thread.event_id.is_empty()
            || thread.user_id.is_empty()
            || !events.contains(&thread.event_id)
        {
            continue;
        }
        conn.execute(
            "INSERT OR IGNORE INTO fallback_threads (event_id, user_id, thread_id, created_at)
             VALUES (?1, ?2, ?3, ?4)",
            params![
                &thread.event_id,
                &thread.user_id,
                &thread.thread_id,
                backup_at.min(now)
            ],
        )?;
    }
    set(
        conn,
        &PendingRecovery {
            events,
            backup_at,
            restored_at: now,
            threads,
            baseline,
            loss,
            ..PendingRecovery::default()
        },
    )?;
    Ok(true)
}

/// Every private fallback thread that a delivery row or the durable table
/// names, with its recipient. The table is the source for a thread made after
/// the fallback_threads schema; the delivery column keeps an upgraded
/// database and a legacy row.
pub fn known_threads(conn: &Connection) -> Result<Vec<KnownThread>, DbError> {
    let mut statement = conn.prepare(
        "SELECT thread_id, user_id, event_id FROM fallback_threads
         UNION
         SELECT fallback_thread_id, recipient_id, event_id FROM deliveries
         WHERE fallback_thread_id IS NOT NULL AND fallback_thread_id <> ''
           AND recipient_id IS NOT NULL
         ORDER BY thread_id",
    )?;
    let rows = statement
        .query_map(params![], |row| {
            Ok(KnownThread {
                thread_id: row.get(0)?,
                user_id: row.get(1)?,
                event_id: row.get(2)?,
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

/// Replace the stored finished check. The host chooses one version after a
/// restore (MSW-272), and the choice lives with the check.
pub fn remember_finished(conn: &Connection, finished: &FinishedRecovery) -> Result<(), DbError> {
    MetaRepo::set(conn, LAST_KEY, &serde_json::to_string(finished)?)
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

/// True when `user_id` is a participant of one of the events that remain in
/// the restore state.
fn participant_in_events(
    conn: &Connection,
    event_ids: &[String],
    user_id: &str,
) -> Result<bool, DbError> {
    for event_id in event_ids {
        let found: i64 = conn.query_row(
            "SELECT COUNT(*) FROM participants WHERE event_id = ?1 AND user_id = ?2",
            params![event_id, user_id],
            |row| row.get(0),
        )?;
        if found > 0 {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Remove one event from the pending and finished restore state. A delete
/// must not leave the event name, its participants, or its tracks in the
/// restore state. The key goes when no event remains.
pub fn forget_event(conn: &Connection, event_id: &str) -> Result<(), DbError> {
    for key in [PENDING_KEY, LAST_KEY] {
        let Some(value) = MetaRepo::get(conn, key)? else {
            continue;
        };
        let Ok(mut state) = serde_json::from_str::<serde_json::Value>(&value) else {
            conn.execute("DELETE FROM meta WHERE key = ?1", params![key])?;
            continue;
        };
        let empty = state
            .get_mut("events")
            .and_then(serde_json::Value::as_array_mut)
            .is_some_and(|events| {
                events.retain(|event| event.as_str() != Some(event_id));
                events.is_empty()
            });
        if empty {
            conn.execute("DELETE FROM meta WHERE key = ?1", params![key])?;
            continue;
        }
        if let Some(entries) = state
            .get_mut("loss")
            .and_then(|loss| loss.get_mut("entries"))
            .and_then(serde_json::Value::as_array_mut)
        {
            entries.retain(|entry| {
                entry.get("eventId").and_then(serde_json::Value::as_str) != Some(event_id)
            });
        }
        // `loss.tracks` is derived from the entries. Rebuild it, so no
        // deleted track code stays in the restore preview (R9-6).
        let tracks: Vec<String> = state
            .get("loss")
            .and_then(|loss| loss.get("entries"))
            .and_then(serde_json::Value::as_array)
            .map(|entries| {
                let mut tracks: Vec<String> = Vec::new();
                for entry in entries {
                    if let Some(code) = entry.get("trackCode").and_then(serde_json::Value::as_str)
                        && !tracks.iter().any(|known| known == code)
                    {
                        tracks.push(code.to_string());
                    }
                }
                tracks
            })
            .unwrap_or_default();
        if let Some(loss) = state
            .get_mut("loss")
            .and_then(serde_json::Value::as_object_mut)
        {
            loss.insert("tracks".to_string(), serde_json::json!(tracks));
        }
        let named: Vec<String> = state
            .get("loss")
            .and_then(|loss| loss.get("entries"))
            .and_then(serde_json::Value::as_array)
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(|entry| {
                        entry
                            .get("participantId")
                            .and_then(serde_json::Value::as_str)
                            .map(str::to_string)
                    })
                    .collect()
            })
            .unwrap_or_default();
        if let Some(people) = state
            .get_mut("loss")
            .and_then(|loss| loss.get_mut("people"))
            .and_then(serde_json::Value::as_array_mut)
        {
            people.retain(|person| {
                person
                    .get("userId")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|user| named.iter().any(|name| name == user))
            });
        }
        for field in ["baseline", "reconciliation"] {
            if let Some(rows) = state
                .get_mut(field)
                .and_then(serde_json::Value::as_array_mut)
            {
                rows.retain(|row| {
                    row.get("eventId").and_then(serde_json::Value::as_str) != Some(event_id)
                });
            }
        }
        // A resurrected code stays only when a remaining track still names
        // it. It is a flat list, so it must follow the rows (R9-6).
        let remaining: Vec<String> = state
            .get("baseline")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .chain(
                state
                    .get("reconciliation")
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten(),
            )
            .filter_map(|row| {
                row.get("trackCode")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string)
            })
            .collect();
        if let Some(resurrected) = state
            .get_mut("resurrected")
            .and_then(serde_json::Value::as_array_mut)
        {
            resurrected.retain(|code| {
                code.as_str()
                    .is_some_and(|code| remaining.iter().any(|known| known == code))
            });
        }
        // The fallback threads and the unread people follow the events that
        // remain. A deleted event must leave no thread id and no user id
        // behind (D-127, R10-1).
        let remaining_events: Vec<String> = state
            .get("events")
            .and_then(serde_json::Value::as_array)
            .map(|events| {
                events
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        if let Some(threads) = state
            .get_mut("threads")
            .and_then(serde_json::Value::as_array_mut)
        {
            threads.retain(|thread| {
                thread
                    .get("eventId")
                    .and_then(serde_json::Value::as_str)
                    .is_none_or(|event| {
                        event.is_empty()
                            || remaining_events.iter().any(|remaining| remaining == event)
                    })
            });
        }
        if let Some(unread) = state
            .get_mut("unread")
            .and_then(serde_json::Value::as_array_mut)
        {
            let mut keep = Vec::with_capacity(unread.len());
            for user in unread.iter() {
                let Some(user_id) = user.as_str() else {
                    continue;
                };
                if participant_in_events(conn, &remaining_events, user_id)? {
                    keep.push(user.clone());
                }
            }
            *unread = keep;
        }
        MetaRepo::set(conn, key, &serde_json::to_string(&state)?)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Db;

    #[test]
    fn every_event_before_the_reveal_is_pending() {
        let db = Db::open_in_memory().unwrap();
        db.conn()
            .execute_batch(
                "INSERT INTO events (id, name, state, seed, settings_json, created_at, updated_at)
                 VALUES ('draft', 'D', 'signup', 1, '{}', 1, 1);",
            )
            .unwrap();
        // An event before the roster lock needs the check too (D-090).
        assert!(
            mark_pending(
                db.conn(),
                5,
                10,
                Vec::new(),
                Vec::new(),
                LossReport::default()
            )
            .unwrap()
        );
        assert_eq!(
            pending(db.conn()).unwrap().unwrap().events,
            vec!["draft".to_string()]
        );
        db.conn()
            .execute_batch("UPDATE events SET state = 'reveal' WHERE id = 'draft'")
            .unwrap();
        db.conn()
            .execute_batch(
                "INSERT INTO events (id, name, state, seed, settings_json, created_at, updated_at)
                 VALUES ('live', 'L', 'active', 1, '{}', 2, 2);",
            )
            .unwrap();
        let thread = KnownThread {
            thread_id: "t-1".to_string(),
            user_id: "u-1".to_string(),
            event_id: "live".to_string(),
        };
        assert!(
            mark_pending(
                db.conn(),
                5,
                10,
                vec![thread.clone()],
                Vec::new(),
                LossReport::default()
            )
            .unwrap()
        );
        let state = pending(db.conn()).unwrap().unwrap();
        // A revealed event needs no check.
        assert_eq!(state.events, vec!["live".to_string()]);
        assert_eq!(state.backup_at, 5);
        assert_eq!(state.threads, vec![thread]);
        assert_eq!(
            crate::repos::FallbackThreadRepo::get(db.conn(), "live", "u-1")
                .unwrap()
                .unwrap()
                .thread_id,
            "t-1",
            "the carried thread is in the staged table"
        );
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
                reconciliation: Vec::new(),
                baseline: Vec::new(),
                resurrected: Vec::new(),
                checked: true,
                threads: state.threads,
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
