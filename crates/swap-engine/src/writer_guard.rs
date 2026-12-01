//! The host write guard (MSW-271).
//!
//! The writer lock decides which computer runs the bot. It also decides which
//! computer may change the event data: a second computer that shares the
//! backup folder must not open a round, edit the plan, change settings, remove
//! a person, or restore while the owner is at work, or the two copies diverge
//! without a banner.
//!
//! The guard allows a write on the owner, and refuses it with a typed
//! [`ForeignWriter`] on any other copy. An allowed write stamps the head of
//! the audit chain into the shared folder, so a copy that is behind sees the
//! newer copy and can name it. A copy that is behind is refused too: it is
//! the older one and must not act.

use std::path::Path;

use serde::{Deserialize, Serialize};
use swap_db::writer::{self, WriterError, WriterState};

/// The newer copy that the shared folder names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewerCopy {
    /// The short label of the computer that wrote the stamp.
    pub owner_name: String,
    /// When that computer last wrote it, in UTC seconds.
    pub last_seen: i64,
    /// The newest audit entry of that copy. Larger is newer.
    pub sequence: i64,
}

/// The typed refusal: who owns the event, when it was last seen, and, when
/// this copy is the older one, the newer copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForeignWriter {
    pub owner_name: String,
    pub last_seen: i64,
    pub newer_copy: Option<NewerCopy>,
}

/// Whether a command may change the event data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteAccess {
    Allowed,
    Refused(ForeignWriter),
}

/// Decide whether this computer may write. When it may, stamp the local head
/// into the shared folder (best effort: the lock, not the stamp, is the
/// authority). Reads never call this.
pub fn admit(
    conn: &swap_db::Connection,
    root: Option<&Path>,
    me: &str,
    now: i64,
) -> Result<WriteAccess, WriterError> {
    let newer = root
        .map(|root| writer::newer_copy(conn, root))
        .transpose()?
        .flatten()
        .map(|copy| NewerCopy {
            owner_name: copy.machine_label(),
            last_seen: copy.at,
            sequence: copy.audit_last_id,
        });
    let state = writer::check(conn, root, me, now)?;
    let refusal = match state {
        WriterState::Foreign(lock) => Some(ForeignWriter {
            owner_name: lock.machine_label(),
            last_seen: lock.heartbeat_at,
            newer_copy: newer,
        }),
        // The owner is not at work, but the folder holds a copy that is ahead
        // of this one: this copy must not add to the divergence.
        _ if newer.is_some() => {
            let newer = newer.expect("checked above");
            Some(ForeignWriter {
                owner_name: newer.owner_name.clone(),
                last_seen: newer.last_seen,
                newer_copy: Some(newer),
            })
        }
        _ => None,
    };
    if let Some(refusal) = refusal {
        return Ok(WriteAccess::Refused(refusal));
    }
    if let Some(root) = root
        && let Ok(stamp) = writer::db_stamp(conn)
    {
        let _ = writer::write_folder_stamp(root, me, now, &stamp);
    }
    Ok(WriteAccess::Allowed)
}

