use swap_core::{AssignmentStatus, EventState, Membership, Readiness, Role, TrackState};
use swap_db::{
    AssignmentRecord, AssignmentRepo, Connection, Db, DbError, EventRecord, EventRepo,
    FallbackThreadRepo, FileRecord, FileRepo, MetaRepo, ParticipantRecord, ParticipantRepo,
    QuarantineRepo, RestoreRepo, SeenRepo, TrackRecord, TrackRepo, migrations,
};

fn event() -> EventRecord {
    EventRecord {
        id: "evt-1".to_string(),
        name: "Test Swap".to_string(),
        state: EventState::Draft,
        seed: 42,
        settings_json: "{}".to_string(),
        created_at: 1_000,
        updated_at: 1_000,
    }
}

fn participant(
    event_id: &str,
    user_id: &str,
    role: Role,
    membership: Membership,
    readiness: Readiness,
) -> ParticipantRecord {
    ParticipantRecord {
        event_id: event_id.to_string(),
        user_id: user_id.to_string(),
        display_name: user_id.to_string(),
        role,
        membership,
        readiness,
        timezone: "Europe/Stockholm".to_string(),
        max_handoffs: 3,
        created_at: 1_000,
        updated_at: 1_000,
    }
}

fn track(event_id: &str, code: &str, owner_id: &str) -> TrackRecord {
    TrackRecord {
        event_id: event_id.to_string(),
        code: code.to_string(),
        owner_id: owner_id.to_string(),
        state: TrackState::AwaitingHandoff,
        created_at: 1_000,
    }
}

fn assignment(
    id: &str,
    event_id: &str,
    track_code: &str,
    participant_id: &str,
    status: AssignmentStatus,
) -> AssignmentRecord {
    AssignmentRecord {
        id: id.to_string(),
        event_id: event_id.to_string(),
        track_code: track_code.to_string(),
        participant_id: participant_id.to_string(),
        round: 1,
        status,
        offered_at: 1_000,
        claimed_at: None,
        due_at: None,
        submitted_at: None,
        created_at: 1_000,
        updated_at: 1_000,
        extension_secs: 0,
        claim_deadline_at: None,
        late_by_host: false,
    }
}

fn seed_event(db: &Db) {
    EventRepo::insert(db.conn(), &event()).unwrap();
    ParticipantRepo::upsert(
        db.conn(),
        &participant(
            "evt-1",
            "alice",
            Role::Participant,
            Membership::Active,
            Readiness::Ready,
        ),
    )
    .unwrap();
    TrackRepo::insert(db.conn(), &track("evt-1", "T01", "alice")).unwrap();
}

#[test]
fn migrations_apply_and_enable_foreign_keys() {
    let db = Db::open_in_memory().unwrap();
    assert_eq!(db.schema_version().unwrap(), migrations::LATEST_VERSION);
    let foreign_keys: i64 = db
        .conn()
        .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
        .unwrap();
    assert_eq!(foreign_keys, 1);
}

#[test]
fn migration_seven_upgrades_a_version_six_database() {
    let mut connection = Connection::open_in_memory().unwrap();
    for (index, sql) in migrations::MIGRATIONS.iter().take(6).enumerate() {
        connection.execute_batch(sql).unwrap();
        connection
            .pragma_update(None, "user_version", index as i64 + 1)
            .unwrap();
    }
    connection
        .execute(
            "INSERT INTO events (id, name, state, seed, settings_json, created_at, updated_at)
             VALUES ('evt-1', 'Old Swap', 'draft', 42, '{}', 1, 1)",
            [],
        )
        .unwrap();

    migrations::migrate(&mut connection).unwrap();

    let version: i64 = connection
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(version, migrations::LATEST_VERSION);
    let name: String = connection
        .query_row("SELECT name FROM events WHERE id = 'evt-1'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(name, "Old Swap");
    for table in [
        "assignment_deadlines",
        "host_decisions",
        "track_titles",
        "track_comments",
    ] {
        let count: i64 = connection
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 1, "{table} is missing");
    }
}

#[test]
fn migrations_are_idempotent() {
    let mut db = Db::open_in_memory().unwrap();
    migrations::migrate(db.conn_mut()).unwrap();
    assert_eq!(db.schema_version().unwrap(), migrations::LATEST_VERSION);
}

