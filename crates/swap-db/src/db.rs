use std::path::Path;
use std::time::Duration;

use rusqlite::Connection;
use thiserror::Error;

use crate::migrations;
use crate::writer::WriterFence;

#[derive(Debug, Error)]
pub enum DbError {
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("schema version {found} is newer than supported {supported}")]
    SchemaTooNew { found: i64, supported: i64 },
    #[error("invalid enum value: {0}")]
    InvalidEnum(String),
    #[error("participant {participant} has already seen track {track}")]
    SeenPairRepeat { track: String, participant: String },
    #[error("the backup before the state transition failed: {0}")]
    BackupFailed(String),
}

impl DbError {
    /// SQLite reports a full disk.
    pub fn is_disk_full(&self) -> bool {
        matches!(
            self,
            DbError::Sqlite(rusqlite::Error::SqliteFailure(failure, _))
                if failure.code == rusqlite::ErrorCode::DiskFull
        )
    }
}

/// Runs before an event state transition, outside any transaction. The app
/// installs a backup here; an error refuses the transition.
pub type TransitionHook = Box<dyn Fn(&Db, &str) -> Result<(), String> + Send + Sync>;

/// Switch the database to WAL. SQLite does not call the busy handler for
/// this change, so a new database that other connections open at the same
/// time (the first launch) reports "database is locked". Retry for the
/// length of the busy timeout.
fn enable_wal(conn: &Connection) -> Result<(), DbError> {
    let mut attempts = 0;
    loop {
        // WAL returns a row; an in-memory database reports "memory".
        match conn.query_row("PRAGMA journal_mode = WAL", [], |row| {
            row.get::<_, String>(0)
        }) {
            Ok(_mode) => return Ok(()),
            Err(rusqlite::Error::SqliteFailure(error, _))
                if error.code == rusqlite::ErrorCode::DatabaseBusy && attempts < 100 =>
            {
                attempts += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(error) => return Err(error.into()),
        }
    }
}

/// A single SQLite connection with the project pragmas and migrations applied.
pub struct Db {
    conn: Connection,
    transition_hook: Option<TransitionHook>,
    writer_fence: Option<WriterFence>,
}

impl Db {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, DbError> {
        Self::from_connection(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self, DbError> {
        Self::from_connection(Connection::open_in_memory()?)
    }

    fn from_connection(mut conn: Connection) -> Result<Self, DbError> {
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        enable_wal(&conn)?;
        migrations::migrate(&mut conn)?;
        Ok(Self {
            conn,
            transition_hook: None,
            writer_fence: None,
        })
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    pub fn conn_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    /// Count the SQL statements this connection runs into `counter`. The
    /// performance measurement uses it to compare a load before and after a
    /// change (MSW-261). It only observes; it does not change a query.
    pub fn trace_queries(
        &mut self,
        counter: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    ) -> Result<(), DbError> {
        self.conn.trace_v2(
            rusqlite::trace::TraceEventCodes::SQLITE_TRACE_STMT,
            Some(move |event: rusqlite::trace::TraceEvent<'_>| {
                if matches!(event, rusqlite::trace::TraceEvent::Stmt(_, _)) {
                    counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
            }),
        )?;
        Ok(())
    }

    /// Install the hook that runs before every event state transition.
    pub fn with_transition_hook(mut self, hook: TransitionHook) -> Self {
        self.transition_hook = Some(hook);
        self
    }

    /// Run the transition hook for `event_id`. The engine calls this before it
    /// opens the transaction that changes the event state.
    pub fn before_transition(&self, event_id: &str) -> Result<(), DbError> {
        match &self.transition_hook {
            Some(hook) => hook(self, event_id).map_err(DbError::BackupFailed),
            None => Ok(()),
        }
    }

    /// Install the single-writer fence of the running bot.
    pub fn with_writer_fence(mut self, fence: WriterFence) -> Self {
        self.writer_fence = Some(fence);
        self
    }

    /// The fencing check before each send. A database without a fence (a
    /// test or a host command) always writes.
    pub fn still_writer(&self) -> bool {
        self.writer_fence
            .as_ref()
            .is_none_or(|fence| fence.still_writer(&self.conn))
    }

    pub fn schema_version(&self) -> Result<i64, DbError> {
        migrations::schema_version(&self.conn)
    }
}

#[cfg(test)]
mod disk_full_tests {
    use super::DbError;

    #[test]
    fn only_sqlite_full_is_a_full_disk() {
        let error = |code| {
            DbError::Sqlite(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(code),
                None,
            ))
        };
        assert!(error(rusqlite::ffi::SQLITE_FULL).is_disk_full());
        assert!(!error(rusqlite::ffi::SQLITE_READONLY).is_disk_full());
    }
}
