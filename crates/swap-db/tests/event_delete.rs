//! Deleting one event from this computer (MSW-152).
//!
//! The delete removes the event and every row that belongs to it, keeps rows
//! that belong to another event, keeps a file blob that another event also
//! references, refuses while the event still has live work, and leaves one
//! audit entry that survives the event row.

use swap_core::{
    AssignmentStatus, EventState, Membership, Readiness, Role, RoundKind, RoundStatus, TrackState,
};
use swap_db::backup;
use swap_db::delete::delete_event_confirmed;
use swap_db::{
    AssignmentRecord, AssignmentRepo, AuditRepo, Db, EventRecord, EventRepo, EventRoundRecord,
    FileRecord, FileRepo, MetaRepo, ParticipantRecord, ParticipantRepo, RoundRepo, TrackRecord,
    TrackRepo,
};

const T0: i64 = 1_800_000_000;

/// Delete through the typed-name path (D-126), the only production entry
/// point. `two_events` names each event "Swap <id>".
fn delete_at(
    db: &Db,
    event_id: &str,
    now: i64,
) -> Result<swap_db::delete::EventDeleteReport, String> {
    delete_event_confirmed(db, event_id, &format!("Swap {event_id}"), now)
}

fn event(id: &str, state: EventState) -> EventRecord {
    EventRecord {
        id: id.to_string(),
        name: format!("Swap {id}"),
        state,
        seed: 7,
        settings_json: "{}".to_string(),
        created_at: T0,
        updated_at: T0,
    }
}

fn participant(event_id: &str, user_id: &str) -> ParticipantRecord {
    ParticipantRecord {
        event_id: event_id.to_string(),
        user_id: user_id.to_string(),
        display_name: user_id.to_string(),
        role: Role::Participant,
        membership: Membership::Active,
        readiness: Readiness::Ready,
        timezone: "Europe/Stockholm".to_string(),
        max_handoffs: 1,
        created_at: T0,
        updated_at: T0,
    }
}

fn track(event_id: &str, code: &str, owner_id: &str) -> TrackRecord {
    TrackRecord {
        event_id: event_id.to_string(),
        code: code.to_string(),
        owner_id: owner_id.to_string(),
        state: TrackState::AwaitingHandoff,
        created_at: T0,
    }
}

fn file(event_id: &str, id: &str, track_code: &str, hash: &str) -> FileRecord {
    FileRecord {
        id: id.to_string(),
        event_id: event_id.to_string(),
        track_code: track_code.to_string(),
        version: 1,
        holder_id: "holder".to_string(),
        sha256: hash.to_string(),
        size: 12,
        extension: "it".to_string(),
        storage_path: format!("{}/{hash}", &hash[..2]),
        original_sha256: None,
        original_storage_path: None,
        audio_verified: false,
        scrub_summary_json: "{}".to_string(),
        created_at: T0,
        source: "participant".to_string(),
        basis_version: None,
        extra_material: false,
    }
}

/// Two events with one track and one file each. Both files may use `hash`.
fn two_events(db: &Db, first_hash: &str, second_hash: &str) {
    for (id, hash) in [("evt-1", first_hash), ("evt-2", second_hash)] {
        EventRepo::insert(db.conn(), &event(id, EventState::Archived)).unwrap();
        ParticipantRepo::upsert(db.conn(), &participant(id, &format!("{id}-owner"))).unwrap();
        TrackRepo::insert(db.conn(), &track(id, "T01", &format!("{id}-owner"))).unwrap();
        let mut record = file(id, &format!("{id}-file"), "T01", hash);
        record.holder_id = format!("{id}-owner");
        FileRepo::insert(db.conn(), &record).unwrap();
    }
}

fn open_round(db: &Db, event_id: &str) {
    RoundRepo::insert(
        db.conn(),
        &EventRoundRecord {
            event_id: event_id.to_string(),
            round_no: 1,
            kind: RoundKind::Seed,
            status: RoundStatus::Open,
            opened_at: Some(T0),
            closed_at: None,
            deadline_at: None,
            original_deadline_at: None,
            final_round: false,
            deadline_moves: 0,
        },
    )
    .unwrap();
}