#[test]
fn an_event_round_trips() {
    let db = Db::open_in_memory().unwrap();
    EventRepo::insert(db.conn(), &event()).unwrap();
    let loaded = EventRepo::get(db.conn(), "evt-1").unwrap().unwrap();
    assert_eq!(loaded, event());
    assert!(EventRepo::set_state(db.conn(), "evt-1", EventState::Signup, 2_000).unwrap());
    let loaded = EventRepo::get(db.conn(), "evt-1").unwrap().unwrap();
    assert_eq!(loaded.state, EventState::Signup);
    assert_eq!(loaded.updated_at, 2_000);
}

#[test]
fn a_participant_can_be_upserted() {
    let db = Db::open_in_memory().unwrap();
    seed_event(&db);
    let mut alice = ParticipantRepo::get(db.conn(), "evt-1", "alice")
        .unwrap()
        .unwrap();
    assert_eq!(alice.readiness, Readiness::Ready);
    alice.readiness = Readiness::Paused;
    alice.updated_at = 2_000;
    ParticipantRepo::upsert(db.conn(), &alice).unwrap();
    let alice = ParticipantRepo::get(db.conn(), "evt-1", "alice")
        .unwrap()
        .unwrap();
    assert_eq!(alice.readiness, Readiness::Paused);
    assert_eq!(
        ParticipantRepo::list_for_event(db.conn(), "evt-1")
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_seen_pair_retry_for_the_same_assignment_is_idempotent() {
    let db = Db::open_in_memory().unwrap();
    seed_event(&db);
    assert!(SeenRepo::record(db.conn(), "evt-1", "T01", "bob", "a1", "claim", 1_000).unwrap());
    assert!(!SeenRepo::record(db.conn(), "evt-1", "T01", "bob", "a1", "submit", 1_001).unwrap());
    assert!(SeenRepo::has(db.conn(), "evt-1", "T01", "bob").unwrap());
    let pairs = SeenRepo::list_for_event(db.conn(), "evt-1").unwrap();
    assert_eq!(pairs.len(), 1);
    assert_eq!(pairs[0].reason, "claim");
}

#[test]
fn a_seen_pair_from_a_second_assignment_fails_loudly() {
    let db = Db::open_in_memory().unwrap();
    seed_event(&db);
    SeenRepo::record(db.conn(), "evt-1", "T01", "bob", "a1", "claim", 1_000).unwrap();
    let repeat = SeenRepo::record(db.conn(), "evt-1", "T01", "bob", "a2", "claim", 1_001);
    assert!(
        matches!(&repeat, Err(DbError::SeenPairRepeat { track, participant })
            if track == "T01" && participant == "bob"),
        "got {repeat:?}"
    );
}

#[test]
fn raw_sql_cannot_insert_a_duplicate_seen_pair() {
    let db = Db::open_in_memory().unwrap();
    seed_event(&db);
    let insert = "INSERT INTO seen_pairs
        (event_id, track_code, participant_id, reason, first_seen_at, assignment_id)
        VALUES ('evt-1', 'T01', 'bob', 'claim', 1, ?1)";
    db.conn().execute(insert, ["a1"]).unwrap();
    assert!(db.conn().execute(insert, ["a2"]).is_err());
}

#[test]
fn raw_sql_cannot_assign_an_owner_their_own_track() {
    let db = Db::open_in_memory().unwrap();
    seed_event(&db);
    let own = db.conn().execute(
        "INSERT INTO assignments (id, event_id, track_code, participant_id, round, status,
            offered_at, created_at, updated_at)
         VALUES ('a1', 'evt-1', 'T01', 'alice', 0, 'submitted', 1, 1, 1)",
        [],
    );
    assert!(own.unwrap_err().to_string().contains("own track"));
    ParticipantRepo::upsert(
        db.conn(),
        &participant(
            "evt-1",
            "bob",
            Role::Participant,
            Membership::Active,
            Readiness::Ready,
        ),
    )
    .unwrap();
    AssignmentRepo::insert(
        db.conn(),
        &assignment("a2", "evt-1", "T01", "bob", AssignmentStatus::Offered),
    )
    .unwrap();
    let moved = db.conn().execute(
        "UPDATE assignments SET participant_id = 'alice' WHERE id = 'a2'",
        [],
    );
    assert!(moved.unwrap_err().to_string().contains("own track"));
}

#[test]
fn raw_sql_cannot_plan_an_owner_their_own_track() {
    let db = Db::open_in_memory().unwrap();
    seed_event(&db);
    db.conn()
        .execute(
            "INSERT INTO plan_versions (event_id, version, seed, rounds, settings_json,
                commitment, committed_at)
             VALUES ('evt-1', 1, 1, 1, '{}', 'c', 1)",
            [],
        )
        .unwrap();
    let own = db.conn().execute(
        "INSERT INTO plan_assignments (event_id, plan_version, round, track_code, participant_id)
         VALUES ('evt-1', 1, 0, 'T01', 'alice')",
        [],
    );
    assert!(own.unwrap_err().to_string().contains("own track"));
}

