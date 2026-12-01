//! The alt-account link (D-058, MSW-116).
//!
//! One person can hold two Discord accounts. The host links the second account
//! to the participant. The link is a host decision with a history: an unlink
//! sets `unlinked_at` and keeps the row, so the audit and the host can read
//! what happened.
//!
//! The link never copies a row. The seen set and the own-track set of a person
//! are the union of the linked accounts, computed on read. An unlink therefore
//! restores the previous behaviour without an undo step.

use rusqlite::{Connection, OptionalExtension, params};

use crate::db::DbError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AltLinkRecord {
    pub event_id: String,
    pub participant_id: String,
    pub linked_id: String,
    pub linked_at: i64,
    pub unlinked_at: Option<i64>,
}

pub struct LinkRepo;

impl LinkRepo {
    /// Link a second account. A link that was unlinked before becomes active
    /// again, so the pair keeps one row and the read stays a set.
    pub fn link(
        conn: &Connection,
        event_id: &str,
        participant_id: &str,
        linked_id: &str,
        now: i64,
    ) -> Result<(), DbError> {
        conn.execute(
            "INSERT INTO alt_links
                (event_id, participant_id, linked_id, linked_at, unlinked_at)
             VALUES (?1, ?2, ?3, ?4, NULL)
             ON CONFLICT(event_id, participant_id, linked_id) DO UPDATE SET
                linked_at = excluded.linked_at,
                unlinked_at = NULL",
            params![event_id, participant_id, linked_id, now],
        )?;
        Ok(())
    }

    /// Close the open link of one account. Returns false when the account has
    /// no open link.
    pub fn unlink(
        conn: &Connection,
        event_id: &str,
        user_id: &str,
        now: i64,
    ) -> Result<bool, DbError> {
        let changed = conn.execute(
            "UPDATE alt_links SET unlinked_at = ?3
             WHERE event_id = ?1 AND unlinked_at IS NULL
               AND (participant_id = ?2 OR linked_id = ?2)",
            params![event_id, user_id, now],
        )?;
        Ok(changed > 0)
    }

    /// Every account in the group of one account, sorted. An account with no
    /// link is a group of one. The second account of a link answers with the
    /// same group as its main account.
    pub fn accounts(
        conn: &Connection,
        event_id: &str,
        user_id: &str,
    ) -> Result<Vec<String>, DbError> {
        let mut statement = conn.prepare(
            "WITH root(id) AS (
                 SELECT COALESCE(
                     (SELECT participant_id FROM alt_links
                      WHERE event_id = ?1 AND linked_id = ?2 AND unlinked_at IS NULL),
                     ?2)
             )
             SELECT ?2 AS id
             UNION
             SELECT id FROM root
             UNION
             SELECT linked_id FROM alt_links
             WHERE event_id = ?1 AND unlinked_at IS NULL
               AND participant_id = (SELECT id FROM root)
             ORDER BY id",
        )?;
        let rows = statement
            .query_map(params![event_id, user_id], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    /// The open link of one account, in either direction.
    pub fn active_for(
        conn: &Connection,
        event_id: &str,
        user_id: &str,
    ) -> Result<Option<AltLinkRecord>, DbError> {
        let raw = conn
            .query_row(
                "SELECT event_id, participant_id, linked_id, linked_at, unlinked_at
                 FROM alt_links
                 WHERE event_id = ?1 AND unlinked_at IS NULL
                   AND (participant_id = ?2 OR linked_id = ?2)
                 LIMIT 1",
                params![event_id, user_id],
                |row| {
                    Ok(AltLinkRecord {
                        event_id: row.get(0)?,
                        participant_id: row.get(1)?,
                        linked_id: row.get(2)?,
                        linked_at: row.get(3)?,
                        unlinked_at: row.get(4)?,
                    })
                },
            )
            .optional()?;
        Ok(raw)
    }

    /// Every link of one event, open and closed. The audit and the host read
    /// this; the offer checks read `accounts`.
    pub fn list_for_event(
        conn: &Connection,
        event_id: &str,
    ) -> Result<Vec<AltLinkRecord>, DbError> {
        let mut statement = conn.prepare(
            "SELECT event_id, participant_id, linked_id, linked_at, unlinked_at
             FROM alt_links WHERE event_id = ?1 ORDER BY linked_at, participant_id",
        )?;
        let rows = statement
            .query_map(params![event_id], |row| {
                Ok(AltLinkRecord {
                    event_id: row.get(0)?,
                    participant_id: row.get(1)?,
                    linked_id: row.get(2)?,
                    linked_at: row.get(3)?,
                    unlinked_at: row.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Db;

    fn db() -> (tempfile::TempDir, Db) {
        let directory = tempfile::tempdir().unwrap();
        let db = Db::open(directory.path().join("swap.db")).unwrap();
        db.conn()
            .execute(
                "INSERT INTO events (id, name, state, seed, created_at, updated_at)
                 VALUES ('evt', 'Swap', 'active', 1, 0, 0)",
                [],
            )
            .unwrap();
        (directory, db)
    }

    #[test]
    fn an_unlinked_account_is_a_group_of_one() {
        let (_directory, db) = db();
        assert_eq!(
            LinkRepo::accounts(db.conn(), "evt", "alice").unwrap(),
            ["alice"]
        );
    }

    #[test]
    fn a_link_is_symmetric_for_the_group() {
        let (_directory, db) = db();
        LinkRepo::link(db.conn(), "evt", "alice", "alice-alt", 1).unwrap();
        assert_eq!(
            LinkRepo::accounts(db.conn(), "evt", "alice").unwrap(),
            ["alice", "alice-alt"]
        );
        assert_eq!(
            LinkRepo::accounts(db.conn(), "evt", "alice-alt").unwrap(),
            ["alice", "alice-alt"]
        );
    }

    #[test]
    fn an_unlink_closes_the_link_and_keeps_the_row() {
        let (_directory, db) = db();
        LinkRepo::link(db.conn(), "evt", "alice", "alice-alt", 1).unwrap();
        assert!(LinkRepo::unlink(db.conn(), "evt", "alice-alt", 2).unwrap());
        assert_eq!(
            LinkRepo::accounts(db.conn(), "evt", "alice").unwrap(),
            ["alice"]
        );
        let rows = LinkRepo::list_for_event(db.conn(), "evt").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].unlinked_at, Some(2));
        assert!(!LinkRepo::unlink(db.conn(), "evt", "alice", 3).unwrap());
    }

    #[test]
    fn a_relink_reopens_the_same_row() {
        let (_directory, db) = db();
        LinkRepo::link(db.conn(), "evt", "alice", "alice-alt", 1).unwrap();
        LinkRepo::unlink(db.conn(), "evt", "alice", 2).unwrap();
        LinkRepo::link(db.conn(), "evt", "alice", "alice-alt", 3).unwrap();
        assert_eq!(
            LinkRepo::accounts(db.conn(), "evt", "alice").unwrap(),
            ["alice", "alice-alt"]
        );
        let rows = LinkRepo::list_for_event(db.conn(), "evt").unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].unlinked_at, None);
    }
}
