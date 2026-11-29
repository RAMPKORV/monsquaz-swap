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

/// Runs before an event state transition, outside any transaction. The app
/// installs a backup here; an error refuses the transition.
pub type TransitionHook = Box<dyn Fn(&Db, &str) -> Result<(), String> + Send + Sync>;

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
        // WAL returns a row; an in-memory database reports "memory".
        let _mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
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
