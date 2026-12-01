//! The block lists (D-110, MSW-304).
//!
//! A block keeps one Discord account out of the swap. It has a scope: every
//! event of this host (`event_id` is `None`), or one event. A block is a host
//! decision with no history in this table; the audit log keeps the history.
//!
//! A ban from the Participants row also hides the person's name in the public
//! credits of that event when the host chooses so. That choice is per event,
//! so it has its own table: a block for every event does not change the
//! credits of an event that the person finished before.

use rusqlite::{Connection, OptionalExtension, params};

use crate::db::DbError;

/// One block. `event_id` is `None` for a block that covers every event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockRecord {
    pub event_id: Option<String>,
    pub user_id: String,
    /// The name the host saw when the block was made. The list shows it, so a
    /// host can read who an old block is about.
    pub display_name: String,
    /// The host's own note. It is never shown to the blocked person.
    pub note: String,
    pub created_at: i64,
}

pub struct BlockRepo;

impl BlockRepo {
    /// Add a block, or refresh the name and the note of an existing one.
    /// Returns true when the block is new.
    pub fn insert(conn: &Connection, block: &BlockRecord) -> Result<bool, DbError> {
        let existed = Self::get(conn, block.event_id.as_deref(), &block.user_id)?.is_some();
        conn.execute(
            "INSERT INTO blocks (event_id, user_id, display_name, note, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(scope_key, user_id) DO UPDATE SET
                display_name = excluded.display_name,
                note = excluded.note",
            params![
                block.event_id,
                block.user_id,
                block.display_name,
                block.note,
                block.created_at
            ],
        )?;
        Ok(!existed)
    }

    /// Remove one block. Returns false when no block had that scope.
    pub fn remove(
        conn: &Connection,
        event_id: Option<&str>,
        user_id: &str,
    ) -> Result<bool, DbError> {
        let changed = conn.execute(
            "DELETE FROM blocks WHERE scope_key = COALESCE(?1, '') AND user_id = ?2",
            params![event_id, user_id],
        )?;
        Ok(changed > 0)
    }

    pub fn get(
        conn: &Connection,
        event_id: Option<&str>,
        user_id: &str,
    ) -> Result<Option<BlockRecord>, DbError> {
        Ok(conn
            .query_row(
                "SELECT event_id, user_id, display_name, note, created_at FROM blocks
                 WHERE scope_key = COALESCE(?1, '') AND user_id = ?2",
                params![event_id, user_id],
                row_to_block,
            )
            .optional()?)
    }

