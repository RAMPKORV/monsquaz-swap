//! R11: the file order guard is re-checked under the submit write lock, so a
//! host add that commits during preparation cannot be replaced by an older
//! attachment.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use swap_db::{Db, FileRepo, MetaRepo, PackRecord, PackRepo};
use swap_engine::{
    DeliveryPreparer, Effect, EventSettings, JoinRequest, PassthroughPreparer, PreparedBytes,
    SubmissionSource, SubmitRequest, claim, create_event_with_secret, generate_schedule,
    join_with_seed, lock_roster, open_round, open_seed_round, start_event, submit_attachment,
};
use swap_files::{BlobStore, FileKind, NameGuard, PrepareError};

const EVENT: &str = "evt-file-order";
const SECRET: &str = "000102030405060708090a0b0c0d0e0f";
const T0: i64 = 1_000;
const T1: i64 = 2_000;
const T2: i64 = 2_100;
const T3: i64 = 2_200;
const T4: i64 = 2_300;
const DISCORD_EPOCH_MS: i64 = 1_420_070_400_000;

fn user(index: usize) -> String {
    format!("user-{index:02}")
}

fn seed_bytes(tag: u8) -> Vec<u8> {
    let mut bytes = b"IMPM".to_vec();
    bytes.push(tag);
    bytes.resize(64, tag);
    bytes
}

fn snowflake(seconds: i64) -> String {
    let millis = seconds * 1_000 - DISCORD_EPOCH_MS;
    ((millis as u64) << 22).to_string()
}

struct Fixture {
    db: Db,
    store: BlobStore,
    db_path: PathBuf,
    store_path: PathBuf,
    _directory: tempfile::TempDir,
}

impl Fixture {
    /// A started classic event where user 0 holds a claimed track. Returns the
    /// track code.
    fn claimed() -> (Self, String) {
        let directory = tempfile::tempdir().unwrap();
        let db_path = directory.path().join("swap.db");
        let store_path = directory.path().join("blobs");
        let db = Db::open(&db_path).unwrap();
        let store = BlobStore::new(&store_path);
        create_event_with_secret(
            &db,
            EVENT,
            "File Order",
            42,
            &EventSettings::default(),
            Some(SECRET),
            T0,
        )
        .unwrap();
        let blob = store.store(b"IMPMtest-pack").unwrap();
        PackRepo::insert(
            db.conn(),
            &PackRecord {
                id: "pack-file-order".to_string(),
                event_id: EVENT.to_string(),
                filename: "pack.zip".to_string(),
                sha256: blob.sha256.clone(),
                size: blob.size,
                storage_path: blob.relative_path.clone(),
                created_at: T0,
                locked_at: None,
            },
        )
        .unwrap();
        open_seed_round(&db, EVENT, T0 + 1_000_000, None, T0).unwrap();
        MetaRepo::set(db.conn(), "host.current_event", EVENT).unwrap();
        for index in 0..3 {
            join_with_seed(
                &db,
                &store,
                &PassthroughPreparer,
                &JoinRequest {
                    event_id: EVENT,
                    user_id: &user(index),
                    display_name: &format!("User {index}"),
                    timezone: "UTC",
                    max_handoffs: 20,
                    filename: "seed.it",
                    bytes: &seed_bytes(index as u8),
                },
                T0,
            )
            .unwrap();
        }
        lock_roster(&db, EVENT, T1).unwrap();
        generate_schedule(&db, EVENT, T2).unwrap();
        start_event(&db, EVENT, T3).unwrap();
        let (assignment_id, track_code) = open_round(&db, EVENT, 0, T4)
            .unwrap()
            .effects
            .iter()
            .find_map(|effect| match effect {
                Effect::Offer {
                    user_id,
                    assignment_id,
                    track_code,
                    ..
                } if *user_id == user(0) => Some((assignment_id.clone(), track_code.clone())),
                _ => None,
            })
            .expect("user 0 gets an offer");
        claim(&db, &store, EVENT, &assignment_id, &user(0), T4).unwrap();
        (
            Self {
                db,
                store,
                db_path,
                store_path,
                _directory: directory,
            },
            track_code,
        )
    }
}

struct HostAddPreparer {
    db_path: PathBuf,
    store_path: PathBuf,
    host_now: i64,
    bytes: Vec<u8>,
    done: AtomicBool,
}

impl DeliveryPreparer for HostAddPreparer {
    fn prepare(
        &self,
        bytes: &[u8],
        kind: FileKind,
        extension: &str,
        guard: &NameGuard,
    ) -> Result<PreparedBytes, PrepareError> {
        if !self.done.swap(true, Ordering::SeqCst) {
            let db = Db::open(&self.db_path).unwrap();
            let store = BlobStore::new(&self.store_path);
            swap_engine::submit_for_participant(
                &db,
                &store,
                &PassthroughPreparer,
                &SubmitRequest {
                    event_id: EVENT,
                    user_id: &user(0),
                    filename: "host.it",
                    bytes: &self.bytes,
                },
                self.host_now,
            )
            .expect("the host add commits during preparation");
        }
        PassthroughPreparer.prepare(bytes, kind, extension, guard)
    }
}

// R11: a host add commits while the participant file is prepared. The source
// re-check inside the submit transaction keeps the host file.
// scenario: A host add during preparation blocks an older attachment
#[test]
fn a_host_add_during_preparation_blocks_an_older_attachment() {
    let (fixture, track) = Fixture::claimed();
    let host_now = 1_764_401_000;
    let host_bytes = seed_bytes(90);
    let older = snowflake(host_now - 100);
    let participant_bytes = seed_bytes(91);
    let preparer = HostAddPreparer {
        db_path: fixture.db_path.clone(),
        store_path: fixture.store_path.clone(),
        host_now,
        bytes: host_bytes.clone(),
        done: AtomicBool::new(false),
    };

    let outcome = submit_attachment(
        &fixture.db,
        &fixture.store,
        &preparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &user(0),
            filename: "edit.it",
            bytes: &participant_bytes,
        },
        SubmissionSource {
            message_id: &older,
            attachment_id: "a-older",
            sender_names: &[],
        },
        host_now + 10,
    );

    assert!(
        matches!(outcome, Err(swap_engine::EngineError::StaleFile)),
        "the older attachment is refused: {outcome:?}"
    );
    let files = FileRepo::list_for_track(fixture.db.conn(), EVENT, &track).unwrap();
    assert_eq!(files.len(), 2, "the seed and the host file stay");
    let stored = fixture.store.read(&files.last().unwrap().sha256).unwrap();
    assert_eq!(stored, host_bytes, "the host bytes stay");
}
