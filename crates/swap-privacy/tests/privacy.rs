use std::io::{Cursor, Read};

use swap_db::{
    AssignmentRepo, AuditRepo, Connection, Db, DeliveryRepo, DmCursorRepo, FallbackThreadRepo,
    FileRepo, MetaRepo, PackRecord, PackRepo, ParticipantRepo, PlanRepo, ProcessedAttachmentRepo,
    RestoreRepo, SeenRepo, TrackRepo, migrations,
};
use swap_engine::{
    Effect, EventSettings, JoinRequest, PassthroughPreparer, SubmitRequest, claim,
    create_event_with_secret, expire_offer, generate_schedule, join_with_seed, lock_roster,
    open_round, open_seed_round, pass_fill_in_unchanged, reveal, start_event, submit,
    unresolved_turns,
};
use swap_files::BlobStore;
use swap_privacy::{PrivacyError, delete_participant, export_participant};

const EVENT: &str = "privacy-event";
const T0: i64 = 1_000;
const T1: i64 = 2_000;
const T2: i64 = 2_100;
const T3: i64 = 2_200;
const T4: i64 = 2_300;
const T5: i64 = 2_400;
const T6: i64 = 2_500;
const T7: i64 = 2_600;
const T8: i64 = 2_700;

struct Fixture {
    db: Db,
    store: BlobStore,
    _directory: tempfile::TempDir,
}

impl Fixture {
    fn new(participants: usize) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let db = Db::open_in_memory().unwrap();
        create_event_with_secret(
            &db,
            EVENT,
            "Privacy Test",
            42,
            &EventSettings::default(),
            Some("0000000000000000000000000000002a"),
            T0,
        )
        .unwrap();
        let pack = store.store(b"IMPMprivacy-pack").unwrap();
        PackRepo::insert(
            db.conn(),
            &PackRecord {
                id: "privacy-pack".to_string(),
                event_id: EVENT.to_string(),
                filename: "pack.zip".to_string(),
                sha256: pack.sha256.clone(),
                size: pack.size,
                storage_path: pack.relative_path.clone(),
                created_at: T0,
                locked_at: None,
            },
        )
        .unwrap();
        open_seed_round(&db, EVENT, T0 + 1_000_000, None, T0).unwrap();
        for index in 0..participants {
            join(&db, &store, index);
        }
        lock_roster(&db, EVENT, T1).unwrap();
        generate_schedule(&db, EVENT, T2).unwrap();
        start_event(&db, EVENT, T3).unwrap();
        Self {
            db,
            store,
            _directory: directory,
        }
    }

    fn open(&self, round: u32, now: i64) -> Vec<(String, String, String)> {
        let outcome = open_round(&self.db, EVENT, round, now).unwrap();
        outcome
            .effects
            .into_iter()
            .filter_map(|effect| match effect {
                Effect::Offer {
                    user_id,
                    assignment_id,
                    track_code,
                    ..
                } => Some((user_id, assignment_id, track_code)),
                _ => None,
            })
            .collect()
    }

    fn submit_all(&self, round: u32, now: i64) {
        for (index, (user_id, assignment_id, _track)) in
            self.open(round, now).into_iter().enumerate()
        {
            claim(
                &self.db,
                &self.store,
                EVENT,
                &assignment_id,
                &user_id,
                now + 10,
            )
            .unwrap();
            let bytes = seed_bytes(100 + round as usize * 10 + index);
            submit(
                &self.db,
                &self.store,
                &PassthroughPreparer,
                &SubmitRequest {
                    event_id: EVENT,
                    user_id: &user_id,
                    filename: "edit.it",
                    bytes: &bytes,
                },
                now + 20,
            )
            .unwrap();
        }
    }
}

fn join(db: &Db, store: &BlobStore, index: usize) {
    let user_id = user(index);
    let bytes = seed_bytes(index);
    join_with_seed(
        db,
        store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: &user_id,
            display_name: &format!("Person {index}"),
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &bytes,
        },
        T0,
    )
    .unwrap();
}

fn user(index: usize) -> String {
    format!("user-{index:02}")
}

fn seed_bytes(salt: usize) -> Vec<u8> {
    let mut bytes = vec![0u8; 128];
    bytes[..4].copy_from_slice(b"IMPM");
    for (index, byte) in bytes[4..].iter_mut().enumerate() {
        *byte = ((salt * 37 + index * 11) & 0xFF) as u8;
    }
    bytes
}

fn count(db: &Db, sql: &str, value: &str) -> i64 {
    db.conn().query_row(sql, [value], |row| row.get(0)).unwrap()
}