    /// True when a block covers the account in this event: a block for every
    /// event, or a block for this event.
    pub fn covers(conn: &Connection, event_id: &str, user_id: &str) -> Result<bool, DbError> {
        Ok(conn
            .query_row(
                "SELECT 1 FROM blocks
                 WHERE user_id = ?2 AND (event_id IS NULL OR event_id = ?1)
                 LIMIT 1",
                params![event_id, user_id],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// True when a block for every event covers the account.
    pub fn covers_every_event(conn: &Connection, user_id: &str) -> Result<bool, DbError> {
        Ok(conn
            .query_row(
                "SELECT 1 FROM blocks WHERE user_id = ?1 AND event_id IS NULL LIMIT 1",
                params![user_id],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    /// Every block, the newest first.
    pub fn list(conn: &Connection) -> Result<Vec<BlockRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT event_id, user_id, display_name, note, created_at FROM blocks
             ORDER BY created_at DESC, user_id",
        )?;
        let rows = statement
            .query_map([], row_to_block)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

fn row_to_block(row: &rusqlite::Row<'_>) -> rusqlite::Result<BlockRecord> {
    Ok(BlockRecord {
        event_id: row.get(0)?,
        user_id: row.get(1)?,
        display_name: row.get(2)?,
        note: row.get(3)?,
        created_at: row.get(4)?,
    })
}

/// The people whose name the public credits of one event leave out (D-110).
pub struct HiddenCreditRepo;

impl HiddenCreditRepo {
    pub fn hide(conn: &Connection, event_id: &str, user_id: &str, now: i64) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO hidden_credits (event_id, user_id, created_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(event_id, user_id) DO NOTHING",
            params![event_id, user_id, now],
        )?;
        Ok(())
    }

    pub fn show(conn: &Connection, event_id: &str, user_id: &str) -> Result<bool, DbError> {
        let changed = conn.execute(
            "DELETE FROM hidden_credits WHERE event_id = ?1 AND user_id = ?2",
            params![event_id, user_id],
        )?;
        Ok(changed > 0)
    }

    pub fn list_for_event(conn: &Connection, event_id: &str) -> Result<Vec<String>, DbError> {
        let mut statement = conn
            .prepare("SELECT user_id FROM hidden_credits WHERE event_id = ?1 ORDER BY user_id")?;
        let rows = statement
            .query_map(params![event_id], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Db;

    fn db_with_event(event_id: &str) -> Db {
        let db = Db::open_in_memory().unwrap();
        db.conn()
            .execute(
                "INSERT INTO events (id, name, state, seed, settings_json, created_at, updated_at)
                 VALUES (?1, 'Swap', 'Signup', 1, '{}', 1, 1)",
                params![event_id],
            )
            .unwrap();
        db
    }

    fn block(event_id: Option<&str>, user_id: &str) -> BlockRecord {
        BlockRecord {
            event_id: event_id.map(str::to_string),
            user_id: user_id.to_string(),
            display_name: "Hana".to_string(),
            note: String::new(),
            created_at: 10,
        }
    }

    #[test]
    fn a_block_for_every_event_covers_each_event() {
        let db = db_with_event("evt-1");
        assert!(BlockRepo::insert(db.conn(), &block(None, "u-1")).unwrap());
        assert!(BlockRepo::covers(db.conn(), "evt-1", "u-1").unwrap());
        assert!(BlockRepo::covers(db.conn(), "evt-later", "u-1").unwrap());
        assert!(BlockRepo::covers_every_event(db.conn(), "u-1").unwrap());
        assert!(!BlockRepo::covers(db.conn(), "evt-1", "u-2").unwrap());
    }

    #[test]
    fn a_block_for_one_event_covers_only_that_event() {
        let db = db_with_event("evt-1");
        BlockRepo::insert(db.conn(), &block(Some("evt-1"), "u-1")).unwrap();
        assert!(BlockRepo::covers(db.conn(), "evt-1", "u-1").unwrap());
        assert!(!BlockRepo::covers(db.conn(), "evt-2", "u-1").unwrap());
        assert!(!BlockRepo::covers_every_event(db.conn(), "u-1").unwrap());
    }

    #[test]
    fn one_scope_holds_one_block_and_the_two_scopes_are_apart() {
        let db = db_with_event("evt-1");
        assert!(BlockRepo::insert(db.conn(), &block(None, "u-1")).unwrap());
        let mut again = block(None, "u-1");
        again.note = "second".to_string();
        assert!(
            !BlockRepo::insert(db.conn(), &again).unwrap(),
            "no second row"
        );
        assert!(BlockRepo::insert(db.conn(), &block(Some("evt-1"), "u-1")).unwrap());
        assert_eq!(BlockRepo::list(db.conn()).unwrap().len(), 2);
        assert_eq!(
            BlockRepo::get(db.conn(), None, "u-1")
                .unwrap()
                .unwrap()
                .note,
            "second"
        );
        // Removing the block for every event keeps the block for one event.
        assert!(BlockRepo::remove(db.conn(), None, "u-1").unwrap());
        assert!(!BlockRepo::remove(db.conn(), None, "u-1").unwrap());
        assert!(BlockRepo::covers(db.conn(), "evt-1", "u-1").unwrap());
        assert!(!BlockRepo::covers(db.conn(), "evt-2", "u-1").unwrap());
    }

    #[test]
    fn a_deleted_event_takes_its_blocks_and_credit_choices_with_it() {
        let db = db_with_event("evt-1");
        BlockRepo::insert(db.conn(), &block(Some("evt-1"), "u-1")).unwrap();
        BlockRepo::insert(db.conn(), &block(None, "u-2")).unwrap();
        HiddenCreditRepo::hide(db.conn(), "evt-1", "u-1", 5).unwrap();
        db.conn()
            .execute("DELETE FROM events WHERE id = 'evt-1'", [])
            .unwrap();
        let left: Vec<String> = BlockRepo::list(db.conn())
            .unwrap()
            .into_iter()
            .map(|block| block.user_id)
            .collect();
        assert_eq!(left, ["u-2"]);
        assert!(
            HiddenCreditRepo::list_for_event(db.conn(), "evt-1")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_hidden_credit_is_one_row_and_can_be_shown_again() {
        let db = db_with_event("evt-1");
        HiddenCreditRepo::hide(db.conn(), "evt-1", "u-1", 5).unwrap();
        HiddenCreditRepo::hide(db.conn(), "evt-1", "u-1", 6).unwrap();
        assert_eq!(
            HiddenCreditRepo::list_for_event(db.conn(), "evt-1").unwrap(),
            ["u-1"]
        );
        assert!(HiddenCreditRepo::show(db.conn(), "evt-1", "u-1").unwrap());
        assert!(!HiddenCreditRepo::show(db.conn(), "evt-1", "u-1").unwrap());
    }
}
