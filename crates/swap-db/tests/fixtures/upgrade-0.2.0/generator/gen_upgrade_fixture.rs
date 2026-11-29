//! Build the sanitized v0.2.0 upgrade fixture with the v0.2.0 code.
//!
//! Usage: cargo run -p swap-engine --example gen_upgrade_fixture -- <out-dir>
//!
//! The fixture is a seeded classic event that a v0.2.0 host holds right
//! before the first exchange round opens: two synthetic participants, one
//! seed track each, a committed plan, host settings, and the audit entries
//! that the v0.2.0 engine wrote. No real Discord ids, names, or files.

use std::fs;
use std::path::{Path, PathBuf};

use swap_db::{AuditRepo, Db, EventRepo, MetaRepo, ParticipantRepo, PlanRepo, TrackRepo};
use swap_engine::{
    EventSettings, JoinRequest, PassthroughPreparer, create_event_with_secret, generate_schedule,
    join_with_seed, lock_roster, open_seed_round, start_event,
};
use swap_files::BlobStore;

const EVENT: &str = "fixture-020";
const SECRET: &str = "0000000000000000000000000000002a";
const T0: i64 = 1_730_000_000;
const SEED_BYTES: [&[u8]; 2] = [b"IMPMfixture-seed-A-000000000000000000000000", b"IMPMfixture-seed-B-000000000000000000000000"];

fn main() {
    let out = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .expect("usage: gen_upgrade_fixture <out-dir>");
    let build = out.join("build");
    let _ = fs::remove_dir_all(&build);
    let data = build.join("data");
    fs::create_dir_all(&data).expect("data dir");
    let blobs = build.join("blobs");

    build_event(&data.join("monsquaz.sqlite"), &blobs);
    export(&data.join("monsquaz.sqlite"), &blobs, &out);
}

fn build_event(db_path: &Path, blob_root: &Path) {
    let db = Db::open(db_path).expect("open v0.2.0 database");
    let store = BlobStore::new(blob_root);
    let settings = EventSettings::default();
    create_event_with_secret(&db, EVENT, "Upgrade Fixture", 42, &settings, Some(SECRET), T0)
        .expect("create event");
    MetaRepo::set(db.conn(), "host.current_event", EVENT).expect("host event");
    let pack = store.store(b"IMPMfixture-pack").expect("store pack");
    swap_db::PackRepo::insert(
        db.conn(),
        &swap_db::PackRecord {
            id: "fixture-pack".to_string(),
            event_id: EVENT.to_string(),
            filename: "pack.zip".to_string(),
            sha256: pack.sha256.clone(),
            size: pack.size,
            storage_path: pack.relative_path.clone(),
            created_at: T0,
            locked_at: None,
        },
    )
    .expect("pack row");
    open_seed_round(&db, EVENT, T0 + 7 * 24 * 60 * 60, None, T0 + 1).expect("seed round");

    for (index, bytes) in SEED_BYTES.iter().enumerate() {
        let user = format!("fixture-user-{}", index + 1);
        join_with_seed(
            &db,
            &store,
            &PassthroughPreparer,
            &JoinRequest {
                event_id: EVENT,
                user_id: &user,
                display_name: &format!("Participant {}", (b'A' + index as u8) as char),
                timezone: "Europe/Stockholm",
                max_handoffs: 20,
                filename: "seed.it",
                bytes,
            },
            T0 + 10 + index as i64,
        )
        .expect("join");
    }

    lock_roster(&db, EVENT, T0 + 1_000).expect("lock roster");
    let plan = generate_schedule(&db, EVENT, T0 + 2_000).expect("schedule");
    start_event(&db, EVENT, T0 + 3_000).expect("start");

    assert_eq!(ParticipantRepo::list_for_event(db.conn(), EVENT).unwrap().len(), 2);
    assert_eq!(TrackRepo::list_for_event(db.conn(), EVENT).unwrap().len(), 2);
    assert_eq!(PlanRepo::latest(db.conn(), EVENT).unwrap().unwrap().version, plan.version);
    assert_eq!(
        PlanRepo::list_assignments(db.conn(), EVENT, plan.version)
            .unwrap()
            .len(),
        2
    );
    let audit = AuditRepo::list_for_event(db.conn(), EVENT).unwrap().len();
    assert!(audit >= 1, "no audit entry");
    println!("audit entries: {audit}");
    let state = EventRepo::get(db.conn(), EVENT).unwrap().unwrap();
    assert_eq!(state.state, swap_core::EventState::Active);
}

fn export(db_path: &Path, blobs: &Path, out: &Path) {
    fs::create_dir_all(out).expect("fixture dir");
    let db = Db::open(db_path).expect("reopen database");
    db.conn()
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
        .expect("checkpoint");
    let target = out.join("monsquaz.sqlite");
    let _ = fs::remove_file(&target);
    let target_text = target.to_str().expect("utf-8 path");
    db.conn()
        .execute("VACUUM INTO ?1", [target_text])
        .expect("vacuum into fixture");
    drop(db);
    let out_blobs = out.join("blobs");
    let _ = fs::remove_dir_all(&out_blobs);
    fs::rename(blobs, &out_blobs).expect("move blobs");
    let _ = fs::remove_dir_all(out.join("build"));
    let check = rusqlite::Connection::open(&target).expect("open fixture");
    let version: i64 = check
        .pragma_query_value(None, "user_version", |row| row.get(0))
        .expect("user_version");
    let _mode: String = check
        .query_row("PRAGMA journal_mode = DELETE", [], |row| row.get(0))
        .expect("journal mode");
    assert_eq!(version, 15, "fixture must be a v0.2.0 schema");
    println!("wrote {} at schema {version}", target.display());
}