// scenario: A participant exports their data
#[test]
fn an_export_contains_only_the_participants_data() {
    let fixture = Fixture::new(3);
    fixture.submit_all(0, T4);
    let round_one = fixture.open(1, T7);
    for (_, assignment_id, _) in &round_one {
        expire_offer(&fixture.db, EVENT, assignment_id, T7 + 172_801).unwrap();
    }
    // An expired turn is not a resolution: the host passes each track
    // unchanged before the reveal (MSW-213).
    for turn in unresolved_turns(&fixture.db, EVENT, 1).unwrap() {
        pass_fill_in_unchanged(
            &fixture.db,
            EVENT,
            &turn.track_code,
            turn.round,
            T7 + 172_802,
        )
        .unwrap();
    }
    reveal(&fixture.db, EVENT, T8).unwrap();

    let export = export_participant(&fixture.db, &fixture.store, EVENT, &user(0), T8 + 1).unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(export.zip)).unwrap();
    let mut manifest = String::new();
    zip.by_name("participant.json")
        .unwrap()
        .read_to_string(&mut manifest)
        .unwrap();
    assert!(manifest.contains("user-00"));
    assert!(manifest.contains("Person 0"));
    assert!(!manifest.contains("user-01"));
    assert!(!manifest.contains("user-02"));
    assert!(!manifest.contains("Person 1"));
    assert!(!manifest.contains("Person 2"));

    let value: serde_json::Value = serde_json::from_str(&manifest).unwrap();
    let files = value["files"].as_array().unwrap();
    assert_eq!(files.len(), 2, "seed and one submission");
    for info in files {
        let path = info["pathInZip"].as_str().unwrap();
        let mut data = Vec::new();
        zip.by_name(path).unwrap().read_to_end(&mut data).unwrap();
        assert_eq!(
            swap_files::sha256_hex(&data),
            info["sha256"].as_str().unwrap()
        );
    }
    assert_eq!(value["seededTracks"].as_array().unwrap().len(), 1);
    assert_eq!(value["seenPairs"].as_array().unwrap().len(), 1);
}

#[test]
fn a_missing_participant_export_is_refused() {
    let fixture = Fixture::new(2);
    let error = export_participant(&fixture.db, &fixture.store, EVENT, "missing", T4).unwrap_err();
    assert!(matches!(error, PrivacyError::ParticipantMissing(_)));
}