/// The refusal as one sentence for a caller that only shows text.
pub fn refusal_text(refusal: &ForeignWriter) -> String {
    format!(
        "Another computer owns this event. That computer is {}. This computer did not change anything. Take over on this computer, or change the event on the other computer.",
        refusal.owner_name
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use swap_db::Db;

    const ME: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const OTHER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const NOW: i64 = 1_800_000_000;

    fn audit(db: &Db, action: &str) {
        swap_db::AuditRepo::insert(db.conn(), "evt-1", NOW, "Host", action, None, "{}").unwrap();
    }

    struct Copies {
        dir: tempfile::TempDir,
        root: std::path::PathBuf,
        mine: Db,
        theirs: Db,
    }

    /// Two computers, one shared folder: each has its own database file.
    fn copies() -> Copies {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("backups");
        let mine = Db::open(dir.path().join("mine.db")).unwrap();
        let theirs = Db::open(dir.path().join("theirs.db")).unwrap();
        Copies {
            dir,
            root,
            mine,
            theirs,
        }
    }

    #[test]
    fn the_owner_may_write_and_the_other_copy_may_not() {
        let copies = copies();
        assert_eq!(
            admit(copies.mine.conn(), Some(&copies.root), ME, NOW).unwrap(),
            WriteAccess::Allowed
        );
        writer::take_over(
            copies.theirs.conn(),
            Some(&copies.root),
            OTHER,
            NOW,
            writer::TAKEOVER_CONFIRMATION,
        )
        .unwrap();
        let refusal = match admit(copies.mine.conn(), Some(&copies.root), ME, NOW + 30).unwrap() {
            WriteAccess::Refused(refusal) => refusal,
            WriteAccess::Allowed => panic!("a foreign owner must refuse the write"),
        };
        assert_eq!(refusal.owner_name, "bbbbbbbb");
        assert_eq!(refusal.last_seen, NOW);
    }

    #[test]
    fn an_allowed_write_stamps_the_head_of_the_audit_chain() {
        let copies = copies();
        audit(&copies.mine, "Event created");
        admit(copies.mine.conn(), Some(&copies.root), ME, NOW).unwrap();
        let stamp = writer::read_folder_stamp(&copies.root).expect("the owner must stamp");
        assert_eq!(stamp.machine_id, ME);
        assert_eq!(stamp.stamp, writer::db_stamp(copies.mine.conn()).unwrap());
        assert_eq!(stamp.stamp.audit_last_id, 1);
    }

    #[test]
    fn a_copy_that_is_behind_names_the_newer_copy_and_refuses() {
        let copies = copies();
        // The other computer owns the event and wrote two entries.
        swap_db::EventRepo::insert(
            copies.theirs.conn(),
            &swap_db::EventRecord {
                id: "evt-1".to_string(),
                name: "Night Shift Swap".to_string(),
                state: swap_core::EventState::Signup,
                seed: 1,
                settings_json: "{}".to_string(),
                created_at: NOW,
                updated_at: NOW,
            },
        )
        .unwrap();
        audit(&copies.theirs, "Event created");
        audit(&copies.theirs, "Plan saved");
        writer::take_over(
            copies.theirs.conn(),
            Some(&copies.root),
            OTHER,
            NOW,
            writer::TAKEOVER_CONFIRMATION,
        )
        .unwrap();
        admit(copies.theirs.conn(), Some(&copies.root), OTHER, NOW).unwrap();
        // The owner stops. The local copy is now free, but it is behind.
        let refusal = match admit(
            copies.mine.conn(),
            Some(&copies.root),
            ME,
            NOW + writer::STALE_AFTER_SECS,
        )
        .unwrap()
        {
            WriteAccess::Refused(refusal) => refusal,
            WriteAccess::Allowed => panic!("an older copy must not act"),
        };
        assert_eq!(refusal.owner_name, "bbbbbbbb");
        let newer = refusal
            .newer_copy
            .as_ref()
            .expect("the newer copy is named");
        // Two entries plus the takeover entry.
        assert_eq!(newer.sequence, 3);
        assert_eq!(newer.last_seen, NOW);
        assert!(refusal_text(&refusal).contains("bbbbbbbb"));
    }

    #[test]
    fn a_takeover_lets_the_stale_copy_write_and_stops_the_other() {
        let copies = copies();
        writer::take_over(
            copies.theirs.conn(),
            Some(&copies.root),
            OTHER,
            NOW,
            writer::TAKEOVER_CONFIRMATION,
        )
        .unwrap();
        assert!(matches!(
            admit(copies.mine.conn(), Some(&copies.root), ME, NOW + 30).unwrap(),
            WriteAccess::Refused(_)
        ));
        writer::take_over(
            copies.mine.conn(),
            Some(&copies.root),
            ME,
            NOW + 60,
            writer::TAKEOVER_CONFIRMATION,
        )
        .unwrap();
        assert_eq!(
            admit(copies.mine.conn(), Some(&copies.root), ME, NOW + 90).unwrap(),
            WriteAccess::Allowed
        );
        // The other computer's next heartbeat sees the takeover.
        assert!(matches!(
            writer::heartbeat(copies.theirs.conn(), Some(&copies.root), OTHER, 1, NOW + 90)
                .unwrap(),
            WriterState::Foreign(_)
        ));
    }

    #[test]
    fn a_takeover_makes_the_older_copy_the_owner_and_clears_the_newer_stamp() {
        let copies = copies();
        writer::write_folder_stamp(
            &copies.root,
            OTHER,
            NOW,
            &writer::Stamp {
                audit_last_id: 9,
                audit_last_hash: Some("ff".repeat(32)),
            },
        )
        .unwrap();
        assert!(matches!(
            admit(copies.mine.conn(), Some(&copies.root), ME, NOW).unwrap(),
            WriteAccess::Refused(_)
        ));
        writer::take_over(
            copies.mine.conn(),
            Some(&copies.root),
            ME,
            NOW + 60,
            writer::TAKEOVER_CONFIRMATION,
        )
        .unwrap();
        assert_eq!(
            admit(copies.mine.conn(), Some(&copies.root), ME, NOW + 90).unwrap(),
            WriteAccess::Allowed
        );
        let stamp = writer::read_folder_stamp(&copies.root).expect("the owner stamps");
        assert_eq!(stamp.machine_id, ME);
    }

    #[test]
    fn a_refusal_does_not_write_anything() {
        let copies = copies();
        audit(&copies.mine, "Event created");
        let before = swap_db::AuditRepo::list_for_event(copies.mine.conn(), "evt-1")
            .unwrap()
            .len();
        writer::take_over(
            copies.theirs.conn(),
            Some(&copies.root),
            OTHER,
            NOW,
            writer::TAKEOVER_CONFIRMATION,
        )
        .unwrap();
        assert!(matches!(
            admit(copies.mine.conn(), Some(&copies.root), ME, NOW + 1).unwrap(),
            WriteAccess::Refused(_)
        ));
        let after = swap_db::AuditRepo::list_for_event(copies.mine.conn(), "evt-1")
            .unwrap()
            .len();
        assert_eq!(before, after);
        drop(copies.dir);
    }
}