#[test]
fn raw_sql_cannot_create_a_second_active_holder() {
    let db = Db::open_in_memory().unwrap();
    seed_event(&db);
    for user in ["bob", "carol"] {
        ParticipantRepo::upsert(
            db.conn(),
            &participant(
                "evt-1",
                user,
                Role::Participant,
                Membership::Active,
                Readiness::Ready,
            ),
        )
        .unwrap();
    }
    TrackRepo::insert(db.conn(), &track("evt-1", "T02", "carol")).unwrap();
    let insert = "INSERT INTO assignments (id, event_id, track_code, participant_id, round,
            status, offered_at, created_at, updated_at)
         VALUES (?1, 'evt-1', ?2, ?3, 0, ?4, 1, 1, 1)";
    for status in ["offered", "claimed", "overdue"] {
        db.conn().execute("DELETE FROM assignments", []).unwrap();
        db.conn()
            .execute(insert, ["a1", "T01", "bob", status])
            .unwrap();
        assert!(
            db.conn()
                .execute(insert, ["a2", "T01", "carol", "offered"])
                .is_err(),
            "a second active holder of one track was accepted ({status})"
        );
        assert!(
            db.conn()
                .execute(insert, ["a3", "T02", "bob", "claimed"])
                .is_err(),
            "a second active track for one person was accepted ({status})"
        );
    }
    db.conn().execute("DELETE FROM assignments", []).unwrap();
    for (index, status) in ["submitted", "expired", "skipped_before_claim"]
        .iter()
        .enumerate()
    {
        db.conn()
            .execute(insert, [&format!("done-{index}"), "T01", "bob", status])
            .unwrap();
    }
    db.conn()
        .execute(insert, ["a4", "T01", "bob", "offered"])
        .unwrap();
}

#[test]
fn only_one_active_assignment_per_track_and_person() {
    let db = Db::open_in_memory().unwrap();
    seed_event(&db);
    ParticipantRepo::upsert(
        db.conn(),
        &participant(
            "evt-1",
            "bob",
            Role::FillIn,
            Membership::Active,
            Readiness::Ready,
        ),
    )
    .unwrap();
    TrackRepo::insert(db.conn(), &track("evt-1", "T02", "bob")).unwrap();
    TrackRepo::insert(db.conn(), &track("evt-1", "T03", "carol")).unwrap();

    AssignmentRepo::insert(
        db.conn(),
        &assignment("a1", "evt-1", "T03", "alice", AssignmentStatus::Offered),
    )
    .unwrap();
    assert!(
        AssignmentRepo::insert(
            db.conn(),
            &assignment("a2", "evt-1", "T03", "bob", AssignmentStatus::Offered),
        )
        .is_err()
    );
    assert!(
        AssignmentRepo::insert(
            db.conn(),
            &assignment("a3", "evt-1", "T02", "alice", AssignmentStatus::Offered),
        )
        .is_err()
    );

    assert!(
        AssignmentRepo::update_status(db.conn(), "a1", AssignmentStatus::SkippedBeforeClaim, 2_000)
            .unwrap()
    );
    AssignmentRepo::insert(
        db.conn(),
        &assignment("a4", "evt-1", "T03", "alice", AssignmentStatus::Claimed),
    )
    .unwrap();
}

#[test]
fn foreign_keys_are_enforced() {
    let db = Db::open_in_memory().unwrap();
    assert!(TrackRepo::insert(db.conn(), &track("missing", "T01", "alice")).is_err());
}

#[test]
fn files_round_trip() {
    let db = Db::open_in_memory().unwrap();
    seed_event(&db);
    let file = FileRecord {
        id: "f1".to_string(),
        event_id: "evt-1".to_string(),
        track_code: "T01".to_string(),
        version: 1,
        holder_id: "alice".to_string(),
        sha256: "abc123".to_string(),
        size: 1_024,
        extension: "it".to_string(),
        storage_path: "Round1/R1.T01.alice.it".to_string(),
        original_sha256: Some("def456".to_string()),
        original_storage_path: Some("vault/def456".to_string()),
        audio_verified: true,
        scrub_summary_json: "{\"song_name\":true}".to_string(),
        created_at: 1_000,
        source: "participant".to_string(),
        basis_version: None,
        extra_material: false,
    };
    FileRepo::insert(db.conn(), &file).unwrap();
    let files = FileRepo::list_for_track(db.conn(), "evt-1", "T01").unwrap();
    assert_eq!(files, vec![file]);
}