// scenario: A participant deletes their data
#[test]
fn deletion_replaces_direct_identifiers_and_keeps_a_hash_audit() {
    let fixture = Fixture::new(3);
    fixture.submit_all(0, T4);
    let round_one = fixture.open(1, T7);
    for (_, assignment_id, _) in &round_one {
        expire_offer(&fixture.db, EVENT, assignment_id, T7 + 172_801).unwrap();
    }
    // An expired turn is not a resolution: the host passes each track
    // unchanged before the reveal (MSW-213).
    for turn in unresolved_turns(&fixture.db, EVENT, 1).unwrap() {
        pass_fill_in_unchanged(
            &fixture.db,
            EVENT,
            &turn.track_code,
            turn.round,
            T7 + 172_802,
        )
        .unwrap();
    }
    reveal(&fixture.db, EVENT, T8).unwrap();

    let report = delete_participant(&fixture.db, EVENT, &user(0), T8 + 10).unwrap();
    assert!(report.tombstone_id.starts_with("deleted-"));
    assert_eq!(report.seeded_tracks, 1);
    assert_eq!(report.assignments_kept, 2);
    assert_eq!(report.seen_pairs, 1);
    assert_eq!(report.files_kept, 2);
    // Older backups still hold the participant until retention or a purge.
    assert!(report.backups_still_hold_data);

    assert!(
        ParticipantRepo::get(fixture.db.conn(), EVENT, &user(0))
            .unwrap()
            .is_none()
    );
    let tombstone = ParticipantRepo::get(fixture.db.conn(), EVENT, &report.tombstone_id)
        .unwrap()
        .unwrap();
    assert_eq!(tombstone.display_name, "Removed participant");
    assert_eq!(tombstone.timezone, "UTC");

    for (sql, value) in [
        (
            "SELECT COUNT(*) FROM participants WHERE user_id = ?1",
            user(0).as_str(),
        ),
        (
            "SELECT COUNT(*) FROM tracks WHERE owner_id = ?1",
            user(0).as_str(),
        ),
        (
            "SELECT COUNT(*) FROM assignments WHERE participant_id = ?1",
            user(0).as_str(),
        ),
        (
            "SELECT COUNT(*) FROM seen_pairs WHERE participant_id = ?1",
            user(0).as_str(),
        ),
        (
            "SELECT COUNT(*) FROM files WHERE holder_id = ?1",
            user(0).as_str(),
        ),
        (
            "SELECT COUNT(*) FROM plan_assignments WHERE participant_id = ?1",
            user(0).as_str(),
        ),
    ] {
        assert_eq!(count(&fixture.db, sql, value), 0, "{sql}");
    }

    assert_eq!(
        TrackRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .iter()
            .filter(|track| track.owner_id == report.tombstone_id)
            .count(),
        1
    );
    assert_eq!(
        FileRepo::list_for_holder(fixture.db.conn(), EVENT, &report.tombstone_id)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        SeenRepo::list_for_participant(fixture.db.conn(), EVENT, &report.tombstone_id)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        AuditRepo::last_hash(fixture.db.conn(), EVENT).unwrap(),
        Some(report.audit_hash.clone())
    );
    let subject: String = fixture
        .db
        .conn()
        .query_row(
            "SELECT subject FROM audit_log WHERE event_id = ?1 ORDER BY id DESC LIMIT 1",
            [EVENT],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(subject, report.tombstone_id);
    let detail: String = fixture
        .db
        .conn()
        .query_row(
            "SELECT detail_json FROM audit_log WHERE event_id = ?1 ORDER BY id DESC LIMIT 1",
            [EVENT],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!detail.contains(&user(0)));
}

#[test]
fn the_audit_chain_links_entries() {
    let fixture = Fixture::new(2);
    let first = AuditRepo::insert(
        fixture.db.conn(),
        EVENT,
        T0,
        "host",
        "test.first",
        None,
        "{\"n\":1}",
    )
    .unwrap();
    let second = AuditRepo::insert(
        fixture.db.conn(),
        EVENT,
        T0 + 1,
        "host",
        "test.second",
        None,
        "{\"n\":2}",
    )
    .unwrap();
    assert_ne!(first, second);
    let previous: Option<String> = fixture
        .db
        .conn()
        .query_row(
            "SELECT prev_hash FROM audit_log WHERE event_id = ?1 ORDER BY id DESC LIMIT 1",
            [EVENT],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(previous, Some(first));
    assert_eq!(
        AuditRepo::last_hash(fixture.db.conn(), EVENT).unwrap(),
        Some(second)
    );
}

#[test]
fn deletion_is_refused_while_an_assignment_is_active() {
    let fixture = Fixture::new(3);
    let round = fixture.open(0, T4);
    let target = &round[0].0;
    let before = AuditRepo::last_hash(fixture.db.conn(), EVENT).unwrap();
    let error = delete_participant(&fixture.db, EVENT, target, T5).unwrap_err();
    assert!(matches!(error, PrivacyError::ActiveAssignment));
    assert!(
        ParticipantRepo::get(fixture.db.conn(), EVENT, target)
            .unwrap()
            .is_some()
    );
    assert_eq!(
        AuditRepo::last_hash(fixture.db.conn(), EVENT).unwrap(),
        before
    );
}

#[test]
fn deletion_removes_future_plan_rows_but_keeps_past_credits() {
    let fixture = Fixture::new(3);
    fixture.submit_all(0, T4);
    let report = delete_participant(&fixture.db, EVENT, &user(0), T6).unwrap();
    assert_eq!(report.plan_assignments_removed, 1);
    assert_eq!(report.assignments_kept, 1);

    let plan = PlanRepo::latest(fixture.db.conn(), EVENT).unwrap().unwrap();
    let rows = PlanRepo::list_assignments(fixture.db.conn(), EVENT, plan.version).unwrap();
    assert_eq!(rows.len(), 5, "six plan rows minus one future row");
    assert!(rows.iter().all(|row| row.participant_id != user(0)));
    assert_eq!(
        AssignmentRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .iter()
            .filter(|assignment| assignment.participant_id == report.tombstone_id)
            .count(),
        1
    );
}

#[test]
fn deletion_removes_delivery_state_and_inbound_cursors() {
    let fixture = Fixture::new(3);
    fixture.submit_all(0, T4);
    let target = user(0);
    DeliveryRepo::enqueue(
        fixture.db.conn(),
        "delivery-1",
        EVENT,
        Some(&target),
        "dm",
        b"payload",
        T5,
    )
    .unwrap();
    DmCursorRepo::upsert(fixture.db.conn(), &target, "dm", Some("m-1"), T5).unwrap();
    ProcessedAttachmentRepo::mark(fixture.db.conn(), &target, "m-1", "a-1", T5).unwrap();

    delete_participant(&fixture.db, EVENT, &target, T6).unwrap();

    assert!(
        DeliveryRepo::get(fixture.db.conn(), "delivery-1")
            .unwrap()
            .is_none()
    );
    assert!(
        DmCursorRepo::get(fixture.db.conn(), &target)
            .unwrap()
            .is_none()
    );
    assert!(
        !ProcessedAttachmentRepo::is_processed(fixture.db.conn(), &target, "m-1", "a-1").unwrap()
    );
}

#[test]
fn deletion_removes_both_pending_and_answered_restore_requests() {
    let fixture = Fixture::new(2);
    RestoreRepo::insert(fixture.db.conn(), EVENT, &user(0), T4).unwrap();
    assert!(RestoreRepo::answer(fixture.db.conn(), EVENT, &user(0), "declined", T5).unwrap());
    RestoreRepo::insert(fixture.db.conn(), EVENT, &user(0), T6).unwrap();
    assert_eq!(
        count(
            &fixture.db,
            "SELECT COUNT(*) FROM restore_requests WHERE user_id = ?1",
            &user(0)
        ),
        2
    );

    delete_participant(&fixture.db, EVENT, &user(0), T7).unwrap();
    assert_eq!(
        count(
            &fixture.db,
            "SELECT COUNT(*) FROM restore_requests WHERE user_id = ?1",
            &user(0)
        ),
        0
    );
}

// D-127: the private fallback thread and its hint are participant data.
#[test]
fn deletion_removes_the_private_fallback_thread() {
    let fixture = Fixture::new(2);
    FallbackThreadRepo::insert(fixture.db.conn(), EVENT, &user(0), "thread-7", T4).unwrap();
    MetaRepo::set(fixture.db.conn(), "thread_hint:thread-7", "1").unwrap();

    delete_participant(&fixture.db, EVENT, &user(0), T7).unwrap();

    assert_eq!(
        FallbackThreadRepo::participant_for_thread(fixture.db.conn(), "thread-7").unwrap(),
        None
    );
    assert_eq!(
        MetaRepo::get(fixture.db.conn(), "thread_hint:thread-7").unwrap(),
        None
    );
}

#[test]
fn deletion_on_a_pre_013_database_accepts_a_pre_claim_skip_and_a_later_submit() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("legacy.db");
    {
        let connection = Connection::open(&path).unwrap();
        for (index, sql) in migrations::MIGRATIONS.iter().take(12).enumerate() {
            connection.execute_batch(sql).unwrap();
            connection
                .pragma_update(None, "user_version", index as i64 + 1)
                .unwrap();
        }
        connection
            .execute_batch(&format!(
                "INSERT INTO events (id, name, state, seed, settings_json, created_at, updated_at)
                   VALUES ('{EVENT}', 'Legacy', 'reveal', 42, '{{}}', 1, 1);
                 INSERT INTO participants (event_id, user_id, display_name, role, membership,
                   readiness, timezone, created_at, updated_at)
                   VALUES ('{EVENT}', 'alice', 'Alice', 'participant', 'active', 'ready', 'UTC', 1, 1),
                          ('{EVENT}', 'bob', 'Bob', 'participant', 'active', 'ready', 'UTC', 1, 1);
                 INSERT INTO tracks (event_id, code, owner_id, state, created_at)
                   VALUES ('{EVENT}', 'T01', 'alice', 'final', 1);
                 INSERT INTO assignments (id, event_id, track_code, participant_id, round,
                   status, offered_at, submitted_at, created_at, updated_at)
                   VALUES ('a-old', '{EVENT}', 'T01', 'bob', 0, 'skipped_before_claim', 1, NULL, 1, 2),
                          ('a-new', '{EVENT}', 'T01', 'bob', 0, 'submitted', 2, 3, 2, 3);
                 INSERT INTO seen_pairs (event_id, track_code, participant_id, reason,
                   first_seen_at, assignment_id)
                   VALUES ('{EVENT}', 'T01', 'bob', 'claim', 3, 'a-new');"
            ))
            .unwrap();
    }

    let db = Db::open(&path).unwrap();
    let report = delete_participant(&db, EVENT, "bob", T4)
        .expect("legal pre-013 history must not block deletion");
    assert!(report.tombstone_id.starts_with("deleted-"));
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM assignments WHERE participant_id = ?1",
            "bob"
        ),
        0
    );
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM seen_pairs WHERE participant_id = ?1",
            "bob"
        ),
        0
    );
}