fn offer(db: &Db, event_id: &str) {
    ParticipantRepo::upsert(
        db.conn(),
        &participant(event_id, &format!("{event_id}-other")),
    )
    .unwrap();
    AssignmentRepo::insert(
        db.conn(),
        &AssignmentRecord {
            id: format!("{event_id}-turn"),
            event_id: event_id.to_string(),
            track_code: "T01".to_string(),
            participant_id: format!("{event_id}-other"),
            round: 1,
            status: AssignmentStatus::Offered,
            offered_at: T0,
            claimed_at: None,
            due_at: None,
            submitted_at: None,
            created_at: T0,
            updated_at: T0,
            extension_secs: 0,
            claim_deadline_at: None,
            late_by_host: false,
        },
    )
    .unwrap();
}

fn count(db: &Db, table: &str, event_id: &str) -> i64 {
    db.conn()
        .query_row(
            &format!("SELECT COUNT(*) FROM {table} WHERE event_id = ?1"),
            [event_id],
            |row| row.get(0),
        )
        .unwrap()
}

#[test]
fn deleting_an_event_keeps_the_other_event_and_its_files() {
    let db = Db::open_in_memory().unwrap();
    two_events(&db, &"a".repeat(64), &"b".repeat(64));

    delete_at(&db, "evt-1", T0 + 10).unwrap();

    assert!(EventRepo::get(db.conn(), "evt-1").unwrap().is_none());
    assert!(EventRepo::get(db.conn(), "evt-2").unwrap().is_some());
    assert_eq!(count(&db, "files", "evt-2"), 1);
    assert_eq!(count(&db, "tracks", "evt-2"), 1);
    assert_eq!(count(&db, "participants", "evt-2"), 1);
    assert!(FileRepo::get(db.conn(), "evt-2-file").unwrap().is_some());
    assert_eq!(count(&db, "files", "evt-1"), 0);
    assert_eq!(count(&db, "tracks", "evt-1"), 0);
    assert_eq!(count(&db, "participants", "evt-1"), 0);

    // A paused Round 1 is the same dead end.
    EventRepo::set_state(db.conn(), "evt-2", EventState::Paused, T0).unwrap();
    open_round(&db, "evt-2");
    delete_at(&db, "evt-2", T0 + 20).unwrap();
}

#[test]
fn a_file_shared_by_two_events_is_kept() {
    let shared = "c".repeat(64);
    let unique = "d".repeat(64);
    let db = Db::open_in_memory().unwrap();
    two_events(&db, &shared, &shared);
    // Event 1 also has a file that only it holds.
    TrackRepo::insert(db.conn(), &track("evt-1", "T02", "evt-1-other-owner")).unwrap();
    FileRepo::insert(
        db.conn(),
        &FileRecord {
            id: "evt-1-only".to_string(),
            ..file("evt-1", "evt-1-only", "T02", &unique)
        },
    )
    .unwrap();

    let report = delete_at(&db, "evt-1", T0 + 10).unwrap();

    assert!(report.removable_blobs.contains(&unique));
    assert!(!report.removable_blobs.contains(&shared));
    assert_eq!(count(&db, "files", "evt-2"), 1);
}

#[test]
fn an_open_round_blocks_the_delete_and_names_the_fix() {
    let db = Db::open_in_memory().unwrap();
    two_events(&db, &"e".repeat(64), &"f".repeat(64));
    open_round(&db, "evt-1");

    let error = delete_at(&db, "evt-1", T0 + 10).unwrap_err();

    assert!(error.contains("open round"), "{error}");
    assert!(error.contains("Finish the round"), "{error}");
    assert!(EventRepo::get(db.conn(), "evt-1").unwrap().is_some());
}

#[test]
fn a_live_offer_blocks_the_delete_and_names_the_fix() {
    let db = Db::open_in_memory().unwrap();
    two_events(&db, &"1".repeat(64), &"2".repeat(64));
    offer(&db, "evt-1");

    let error = delete_at(&db, "evt-1", T0 + 10).unwrap_err();

    assert!(error.contains("live offer"), "{error}");
    assert!(EventRepo::get(db.conn(), "evt-1").unwrap().is_some());
}