#[test]
fn a_quarantined_version_leaves_the_live_chain_and_keeps_its_number() {
    let db = Db::open_in_memory().unwrap();
    seed_event(&db);
    let file = |version: u32, sha: &str| FileRecord {
        id: format!("evt-1:T01:{version}"),
        event_id: "evt-1".to_string(),
        track_code: "T01".to_string(),
        version,
        holder_id: "alice".to_string(),
        sha256: sha.to_string(),
        size: 1_024,
        extension: "it".to_string(),
        storage_path: format!("vault/{sha}"),
        original_sha256: None,
        original_storage_path: None,
        audio_verified: true,
        scrub_summary_json: "{}".to_string(),
        created_at: 1_000,
        source: "participant".to_string(),
        basis_version: None,
        extra_material: false,
    };
    FileRepo::insert(db.conn(), &file(1, "aaa")).unwrap();
    FileRepo::insert(db.conn(), &file(2, "bbb")).unwrap();

    assert!(QuarantineRepo::quarantine(db.conn(), "evt-1", "T01", 2, "policy", 2_000).unwrap());
    assert!(
        !QuarantineRepo::quarantine(db.conn(), "evt-1", "T01", 2, "other", 2_100).unwrap(),
        "a second quarantine keeps the first row"
    );
    let live = FileRepo::list_live_for_track(db.conn(), "evt-1", "T01").unwrap();
    assert_eq!(live.len(), 1);
    assert_eq!(live[0].version, 1);
    assert_eq!(
        FileRepo::list_for_track(db.conn(), "evt-1", "T01")
            .unwrap()
            .len(),
        2,
        "the bytes stay"
    );
    assert_eq!(
        FileRepo::next_version(db.conn(), "evt-1", "T01").unwrap(),
        3,
        "a new upload never takes the quarantined number"
    );

    assert!(QuarantineRepo::release(db.conn(), "evt-1", "T01", 2, 3_000).unwrap());
    assert!(!QuarantineRepo::release(db.conn(), "evt-1", "T01", 2, 3_100).unwrap());
    assert_eq!(
        FileRepo::list_live_for_track(db.conn(), "evt-1", "T01")
            .unwrap()
            .len(),
        2
    );
    let row = QuarantineRepo::get(db.conn(), "evt-1", "T01", 2)
        .unwrap()
        .unwrap();
    assert_eq!(row.reason, "policy");
    assert_eq!(row.released_at, Some(3_000));
}

#[test]
fn a_file_database_survives_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("swap.db");
    {
        let db = Db::open(&path).unwrap();
        EventRepo::insert(db.conn(), &event()).unwrap();
    }
    let db = Db::open(&path).unwrap();
    let loaded = EventRepo::get(db.conn(), "evt-1").unwrap().unwrap();
    assert_eq!(loaded, event());
}

#[test]
fn migration_eleven_links_existing_seen_pairs_to_their_claim() {
    let mut connection = Connection::open_in_memory().unwrap();
    for (index, sql) in migrations::MIGRATIONS.iter().take(10).enumerate() {
        connection.execute_batch(sql).unwrap();
        connection
            .pragma_update(None, "user_version", index as i64 + 1)
            .unwrap();
    }
    connection
        .execute_batch(
            "INSERT INTO events (id, name, state, seed, settings_json, created_at, updated_at)
               VALUES ('evt-1', 'Old Swap', 'active', 42, '{}', 1, 1);
             INSERT INTO participants (event_id, user_id, display_name, role, membership,
               readiness, timezone, created_at, updated_at)
               VALUES ('evt-1', 'bob', 'Bob', 'participant', 'active', 'ready', 'UTC', 1, 1);
             INSERT INTO tracks (event_id, code, owner_id, state, created_at)
               VALUES ('evt-1', 'T01', 'alice', 'submitted', 1);
             INSERT INTO assignments (id, event_id, track_code, participant_id, round, status,
               offered_at, claimed_at, created_at, updated_at)
               VALUES ('a-old', 'evt-1', 'T01', 'bob', 0, 'submitted', 1, 2, 1, 3);
             INSERT INTO seen_pairs (event_id, track_code, participant_id, reason, first_seen_at)
               VALUES ('evt-1', 'T01', 'bob', 'claim', 2);",
        )
        .unwrap();

    migrations::migrate(&mut connection).unwrap();

    assert!(!SeenRepo::record(&connection, "evt-1", "T01", "bob", "a-old", "submit", 4).unwrap());
    assert!(SeenRepo::record(&connection, "evt-1", "T01", "bob", "a-new", "claim", 5).is_err());
}

