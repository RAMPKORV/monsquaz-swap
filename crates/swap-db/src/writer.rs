//! Single-writer guard: one machine runs the bot for the data at a time.
//!
//! The lock is a machine id plus a heartbeat time in UTC seconds. The app keeps
//! one copy in the database (`meta`) and one copy in the backup folder. The
//! database copy travels with a restore; the folder copy is visible to every
//! machine that uses the same backup folder.
//!
//! A heartbeat from another machine is fresh when it is less than
//! [`STALE_AFTER_SECS`] old. A heartbeat in the future is fresh, so a clock
//! skew never lets two machines run. The host can always take over with a
//! typed confirmation.
//!
//! Every claim and takeover writes one more than the highest epoch of every
//! copy. A third copy is the lease message in Discord; the database keeps the
//! last lease the app read (`writer.discord_lease`). [`still_writer`] fences a
//! send: a copy with a newer epoch, or another machine at the same epoch, stops
//! the old writer before its next heartbeat.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::db::DbError;
use crate::repos::{AuditRepo, MetaRepo};

/// The bot writes a heartbeat at this interval, in seconds.
pub const HEARTBEAT_SECS: i64 = 60;
/// A heartbeat that is this old or older does not block another machine.
pub const STALE_AFTER_SECS: i64 = 5 * 60;
/// The typed words that confirm a takeover.
pub const TAKEOVER_CONFIRMATION: &str = "TAKE OVER";
/// The lock file name in the backup root.
pub const LOCK_FILE: &str = "writer-lock.json";
/// The sequence stamp file name in the backup root (MSW-271).
pub const STAMP_FILE: &str = "writer-stamp.json";
const META_KEY: &str = "writer.lock";
const DISCORD_META_KEY: &str = "writer.discord_lease";
const LEASE_TOKEN_KEY: &str = "writer.lease_token";

