//! Upgrade test: a real v0.2.0 database migrates to head, runs an event step,
//! and survives a backup and a restore through the current code.

use std::fs;
use std::path::{Path, PathBuf};

use swap_core::AssignmentStatus;
use swap_db::backup::{self, BackupKind, BackupTarget, RESTORE_CONFIRMATION, Retention};
use swap_db::{AssignmentRepo, AuditRepo, Db, EventRepo, migrations::LATEST_VERSION};
use swap_engine::{PassthroughPreparer, SubmitRequest, claim, open_round, submit, tick_deadlines};
use swap_files::BlobStore;

const EVENT: &str = "fixture-020";
const T0: i64 = 1_800_000_000;

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../swap-db/tests/fixtures/upgrade-0.2.0")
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

fn notes(index: usize) -> Vec<u8> {
    let mut bytes = b"IMPM".to_vec();
    bytes.push(b'A' + index as u8);
    bytes.resize(64, b'A' + index as u8);
    bytes
}

// A chore: the verification command is `cargo test -p swap-engine --test
// upgrade_from_0_2_0`.
#[test]
fn a_v0_2_0_database_migrates_runs_an_event_and_restores() {
    let directory = tempfile::tempdir().unwrap();
    let data = directory.path().join("data");
    copy_dir(&fixture(), &data);
    let db_path = data.join("monsquaz.sqlite");
    let blobs = data.join("blobs");
    let store = BlobStore::new(&blobs);

    // 1. The shipped file opens and migrates.
    let db = Db::open(&db_path).expect("a shipped v0.2.0 database must open");
    assert_eq!(db.schema_version().unwrap(), LATEST_VERSION);
    assert_eq!(
        EventRepo::get(db.conn(), EVENT).unwrap().unwrap().state,
        swap_core::EventState::Active
    );

    // 2. An event step: open the first exchange round, claim, submit, tick.
    let round = open_round(&db, EVENT, 0, T0).expect("open a round on migrated data");
    let offers: Vec<_> = round
        .effects
        .iter()
        .filter_map(|effect| match effect {
            swap_engine::Effect::Offer {
                user_id,
                assignment_id,
                track_code,
                ..
            } => Some((user_id.clone(), assignment_id.clone(), track_code.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(offers.len(), 2);
    let (user_id, assignment_id, _track) = &offers[0];
    claim(&db, &store, EVENT, assignment_id, user_id, T0 + 10).expect("claim on migrated data");

    let outcome = submit(
        &db,
        &store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id,
            filename: "first.it",
            bytes: &notes(0),
        },
        T0 + 20,
    )
    .expect("submit on migrated data");
    assert_eq!(outcome.version, 2);

    let report = tick_deadlines(&db, T0 + 7 * 24 * 60 * 60).expect("tick on migrated data");
    assert!(
        report.overdue + report.reminders + report.decisions + report.expired_offers > 0,
        "a deadline tick on migrated data does nothing"
    );
    let assignments = AssignmentRepo::list_for_event(db.conn(), EVENT).unwrap();
    assert_eq!(assignments.len(), 2);
    assert!(
        assignments
            .iter()
            .any(|assignment| assignment.status == AssignmentStatus::Submitted)
    );
    assert!(AuditRepo::list_for_event(db.conn(), EVENT).unwrap().len() > 2);

    // 3. A backup and a restore of the migrated database through head code.
    let root = backup::backup_root(&directory.path().join("usb"));
    let target = BackupTarget {
        root: &root,
        blob_root: &blobs,
        app_version: "upgrade-test",
    };
    let backup = backup::create_backup(
        &db,
        &target,
        BackupKind::Manual,
        T0 + 100,
        Retention::default(),
    )
    .expect("backup a migrated v0.2.0 database");
    assert_eq!(backup.manifest.schema_version, LATEST_VERSION);

    let restored_dir = directory.path().join("restored");
    backup::restore_backup(
        &root,
        &backup.id,
        RESTORE_CONFIRMATION,
        &restored_dir,
        "monsquaz.sqlite",
        &restored_dir.join("files"),
        T0 + 200,
    )
    .expect("restore the migrated database");

    let restored = Db::open(restored_dir.join("monsquaz.sqlite")).unwrap();
    assert_eq!(restored.schema_version().unwrap(), LATEST_VERSION);
    let event = EventRepo::get(restored.conn(), EVENT).unwrap().unwrap();
    assert_eq!(event.seed, 42);
    assert_eq!(
        AssignmentRepo::list_for_event(restored.conn(), EVENT)
            .unwrap()
            .len(),
        2
    );
}