#[test]
fn the_latest_schema_keeps_a_separate_claim_deadline() {
    let db = Db::open_in_memory().unwrap();
    seed_event(&db);
    ParticipantRepo::upsert(
        db.conn(),
        &participant(
            "evt-1",
            "bob",
            Role::Participant,
            Membership::Active,
            Readiness::Ready,
        ),
    )
    .unwrap();
    let mut row = assignment("a1", "evt-1", "T01", "bob", AssignmentStatus::Offered);
    row.claim_deadline_at = Some(1_100);
    AssignmentRepo::insert(db.conn(), &row).unwrap();
    let loaded = AssignmentRepo::get(db.conn(), "a1").unwrap().unwrap();
    assert_eq!(loaded.claim_deadline_at, Some(1_100));
    assert_eq!(loaded.due_at, None);
}

#[test]
fn a_restore_can_be_asked_again_in_the_same_second() {
    let db = Db::open_in_memory().unwrap();
    seed_event(&db);
    RestoreRepo::insert(db.conn(), "evt-1", "alice", 1_000).unwrap();
    assert!(RestoreRepo::answer(db.conn(), "evt-1", "alice", "declined", 1_001).unwrap());
    RestoreRepo::insert(db.conn(), "evt-1", "alice", 1_000).unwrap();
    assert!(
        RestoreRepo::pending(db.conn(), "evt-1", "alice")
            .unwrap()
            .is_some()
    );
}