#[derive(Debug, Error)]
pub enum WriterError {
    #[error(transparent)]
    Db(#[from] DbError),
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("file system error: {0}")]
    Io(#[from] io::Error),
    #[error("type {TAKEOVER_CONFIRMATION} to confirm")]
    Confirmation,
    #[error("another computer holds the bot lock")]
    Foreign(Box<WriterLock>),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriterLock {
    pub machine_id: String,
    pub heartbeat_at: i64,
    /// The fencing epoch. A lock from an older app reads as epoch 0.
    #[serde(default)]
    pub epoch: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriterState {
    /// No lock, or only stale locks from other machines.
    Free,
    /// The newest lock belongs to this machine.
    Own,
    /// Another machine has a fresh heartbeat.
    Foreign(WriterLock),
}

impl WriterLock {
    /// A short machine label for the host. The full id never leaves the app.
    pub fn machine_label(&self) -> String {
        self.machine_id.chars().take(8).collect()
    }
}

/// Decide the writer state from every lock copy. Pure; the clock is injected.
pub fn evaluate(locks: &[Option<WriterLock>], me: &str, now: i64) -> WriterState {
    let foreign = locks
        .iter()
        .flatten()
        .filter(|lock| lock.machine_id != me && now - lock.heartbeat_at < STALE_AFTER_SECS)
        .max_by_key(|lock| lock.heartbeat_at);
    if let Some(lock) = foreign {
        return WriterState::Foreign(lock.clone());
    }
    if locks.iter().flatten().any(|lock| lock.machine_id == me) {
        WriterState::Own
    } else {
        WriterState::Free
    }
}

pub fn read_db_lock(conn: &Connection) -> Result<Option<WriterLock>, WriterError> {
    Ok(MetaRepo::get(conn, META_KEY)?.and_then(|value| serde_json::from_str(&value).ok()))
}

/// Read the folder copy. A missing or unreadable file counts as no lock.
pub fn read_folder_lock(root: &Path) -> Option<WriterLock> {
    let path = root.join(LOCK_FILE);
    let metadata = fs::symlink_metadata(&path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// The head of the event data: the newest audit entry. It only grows, so it
/// is the monotonic sequence stamp that the owner writes to the folder
/// (MSW-271).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    #[serde(default)]
    pub audit_last_id: i64,
    #[serde(default)]
    pub audit_last_hash: Option<String>,
}

/// The stamp as the owner wrote it into the shared folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StampFile {
    pub machine_id: String,
    pub at: i64,
    #[serde(flatten)]
    pub stamp: Stamp,
}

/// The copy that is ahead of the local database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewerCopy {
    pub machine_id: String,
    pub at: i64,
    pub audit_last_id: i64,
}

impl NewerCopy {
    /// The short label for the host. The full id never leaves the app.
    pub fn machine_label(&self) -> String {
        self.machine_id.chars().take(8).collect()
    }
}

/// The head of the local audit chain.
pub fn db_stamp(conn: &Connection) -> Result<Stamp, WriterError> {
    let tip = conn
        .query_row(
            "SELECT id, hash FROM audit_log ORDER BY id DESC LIMIT 1",
            [],
            |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
        )
        .optional()?;
    Ok(match tip {
        Some((audit_last_id, audit_last_hash)) => Stamp {
            audit_last_id,
            audit_last_hash: Some(audit_last_hash),
        },
        None => Stamp::default(),
    })
}

/// Read the owner's stamp. A missing or unreadable file counts as no stamp.
pub fn read_folder_stamp(root: &Path) -> Option<StampFile> {
    let path = root.join(STAMP_FILE);
    let metadata = fs::symlink_metadata(&path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// Write the local head to the folder so another computer can see that this
/// copy is the older one. The write is atomic, like the lock file.
pub fn write_folder_stamp(
    root: &Path,
    me: &str,
    at: i64,
    stamp: &Stamp,
) -> Result<(), WriterError> {
    fs::create_dir_all(root)?;
    let path = root.join(STAMP_FILE);
    if fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
        return Err(WriterError::Io(io::Error::new(
            io::ErrorKind::InvalidInput,
            "the writer stamp is a symbolic link",
        )));
    }
    let json = serde_json::to_vec(&StampFile {
        machine_id: me.to_string(),
        at,
        stamp: stamp.clone(),
    })
    .map_err(DbError::from)?;
    let partial = root.join(format!("{STAMP_FILE}.partial"));
    let mut file = File::create(&partial)?;
    file.write_all(&json)?;
    file.sync_all()?;
    fs::rename(partial, path)?;
    Ok(())
}

/// True when the local database does not contain the folder stamp's head.
/// An equal id with a different hash means the two copies diverged.
pub fn is_behind(conn: &Connection, folder: &StampFile) -> Result<bool, WriterError> {
    if folder.stamp.audit_last_id == 0 {
        return Ok(false);
    }
    let hash: Option<String> = conn
        .query_row(
            "SELECT hash FROM audit_log WHERE id = ?1",
            params![folder.stamp.audit_last_id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(hash.as_deref() != folder.stamp.audit_last_hash.as_deref())
}

/// The folder copy that is ahead of `conn`, if the two copies differ.
pub fn newer_copy(conn: &Connection, root: &Path) -> Result<Option<NewerCopy>, WriterError> {
    let Some(folder) = read_folder_stamp(root) else {
        return Ok(None);
    };
    if !is_behind(conn, &folder)? {
        return Ok(None);
    }
    Ok(Some(NewerCopy {
        machine_id: folder.machine_id,
        at: folder.at,
        audit_last_id: folder.stamp.audit_last_id,
    }))
}

/// The last Discord lease the app read, kept in the database.
pub fn read_discord_lease(conn: &Connection) -> Result<Option<WriterLock>, WriterError> {
    Ok(MetaRepo::get(conn, DISCORD_META_KEY)?.and_then(|value| serde_json::from_str(&value).ok()))
}

/// Keep the Discord lease the app just read. `None` records that the channel
/// has no lease message.
pub fn record_discord_lease(
    conn: &Connection,
    lease: Option<&WriterLock>,
) -> Result<(), WriterError> {
    let json = serde_json::to_string(&lease).map_err(DbError::from)?;
    MetaRepo::set(conn, DISCORD_META_KEY, &json)?;
    Ok(())
}

/// Every lock copy: the database, the backup folder, and the Discord lease.
pub fn read_locks(
    conn: &Connection,
    root: Option<&Path>,
) -> Result<[Option<WriterLock>; 3], WriterError> {
    Ok([
        read_db_lock(conn)?,
        root.and_then(read_folder_lock),
        read_discord_lease(conn)?,
    ])
}

pub fn check(
    conn: &Connection,
    root: Option<&Path>,
    me: &str,
    now: i64,
) -> Result<WriterState, WriterError> {
    Ok(evaluate(&read_locks(conn, root)?, me, now))
}

/// The highest epoch of every copy.
pub fn top_epoch(locks: &[Option<WriterLock>]) -> u64 {
    locks
        .iter()
        .flatten()
        .map(|lock| lock.epoch)
        .max()
        .unwrap_or(0)
}

/// Pure fencing rule: `me` still writes at `epoch` when no copy has a newer
/// epoch and no other machine has the same epoch. Epoch 0 is never a claim.
pub fn holds(locks: &[Option<WriterLock>], me: &str, epoch: u64) -> bool {
    epoch > 0
        && locks
            .iter()
            .flatten()
            .all(|lock| lock.epoch < epoch || (lock.epoch == epoch && lock.machine_id == me))
}

/// The cheap check before each send. A read error fails closed.
pub fn still_writer(conn: &Connection, root: Option<&Path>, me: &str, epoch: u64) -> bool {
    read_locks(conn, root).is_ok_and(|locks| holds(&locks, me, epoch))
}

/// Claim the writer role before the bot starts: refuse a fresh foreign copy,
/// otherwise write one more than the highest epoch. Returns the new epoch.
pub fn claim(
    conn: &Connection,
    root: Option<&Path>,
    me: &str,
    now: i64,
) -> Result<u64, WriterError> {
    let locks = read_locks(conn, root)?;
    if let WriterState::Foreign(lock) = evaluate(&locks, me, now) {
        return Err(WriterError::Foreign(Box::new(lock)));
    }
    let epoch = top_epoch(&locks) + 1;
    write_lock(conn, root, me, epoch, now)?;
    Ok(epoch)
}

/// Renew this machine's heartbeat at `epoch`. Returns `Foreign` without a
/// write when another machine has a fresh heartbeat or the fence no longer
/// holds; this machine must then stop.
pub fn heartbeat(
    conn: &Connection,
    root: Option<&Path>,
    me: &str,
    epoch: u64,
    now: i64,
) -> Result<WriterState, WriterError> {
    let locks = read_locks(conn, root)?;
    let state = evaluate(&locks, me, now);
    if matches!(state, WriterState::Foreign(_)) {
        return Ok(state);
    }
    if !holds(&locks, me, epoch) {
        let newest = locks
            .iter()
            .flatten()
            .filter(|lock| lock.machine_id != me || lock.epoch > epoch)
            .max_by_key(|lock| lock.epoch)
            .cloned()
            .unwrap_or_else(|| WriterLock {
                machine_id: String::new(),
                heartbeat_at: now,
                epoch,
            });
        return Ok(WriterState::Foreign(newest));
    }
    write_lock(conn, root, me, epoch, now)?;
    Ok(state)
}

/// Record this machine as the writer after a typed confirmation, and write an
/// audit entry for every event in the database. Returns the new epoch.
pub fn take_over(
    conn: &Connection,
    root: Option<&Path>,
    me: &str,
    now: i64,
    confirmation: &str,
) -> Result<u64, WriterError> {
    if confirmation.trim() != TAKEOVER_CONFIRMATION {
        return Err(WriterError::Confirmation);
    }
    let locks = read_locks(conn, root)?;
    let previous = evaluate(&locks, me, now);
    let epoch = top_epoch(&locks) + 1;
    write_lock(conn, root, me, epoch, now)?;
    let detail = serde_json::json!({
        "machine": &me[..me.len().min(8)],
        "previousMachine": match &previous {
            WriterState::Foreign(lock) => Some(lock.machine_label()),
            _ => None,
        },
    })
    .to_string();
    let mut statement = conn.prepare("SELECT id FROM events ORDER BY id")?;
    let events: Vec<String> = statement
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    for event in events {
        AuditRepo::insert(conn, &event, now, "Host", "Writer takeover", None, &detail)?;
    }
    // The host decided that this copy is the event: the stamp becomes this
    // copy's head, so the guard lets the new owner write (MSW-271).
    if let Some(root) = root
        && let Ok(stamp) = db_stamp(conn)
    {
        let _ = write_folder_stamp(root, me, now, &stamp);
    }
    Ok(epoch)
}

fn write_lock(
    conn: &Connection,
    root: Option<&Path>,
    me: &str,
    epoch: u64,
    now: i64,
) -> Result<(), WriterError> {
    let lock = WriterLock {
        machine_id: me.to_string(),
        heartbeat_at: now,
        epoch,
    };
    let json = serde_json::to_string(&lock).map_err(DbError::from)?;
    MetaRepo::set(conn, META_KEY, &json)?;
    if let Some(root) = root {
        fs::create_dir_all(root)?;
        let path = root.join(LOCK_FILE);
        if fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
            return Err(WriterError::Io(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the writer lock is a symbolic link",
            )));
        }
        let partial = root.join(format!("{LOCK_FILE}.partial"));
        let mut file = File::create(&partial)?;
        file.write_all(json.as_bytes())?;
        file.sync_all()?;
        fs::rename(partial, path)?;
    }
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct LeaseToken {
    machine_id: String,
    token: String,
}

/// A new random lease id: 16 hex digits. The Discord lease shows it instead
/// of the machine id, so the message names no person, no host, and no machine.
pub fn new_lease_token() -> io::Result<String> {
    let mut bytes = [0u8; 8];
    getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    Ok(hex::encode(bytes))
}

/// The lease id of this machine's current claim. A lease id that another
/// machine stored (a restored database) does not count.
pub fn read_lease_token(conn: &Connection, me: &str) -> Result<Option<String>, WriterError> {
    Ok(MetaRepo::get(conn, LEASE_TOKEN_KEY)?
        .and_then(|value| serde_json::from_str::<LeaseToken>(&value).ok())
        .filter(|stored| stored.machine_id == me)
        .map(|stored| stored.token))
}

/// Keep the lease id of a new claim for the life of that claim.
pub fn store_lease_token(conn: &Connection, me: &str, token: &str) -> Result<(), WriterError> {
    let json = serde_json::to_string(&LeaseToken {
        machine_id: me.to_string(),
        token: token.to_string(),
    })
    .map_err(DbError::from)?;
    MetaRepo::set(conn, LEASE_TOKEN_KEY, &json)?;
    Ok(())
}

/// The fence that one running bot holds. Clones share the epoch, so a takeover
/// on this machine can move a running fence forward.
#[derive(Debug, Clone)]
pub struct WriterFence {
    me: Arc<str>,
    root: Option<Arc<Path>>,
    epoch: Arc<AtomicU64>,
}

impl WriterFence {
    pub fn new(me: &str, root: Option<PathBuf>, epoch: u64) -> Self {
        Self {
            me: Arc::from(me),
            root: root.map(Arc::from),
            epoch: Arc::new(AtomicU64::new(epoch)),
        }
    }

    pub fn epoch(&self) -> u64 {
        self.epoch.load(Ordering::SeqCst)
    }

    pub fn set_epoch(&self, epoch: u64) {
        self.epoch.store(epoch, Ordering::SeqCst);
    }

    pub fn still_writer(&self, conn: &Connection) -> bool {
        still_writer(conn, self.root.as_deref(), &self.me, self.epoch())
    }
}

/// Read the machine id from `path`, or create a new random id there. The file
/// lives in the app data folder and is never part of a backup.
pub fn load_or_create_machine_id(path: &Path) -> io::Result<String> {
    if let Ok(value) = fs::read_to_string(path) {
        let value = value.trim();
        if value.len() == 32 && value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Ok(value.to_string());
        }
    }
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).map_err(|error| io::Error::other(error.to_string()))?;
    let id = hex::encode(bytes);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, &id)?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const OTHER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const NOW: i64 = 1_800_000_000;

    fn lock(machine: &str, at: i64) -> Option<WriterLock> {
        Some(WriterLock {
            machine_id: machine.to_string(),
            heartbeat_at: at,
            epoch: 0,
        })
    }

    #[test]
    fn no_lock_is_free() {
        assert_eq!(evaluate(&[None, None], ME, NOW), WriterState::Free);
    }

    #[test]
    fn a_foreign_heartbeat_one_second_before_the_limit_blocks() {
        let state = evaluate(&[lock(OTHER, NOW - STALE_AFTER_SECS + 1)], ME, NOW);
        assert!(matches!(state, WriterState::Foreign(_)));
    }

    #[test]
    fn a_foreign_heartbeat_at_the_limit_is_stale() {
        let state = evaluate(&[lock(OTHER, NOW - STALE_AFTER_SECS)], ME, NOW);
        assert_eq!(state, WriterState::Free);
    }

    #[test]
    fn a_foreign_heartbeat_in_the_future_blocks() {
        let state = evaluate(&[lock(OTHER, NOW + 86_400)], ME, NOW);
        assert!(matches!(state, WriterState::Foreign(_)));
    }

    #[test]
    fn a_fresh_folder_lock_wins_over_an_own_database_lock() {
        let state = evaluate(&[lock(ME, NOW - 10), lock(OTHER, NOW - 5)], ME, NOW);
        assert_eq!(state, WriterState::Foreign(lock(OTHER, NOW - 5).unwrap()));
    }

    #[test]
    fn an_own_lock_is_own_even_when_old() {
        let state = evaluate(&[lock(ME, NOW - 86_400), None], ME, NOW);
        assert_eq!(state, WriterState::Own);
    }

    #[test]
    fn the_freshest_foreign_lock_is_reported() {
        let state = evaluate(
            &[
                lock(OTHER, NOW - 100),
                lock("c".repeat(32).as_str(), NOW - 1),
            ],
            ME,
            NOW,
        );
        match state {
            WriterState::Foreign(lock) => assert_eq!(lock.heartbeat_at, NOW - 1),
            other => panic!("expected a foreign lock, got {other:?}"),
        }
    }

    fn epoch_lock(machine: &str, at: i64, epoch: u64) -> Option<WriterLock> {
        Some(WriterLock {
            machine_id: machine.to_string(),
            heartbeat_at: at,
            epoch,
        })
    }

    #[test]
    fn a_claim_takes_one_more_than_the_highest_epoch_of_every_copy() {
        let db = crate::Db::open_in_memory().unwrap();
        record_discord_lease(
            db.conn(),
            epoch_lock(OTHER, NOW - STALE_AFTER_SECS, 7).as_ref(),
        )
        .unwrap();
        assert_eq!(claim(db.conn(), None, ME, NOW).unwrap(), 8);
        assert_eq!(read_db_lock(db.conn()).unwrap(), epoch_lock(ME, NOW, 8));
        assert!(still_writer(db.conn(), None, ME, 8));
    }

    #[test]
    fn a_claim_refuses_a_fresh_foreign_copy() {
        let db = crate::Db::open_in_memory().unwrap();
        record_discord_lease(db.conn(), epoch_lock(OTHER, NOW - 1, 3).as_ref()).unwrap();
        assert!(matches!(
            claim(db.conn(), None, ME, NOW),
            Err(WriterError::Foreign(_))
        ));
        assert_eq!(read_db_lock(db.conn()).unwrap(), None);
    }

    #[test]
    fn a_newer_epoch_or_a_foreign_copy_at_the_same_epoch_fences_the_writer() {
        assert!(holds(&[epoch_lock(ME, NOW, 4), None], ME, 4));
        assert!(holds(&[epoch_lock(OTHER, NOW, 3)], ME, 4));
        assert!(!holds(
            &[epoch_lock(ME, NOW, 4), epoch_lock(OTHER, NOW - 900, 5)],
            ME,
            4
        ));
        assert!(!holds(&[epoch_lock(OTHER, NOW, 4)], ME, 4));
        assert!(!holds(&[], ME, 0), "epoch 0 is never a claim");
    }

    #[test]
    fn a_heartbeat_with_an_old_epoch_does_not_write() {
        let db = crate::Db::open_in_memory().unwrap();
        let epoch = claim(db.conn(), None, ME, NOW).unwrap();
        record_discord_lease(db.conn(), epoch_lock(OTHER, NOW - 900, epoch + 1).as_ref()).unwrap();
        assert!(matches!(
            heartbeat(db.conn(), None, ME, epoch, NOW + 60).unwrap(),
            WriterState::Foreign(_)
        ));
        assert_eq!(read_db_lock(db.conn()).unwrap(), epoch_lock(ME, NOW, epoch));
    }

    #[test]
    fn a_takeover_bumps_the_epoch() {
        let db = crate::Db::open_in_memory().unwrap();
        record_discord_lease(db.conn(), epoch_lock(OTHER, NOW - 1, 5).as_ref()).unwrap();
        let epoch = take_over(db.conn(), None, ME, NOW, TAKEOVER_CONFIRMATION).unwrap();
        assert_eq!(epoch, 6);
        assert!(still_writer(db.conn(), None, ME, 6));
    }

    #[test]
    fn the_fence_follows_the_lock_copies() {
        let db = crate::Db::open_in_memory().unwrap();
        let epoch = claim(db.conn(), None, ME, NOW).unwrap();
        let fence = WriterFence::new(ME, None, epoch);
        assert!(fence.still_writer(db.conn()));
        record_discord_lease(db.conn(), epoch_lock(OTHER, NOW, epoch + 1).as_ref()).unwrap();
        assert!(!fence.still_writer(db.conn()));
    }

    #[test]
    fn a_lease_id_belongs_to_the_machine_that_stored_it() {
        let db = crate::Db::open_in_memory().unwrap();
        let token = new_lease_token().unwrap();
        assert_eq!(token.len(), 16);
        assert_ne!(token, new_lease_token().unwrap());
        assert_eq!(read_lease_token(db.conn(), ME).unwrap(), None);
        store_lease_token(db.conn(), ME, &token).unwrap();
        assert_eq!(read_lease_token(db.conn(), ME).unwrap(), Some(token));
        assert_eq!(read_lease_token(db.conn(), OTHER).unwrap(), None);
    }

    fn stamp_file(id: i64, hash: &str) -> StampFile {
        StampFile {
            machine_id: OTHER.to_string(),
            at: NOW,
            stamp: Stamp {
                audit_last_id: id,
                audit_last_hash: Some(hash.to_string()),
            },
        }
    }

    #[test]
    fn the_stamp_travels_through_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("backups");
        assert_eq!(read_folder_stamp(&root), None);
        let stamp = Stamp {
            audit_last_id: 4,
            audit_last_hash: Some("abcd".to_string()),
        };
        write_folder_stamp(&root, ME, NOW, &stamp).unwrap();
        let read = read_folder_stamp(&root).expect("the stamp must read");
        assert_eq!(read.machine_id, ME);
        assert_eq!(read.at, NOW);
        assert_eq!(read.stamp, stamp);
    }