// D-126: the host types the event name before the delete.
// scenario: The delete needs the exact event name
// scenario: Delete event data asks for the event name
#[test]
fn the_delete_needs_the_exact_event_name() {
    let db = Db::open_in_memory().unwrap();
    two_events(&db, &"3".repeat(64), &"4".repeat(64));

    let wrong = delete_event_confirmed(&db, "evt-1", "Swap evt-2", T0 + 10).unwrap_err();
    assert!(wrong.contains("Type the event name"), "{wrong}");
    assert!(EventRepo::get(db.conn(), "evt-1").unwrap().is_some());

    let report = delete_event_confirmed(&db, "evt-1", "  Swap evt-1  ", T0 + 11).unwrap();
    assert_eq!(report.event_id, "evt-1");
    assert!(EventRepo::get(db.conn(), "evt-1").unwrap().is_none());
    assert!(EventRepo::get(db.conn(), "evt-2").unwrap().is_some());
}

// R4 host M2: a Round 1 that nobody sends a track to must not be a dead end.
// The host can delete an event while people can still join; the UI confirm
// comes first.
// scenario: The host deletes an event while people can still join
#[test]
fn an_event_with_joining_open_can_be_deleted() {
    let db = Db::open_in_memory().unwrap();
    two_events(&db, &"7".repeat(64), &"8".repeat(64));
    EventRepo::set_state(db.conn(), "evt-1", EventState::Signup, T0).unwrap();
    open_round(&db, "evt-1");

    delete_at(&db, "evt-1", T0 + 10).unwrap();

    assert!(EventRepo::get(db.conn(), "evt-1").unwrap().is_none());
    assert!(EventRepo::get(db.conn(), "evt-2").unwrap().is_some());
    assert_eq!(count(&db, "participants", "evt-1"), 0);

    // A paused Round 1 is the same dead end.
    EventRepo::set_state(db.conn(), "evt-2", EventState::Paused, T0).unwrap();
    open_round(&db, "evt-2");
    delete_at(&db, "evt-2", T0 + 20).unwrap();
}

#[test]
fn the_deletion_audit_entry_survives_the_event_and_names_no_person() {
    let db = Db::open_in_memory().unwrap();
    two_events(&db, &"3".repeat(64), &"4".repeat(64));

    delete_at(&db, "evt-1", T0 + 10).unwrap();

    let entries = AuditRepo::list_for_event(db.conn(), "evt-1").unwrap();
    let entry = entries
        .iter()
        .find(|entry| entry.action == "Event deleted")
        .expect("the deletion audit entry survives the event");
    assert_eq!(entry.actor, "Host");
    assert_eq!(entry.at, T0 + 10);
    let text = format!(
        "{} {}",
        entry.subject.clone().unwrap_or_default(),
        entry.detail_json
    );
    assert!(
        !text.contains("evt-1-owner"),
        "no participant identity: {text}"
    );
}

