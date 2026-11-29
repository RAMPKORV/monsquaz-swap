//! Guard: a database that a shipped version wrote must still open.
//!
//! `tests/fixtures/upgrade-0.2.0/` holds a real v0.2.0 database (schema 15)
//! and its blobs. This test fails when a forward-only migration cannot open
//! that data, or when the migration loses the event, the roster, the tracks,
//! the committed plan, or the audit trail.

use std::fs;
use std::path::{Path, PathBuf};

use swap_core::EventState;
use swap_db::backup::{self, BackupKind, BackupTarget, RESTORE_CONFIRMATION, Retention};
use swap_db::{
    AuditRepo, Db, EventRepo, MetaRepo, ParticipantRepo, PlanRepo, TrackRepo,
    migrations::LATEST_VERSION,
};

const FIXTURE: &str = "tests/fixtures/upgrade-0.2.0";
const EVENT: &str = "fixture-020";
const NOW: i64 = 1_800_000_000;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE)
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("create dir");
    for entry in fs::read_dir(from).expect("read fixture dir") {
        let entry = entry.expect("fixture entry");
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).expect("copy fixture file");
        }
    }
}

/// Copy the committed fixture into a temporary data directory. A test never
/// opens the committed file: the first open switches it to WAL.
fn data_dir(root: &Path) -> PathBuf {
    let data = root.join("data");
    copy_dir(&fixture(), &data);
    data
}

#[test]
fn a_shipped_0_2_0_database_opens_and_keeps_its_data() {
    let directory = tempfile::tempdir().unwrap();
    let data = data_dir(directory.path());
    // Guard the fixture itself: a regenerated fixture at head would make this
    // test pass without proving that shipped v0.2.0 data opens.
    let raw = swap_db::Connection::open(data.join("monsquaz.sqlite")).unwrap();
    let fixture_version: i64 = raw
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .unwrap();
    assert_eq!(fixture_version, 15, "the committed fixture must be v0.2.0");
    drop(raw);

    let db = Db::open(data.join("monsquaz.sqlite")).expect("a shipped v0.2.0 database must open");

    assert_eq!(
        db.schema_version().unwrap(),
        LATEST_VERSION,
        "the fixture must migrate to head"
    );

    // Migration 016 (the only migration after v0.2.0) adds this table.
    let holds: i64 = db
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'outage_holds'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(holds, 1, "head schema is not applied");

    let event = EventRepo::get(db.conn(), EVENT).unwrap().expect("event");
    assert_eq!(event.state, EventState::Active);
    assert_eq!(event.seed, 42);
    assert!(event.settings_json.contains("\"mode\":\"classic\""));
    assert_eq!(
        MetaRepo::get(db.conn(), "host.current_event")
            .unwrap()
            .as_deref(),
        Some(EVENT)
    );
    assert_eq!(
        ParticipantRepo::list_for_event(db.conn(), EVENT)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        TrackRepo::list_for_event(db.conn(), EVENT).unwrap().len(),
        2
    );
    let plan = PlanRepo::latest(db.conn(), EVENT).unwrap().expect("plan");
    assert_eq!(plan.version, 1);
    assert_eq!(
        PlanRepo::list_assignments(db.conn(), EVENT, plan.version)
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        AuditRepo::list_for_event(db.conn(), EVENT).unwrap().len(),
        2
    );
}

#[test]
fn a_v0_2_0_database_backs_up_and_restores() {
    let directory = tempfile::tempdir().unwrap();
    let data = data_dir(directory.path());
    let db = Db::open(data.join("monsquaz.sqlite")).unwrap();
    let root = backup::backup_root(&directory.path().join("usb"));
    let blobs = data.join("blobs");
    let target = BackupTarget {
        root: &root,
        blob_root: &blobs,
        app_version: "0.2.0-upgrade-test",
    };
    let outcome =
        backup::create_backup(&db, &target, BackupKind::Manual, NOW, Retention::default())
            .expect("a migrated v0.2.0 database must back up");
    assert_eq!(outcome.manifest.schema_version, LATEST_VERSION);
    assert!(!outcome.manifest.blobs.is_empty());

    let restored_dir = directory.path().join("restored");
    let restored_blobs = restored_dir.join("files");
    backup::restore_backup(
        &root,
        &outcome.id,
        RESTORE_CONFIRMATION,
        &restored_dir,
        "monsquaz.sqlite",
        &restored_blobs,
        NOW + 1,
    )
    .expect("the v0.2.0 backup must restore");

    let restored = Db::open(restored_dir.join("monsquaz.sqlite")).expect("restored database opens");
    assert_eq!(restored.schema_version().unwrap(), LATEST_VERSION);
    let event = EventRepo::get(restored.conn(), EVENT)
        .unwrap()
        .expect("event");
    assert_eq!(event.state, EventState::Active);
    assert_eq!(
        ParticipantRepo::list_for_event(restored.conn(), EVENT)
            .unwrap()
            .len(),
        2
    );
    // A restore marks the pending state and appends its own audit entry (D-090).
    assert!(
        AuditRepo::list_for_event(restored.conn(), EVENT)
            .unwrap()
            .len()
            >= 2
    );
}