    #[test]
    fn a_stamp_ahead_of_the_audit_chain_is_a_newer_copy() {
        let db = crate::Db::open_in_memory().unwrap();
        let event = crate::EventRecord {
            id: "evt-1".to_string(),
            name: "Night Shift Swap".to_string(),
            state: swap_core::EventState::Signup,
            seed: 1,
            settings_json: "{}".to_string(),
            created_at: NOW,
            updated_at: NOW,
        };
        crate::EventRepo::insert(db.conn(), &event).unwrap();
        let hash =
            crate::AuditRepo::insert(db.conn(), "evt-1", NOW, "Host", "One", None, "{}").unwrap();
        let mut folder = stamp_file(1, &hash);
        assert!(!is_behind(db.conn(), &folder).unwrap());
        folder = stamp_file(2, "elsewhere");
        assert!(is_behind(db.conn(), &folder).unwrap());
        folder = stamp_file(1, "elsewhere");
        assert!(
            is_behind(db.conn(), &folder).unwrap(),
            "an equal id with a different hash is a divergence"
        );
    }

    #[test]
    fn the_newer_copy_names_the_computer_that_wrote_the_stamp() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("backups");
        let db = crate::Db::open_in_memory().unwrap();
        assert_eq!(newer_copy(db.conn(), &root).unwrap(), None);
        write_folder_stamp(
            &root,
            OTHER,
            NOW,
            &Stamp {
                audit_last_id: 7,
                audit_last_hash: Some("abcd".to_string()),
            },
        )
        .unwrap();
        let copy = newer_copy(db.conn(), &root).unwrap().expect("a newer copy");
        assert_eq!(copy.machine_label(), "bbbbbbbb");
        assert_eq!(copy.audit_last_id, 7);
        assert_eq!(copy.at, NOW);
    }

    #[test]
    fn the_machine_id_is_stable_and_random() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("machine-id");
        let first = load_or_create_machine_id(&path).unwrap();
        assert_eq!(first.len(), 32);
        assert_eq!(load_or_create_machine_id(&path).unwrap(), first);
        let other = load_or_create_machine_id(&dir.path().join("other")).unwrap();
        assert_ne!(first, other);
    }
}