// D-127: the delete removes the event-scoped state that later features added,
// and it filters the restore state instead of leaving the event name there.
// scenario: The delete removes the event from the restore state
#[test]
fn the_delete_removes_event_scoped_meta_and_restore_state() {
    use swap_db::restore_recovery::{LAST_KEY, PENDING_KEY};

    let db = Db::open_in_memory().unwrap();
    two_events(&db, &"a".repeat(64), &"b".repeat(64));
    for key in [
        "status_post.channel.evt-1".to_string(),
        "status_post.message.evt-1".to_string(),
        "event-pause:evt-1".to_string(),
        "event-pause-release:evt-1".to_string(),
        "event.evt-1.auto_skip_since".to_string(),
        "async-stop:evt-1".to_string(),
        "queue_titles:evt-1".to_string(),
        "file.source:evt-1:T01".to_string(),
        "file.source:evt-2:T01".to_string(),
        "event-pause:evt-2".to_string(),
    ] {
        MetaRepo::set(db.conn(), &key, "1").unwrap();
    }
    MetaRepo::set(
        db.conn(),
        PENDING_KEY,
        &serde_json::json!({
            "events": ["evt-1", "evt-2"],
            "backupAt": 1,
            "restoredAt": 2,
            "unread": ["evt-1-owner", "evt-2-owner"],
            "threads": [
                {"threadId": "thread-evt-1", "userId": "evt-1-owner", "eventId": "evt-1"},
                {"threadId": "thread-evt-2", "userId": "evt-2-owner", "eventId": "evt-2"}
            ],
            "loss": {
                "entries": [
                    {"eventId": "evt-1", "participantId": "evt-1-owner", "trackCode": "T01"},
                    {"eventId": "evt-2", "trackCode": "T02"}
                ],
                "tracks": ["T01", "T02"],
                "people": [{"userId": "evt-1-owner", "displayName": "Owner"}]
            },
            "baseline": [
                {"eventId": "evt-1", "trackCode": "T01", "version": 1, "sha256": "aa"},
                {"eventId": "evt-2", "trackCode": "T02", "version": 1, "sha256": "bb"}
            ],
            "reconciliation": [
                {"eventId": "evt-1", "trackCode": "T01", "direction": "behind"},
                {"eventId": "evt-2", "trackCode": "T02", "direction": "behind"}
            ],
            "resurrected": ["T01", "T02"]
        })
        .to_string(),
    )
    .unwrap();
    MetaRepo::set(
        db.conn(),
        LAST_KEY,
        &serde_json::json!({
            "events": ["evt-1"],
            "backupAt": 1,
            "summary": {"turns": 0, "files": 0, "decisions": 0, "at": 2}
        })
        .to_string(),
    )
    .unwrap();

    delete_at(&db, "evt-1", T0 + 10).unwrap();

    for key in [
        "status_post.channel.evt-1",
        "status_post.message.evt-1",
        "event-pause:evt-1",
        "event-pause-release:evt-1",
        "event.evt-1.auto_skip_since",
        "async-stop:evt-1",
        "queue_titles:evt-1",
        "file.source:evt-1:T01",
    ] {
        assert_eq!(MetaRepo::get(db.conn(), key).unwrap(), None, "{key}");
    }
    assert_eq!(
        MetaRepo::get(db.conn(), "file.source:evt-2:T01").unwrap(),
        Some("1".to_string())
    );
    assert_eq!(
        MetaRepo::get(db.conn(), "event-pause:evt-2").unwrap(),
        Some("1".to_string())
    );
    let pending = MetaRepo::get(db.conn(), PENDING_KEY).unwrap().unwrap();
    assert!(!pending.contains("evt-1"), "{pending}");
    assert!(!pending.contains("evt-1-owner"), "{pending}");
    assert!(
        !pending.contains("thread-evt-1"),
        "the deleted thread stays out: {pending}"
    );
    assert!(
        !pending.contains("T01"),
        "the deleted track stays out: {pending}"
    );
    assert!(pending.contains("evt-2"), "{pending}");
    assert!(pending.contains("evt-2-owner"), "{pending}");
    assert!(pending.contains("thread-evt-2"), "{pending}");
    assert!(pending.contains("T02"), "{pending}");
    assert_eq!(MetaRepo::get(db.conn(), LAST_KEY).unwrap(), None);
}

#[test]
fn recovery_copies_lose_the_event_and_keep_the_other_one() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let copy = data.join("pre-restore").join("100");
    std::fs::create_dir_all(&copy).unwrap();
    {
        let db = Db::open(copy.join("monsquaz.db")).unwrap();
        two_events(&db, &"5".repeat(64), &"6".repeat(64));
        SwapAudit::write(&db, "evt-1");
    }

    let cleaned = backup::delete_event_from_recovery_copies(&data, "evt-1").unwrap();

    assert_eq!(cleaned, 1);
    let db = Db::open(copy.join("monsquaz.db")).unwrap();
    assert!(EventRepo::get(db.conn(), "evt-1").unwrap().is_none());
    assert!(EventRepo::get(db.conn(), "evt-2").unwrap().is_some());
    assert!(
        AuditRepo::list_for_event(db.conn(), "evt-1")
            .unwrap()
            .is_empty()
    );
}

struct SwapAudit;

impl SwapAudit {
    fn write(db: &Db, event_id: &str) {
        AuditRepo::insert(db.conn(), event_id, T0, "Host", "Event created", None, "{}").unwrap();
    }
}