#[test]
fn expiry_state_and_expired_pairs_round_trip() {
    let db = Db::open_in_memory().unwrap();
    seed_event(&db);
    let state = swap_db::ExpiryStateRecord {
        event_id: "evt-1".to_string(),
        participant_id: "alice".to_string(),
        expiries: 2,
        updated_at: 8_000,
    };
    swap_db::ExpiryStateRepo::upsert(db.conn(), &state).unwrap();
    assert_eq!(
        swap_db::ExpiryStateRepo::get(db.conn(), "evt-1", "alice")
            .unwrap()
            .unwrap(),
        state
    );
    assert_eq!(
        swap_db::ExpiryStateRepo::list_for_event(db.conn(), "evt-1")
            .unwrap()
            .len(),
        1
    );

    let pair = swap_db::ExpiredPairRecord {
        event_id: "evt-1".to_string(),
        track_code: "T01".to_string(),
        participant_id: "alice".to_string(),
        expiries: 1,
        last_expired_at: 7_000,
        last_assignment_id: Some("a-1".to_string()),
    };
    swap_db::ExpiredPairRepo::record(db.conn(), &pair).unwrap();
    swap_db::ExpiredPairRepo::record(db.conn(), &pair).unwrap();
    let stored = swap_db::ExpiredPairRepo::get(db.conn(), "evt-1", "T01", "alice")
        .unwrap()
        .unwrap();
    assert_eq!(stored.expiries, 2);
    assert_eq!(
        swap_db::ExpiredPairRepo::list_for_participant(db.conn(), "evt-1", "alice")
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_claim_reminder_is_marked_once_per_offer() {
    let db = Db::open_in_memory().unwrap();
    seed_event(&db);
    TrackRepo::insert(db.conn(), &track("evt-1", "T02", "bob")).unwrap();
    AssignmentRepo::insert(
        db.conn(),
        &assignment("a-1", "evt-1", "T02", "alice", AssignmentStatus::Offered),
    )
    .unwrap();
    assert!(!AssignmentRepo::claim_reminder_sent(db.conn(), "a-1").unwrap());
    assert!(AssignmentRepo::mark_claim_reminder(db.conn(), "a-1", 5_000).unwrap());
    assert!(!AssignmentRepo::mark_claim_reminder(db.conn(), "a-1", 5_001).unwrap());
    assert!(AssignmentRepo::claim_reminder_sent(db.conn(), "a-1").unwrap());
}

// D-123: a participant's late file is marked late for the host, and the Step
// in opt-in is stored per participant. A later upsert keeps both.
#[test]
fn a_late_turn_and_the_step_in_opt_in_round_trip() {
    let db = Db::open_in_memory().unwrap();
    seed_event(&db);
    TrackRepo::insert(db.conn(), &track("evt-1", "T02", "bob")).unwrap();
    AssignmentRepo::insert(
        db.conn(),
        &assignment("a-1", "evt-1", "T02", "alice", AssignmentStatus::Claimed),
    )
    .unwrap();
    assert!(
        AssignmentRepo::late_ids(db.conn(), "evt-1")
            .unwrap()
            .is_empty()
    );
    AssignmentRepo::mark_late(db.conn(), "a-1").unwrap();
    assert_eq!(
        AssignmentRepo::late_ids(db.conn(), "evt-1").unwrap(),
        vec!["a-1".to_string()]
    );

    assert!(!ParticipantRepo::step_in(db.conn(), "evt-1", "alice").unwrap());
    assert!(ParticipantRepo::set_step_in(db.conn(), "evt-1", "alice", true).unwrap());
    let alice = ParticipantRepo::get(db.conn(), "evt-1", "alice")
        .unwrap()
        .unwrap();
    ParticipantRepo::upsert(db.conn(), &alice).unwrap();
    assert!(ParticipantRepo::step_in(db.conn(), "evt-1", "alice").unwrap());
    assert!(ParticipantRepo::set_step_in(db.conn(), "evt-1", "alice", false).unwrap());
    assert!(!ParticipantRepo::step_in(db.conn(), "evt-1", "alice").unwrap());
    assert!(!ParticipantRepo::set_step_in(db.conn(), "evt-1", "nobody", true).unwrap());
}

// scenario: An old event keeps its expiry protection
#[test]
fn migration_fourteen_backfills_expired_pairs_and_strikes() {
    let mut connection = Connection::open_in_memory().unwrap();
    for (index, sql) in migrations::MIGRATIONS.iter().take(14).enumerate() {
        connection.execute_batch(sql).unwrap();
        connection
            .pragma_update(None, "user_version", index as i64 + 1)
            .unwrap();
    }
    connection
        .execute_batch(
            "INSERT INTO events (id, name, state, seed, settings_json, created_at, updated_at)
             VALUES ('evt-1', 'Old Queue', 'active', 42, '{\"mode\":\"async\"}', 1, 1);
             INSERT INTO participants
                (event_id, user_id, display_name, role, membership, readiness, timezone,
                 max_handoffs, created_at, updated_at)
             VALUES
                ('evt-1', 'alice', 'Alice', 'participant', 'active', 'ready',
                 'Europe/Stockholm', 20, 1, 1),
                ('evt-1', 'bob', 'Bob', 'participant', 'active', 'ready',
                 'Europe/Stockholm', 20, 1, 1);
             INSERT INTO tracks (event_id, code, owner_id, state, created_at)
             VALUES ('evt-1', 'T02', 'bob', 'pool', 1);
             INSERT INTO assignments
                (id, event_id, track_code, participant_id, round, status, offered_at,
                 claimed_at, due_at, submitted_at, created_at, updated_at)
             VALUES
                ('a-1', 'evt-1', 'T02', 'alice', 0, 'expired', 100, NULL, 5000, NULL, 100, 100),
                ('a-2', 'evt-1', 'T02', 'alice', 1, 'expired', 6000, NULL, 9000, NULL, 6000, 6000);",
        )
        .unwrap();

    migrations::migrate(&mut connection).unwrap();

    let pair = swap_db::ExpiredPairRepo::get(&connection, "evt-1", "T02", "alice")
        .unwrap()
        .unwrap();
    assert_eq!(pair.expiries, 2);
    assert_eq!(pair.last_expired_at, 9_000);
    let state = swap_db::ExpiryStateRepo::get(&connection, "evt-1", "alice")
        .unwrap()
        .unwrap();
    assert_eq!(state.expiries, 2);
    let readiness: String = connection
        .query_row(
            "SELECT readiness FROM participants WHERE event_id = 'evt-1' AND user_id = 'alice'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(readiness, "paused");
}

// scenario: An old classic event records no expiry state
#[test]
fn migration_fourteen_does_not_pause_a_classic_participant() {
    let mut connection = Connection::open_in_memory().unwrap();
    for (index, sql) in migrations::MIGRATIONS.iter().take(14).enumerate() {
        connection.execute_batch(sql).unwrap();
        connection
            .pragma_update(None, "user_version", index as i64 + 1)
            .unwrap();
    }
    connection
        .execute_batch(
            "INSERT INTO events (id, name, state, seed, settings_json, created_at, updated_at)
             VALUES ('evt-1', 'Old Classic', 'active', 42, '{}', 1, 1);
             INSERT INTO participants
                (event_id, user_id, display_name, role, membership, readiness, timezone,
                 max_handoffs, created_at, updated_at)
             VALUES
                ('evt-1', 'alice', 'Alice', 'participant', 'active', 'ready',
                 'Europe/Stockholm', 20, 1, 1),
                ('evt-1', 'bob', 'Bob', 'participant', 'active', 'ready',
                 'Europe/Stockholm', 20, 1, 1);
             INSERT INTO tracks (event_id, code, owner_id, state, created_at)
             VALUES ('evt-1', 'T02', 'bob', 'pool', 1);
             INSERT INTO assignments
                (id, event_id, track_code, participant_id, round, status, offered_at,
                 claimed_at, due_at, submitted_at, created_at, updated_at)
             VALUES
                ('a-1', 'evt-1', 'T02', 'alice', 0, 'expired', 100, NULL, 5000, NULL, 100, 100),
                ('a-2', 'evt-1', 'T02', 'alice', 1, 'expired', 6000, NULL, 9000, NULL, 6000, 6000);",
        )
        .unwrap();

    migrations::migrate(&mut connection).unwrap();

    let pair = swap_db::ExpiredPairRepo::get(&connection, "evt-1", "T02", "alice")
        .unwrap()
        .unwrap();
    assert_eq!(pair.expiries, 2);
    assert!(
        swap_db::ExpiryStateRepo::get(&connection, "evt-1", "alice")
            .unwrap()
            .is_none(),
        "classic records the pair and never the expiry state"
    );
    let readiness: String = connection
        .query_row(
            "SELECT readiness FROM participants WHERE event_id = 'evt-1' AND user_id = 'alice'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(readiness, "ready");
}

#[test]
fn an_identity_replacement_drops_the_alt_account_link() {
    let db = Db::open_in_memory().unwrap();
    seed_event(&db);
    swap_db::LinkRepo::link(db.conn(), "evt-1", "alice", "alice-alt", 1_000).unwrap();
    assert_eq!(
        swap_db::LinkRepo::accounts(db.conn(), "evt-1", "alice").unwrap(),
        ["alice", "alice-alt"]
    );

    swap_db::PrivacyRepo::replace_identity(db.conn(), "evt-1", "alice", "tombstone").unwrap();

    assert!(
        swap_db::LinkRepo::list_for_event(db.conn(), "evt-1")
            .unwrap()
            .is_empty(),
        "the old account id does not stay behind"
    );
}

/// MSW-181: a database that stores the old text `pool` still opens, and the
/// migration rewrites the row to the new text.
#[test]
fn migration_twenty_five_renames_the_stored_pool_state() {
    let mut connection = Connection::open_in_memory().unwrap();
    for (index, sql) in migrations::MIGRATIONS.iter().take(24).enumerate() {
        connection.execute_batch(sql).unwrap();
        connection
            .pragma_update(None, "user_version", index as i64 + 1)
            .unwrap();
    }
    connection
        .execute_batch(
            "INSERT INTO events (id, name, state, seed, settings_json, created_at, updated_at)
             VALUES ('evt-1', 'Old Swap', 'active', 42, '{}', 1, 1);
             INSERT INTO tracks (event_id, code, owner_id, state, created_at)
             VALUES ('evt-1', 'T01', 'alice', 'pool', 1),
                    ('evt-1', 'T02', 'bob', 'seeded', 1);",
        )
        .unwrap();

    // The codec reads the old text before any migration runs.
    let old = TrackRepo::get(&connection, "evt-1", "T01")
        .unwrap()
        .expect("the old row");
    assert_eq!(old.state, TrackState::AwaitingHandoff);

    migrations::migrate(&mut connection).unwrap();

    assert_eq!(stored_state(&connection, "T01"), "awaiting_handoff");
    assert_eq!(stored_state(&connection, "T02"), "seeded");
}

#[test]
fn a_track_state_writes_the_new_text() {
    let db = Db::open_in_memory().unwrap();
    seed_event(&db);
    ParticipantRepo::upsert(
        db.conn(),
        &participant(
            "evt-1",
            "bob",
            Role::Participant,
            Membership::Active,
            Readiness::Ready,
        ),
    )
    .unwrap();
    TrackRepo::insert(db.conn(), &track("evt-1", "T02", "bob")).unwrap();
    assert_eq!(stored_state(db.conn(), "T02"), "awaiting_handoff");
}

fn stored_state(connection: &Connection, code: &str) -> String {
    connection
        .query_row(
            "SELECT state FROM tracks WHERE event_id = 'evt-1' AND code = ?1",
            [code],
            |row| row.get(0),
        )
        .unwrap()
}

// D-127: an upgraded database keeps the private thread that only the delivery
// row named.
#[test]
fn migration_thirty_one_backfills_a_delivery_thread() {
    let mut connection = Connection::open_in_memory().unwrap();
    for (index, sql) in migrations::MIGRATIONS.iter().take(31).enumerate() {
        connection.execute_batch(sql).unwrap();
        connection
            .pragma_update(None, "user_version", index as i64 + 1)
            .unwrap();
    }
    connection
        .execute_batch(
            "INSERT INTO events (id, name, state, seed, settings_json, created_at, updated_at)
               VALUES ('evt-1', 'Old Swap', 'active', 42, '{}', 1, 1);
             INSERT INTO deliveries (id, event_id, recipient_id, kind, payload, status,
               attempts, created_at, updated_at, fallback_thread_id)
               VALUES ('evt-1:dm', 'evt-1', 'alice', 'dm', x'00', 'sent', 0, 1, 5, 'thread-9');",
        )
        .unwrap();

    migrations::migrate(&mut connection).unwrap();

    assert_eq!(
        FallbackThreadRepo::participant_for_thread(&connection, "thread-9").unwrap(),
        Some(("evt-1".to_string(), "alice".to_string()))
    );
}

// D-127: the store is now the durable table; a restore check reads it.
#[test]
fn a_fallback_thread_is_known_from_the_durable_table() {
    let db = Db::open_in_memory().unwrap();
    seed_event(&db);
    FallbackThreadRepo::insert(db.conn(), "evt-1", "alice", "thread-9", 10).unwrap();

    let threads = swap_db::restore_recovery::known_threads(db.conn()).unwrap();

    assert_eq!(threads.len(), 1);
    assert_eq!(threads[0].thread_id, "thread-9");
    assert_eq!(threads[0].user_id, "alice");
}

// D-127: a deleted event leaves the restore state at once.
#[test]
fn forgetting_an_event_filters_the_restore_state() {
    let db = Db::open_in_memory().unwrap();
    seed_event(&db);
    // The other event stays, with its person and its fallback thread.
    EventRepo::insert(
        db.conn(),
        &EventRecord {
            id: "evt-2".to_string(),
            ..event()
        },
    )
    .unwrap();
    ParticipantRepo::upsert(
        db.conn(),
        &participant(
            "evt-2",
            "bob",
            Role::Participant,
            Membership::Active,
            Readiness::Ready,
        ),
    )
    .unwrap();
    let key = swap_db::restore_recovery::PENDING_KEY;
    MetaRepo::set(
        db.conn(),
        key,
        &serde_json::json!({
            "events": ["evt-1", "evt-2"],
            "backupAt": 1,
            "restoredAt": 2,
            "unread": ["alice", "bob"],
            "threads": [
                {"threadId": "thread-evt-1", "userId": "alice", "eventId": "evt-1"},
                {"threadId": "thread-evt-2", "userId": "bob", "eventId": "evt-2"}
            ],
            "loss": {
                "entries": [
                    {"eventId": "evt-1", "participantId": "alice"},
                    {"eventId": "evt-2", "participantId": "bob"}
                ],
                "tracks": [],
                "people": [
                    {"userId": "alice", "displayName": "Alice"},
                    {"userId": "bob", "displayName": "Bob"}
                ]
            },
            "baseline": [
                {"eventId": "evt-1", "trackCode": "T01", "version": 1, "sha256": "a"},
                {"eventId": "evt-2", "trackCode": "T02", "version": 1, "sha256": "b"}
            ]
        })
        .to_string(),
    )
    .unwrap();

    swap_db::restore_recovery::forget_event(db.conn(), "evt-1").unwrap();

    let value = MetaRepo::get(db.conn(), key).unwrap().unwrap();
    let state: serde_json::Value = serde_json::from_str(&value).unwrap();
    assert_eq!(state["events"], serde_json::json!(["evt-2"]));
    assert_eq!(state["unread"], serde_json::json!(["bob"]));
    assert_eq!(state["threads"].as_array().unwrap().len(), 1);
    assert_eq!(state["threads"][0]["threadId"], "thread-evt-2");
    assert!(!value.contains("alice"));
    assert!(value.contains("bob"));
    assert_eq!(state["baseline"].as_array().unwrap().len(), 1);
}
