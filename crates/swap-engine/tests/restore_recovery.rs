//! D-090: a restore during an event reads the bot's own DMs before anything
//! is sent, so no participant gets a track again.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use swap_core::AssignmentStatus;
use swap_db::backup::{self, BackupKind, BackupTarget, RESTORE_CONFIRMATION, Retention};
use swap_db::{
    AssignmentRepo, Db, DeliveryRepo, MetaRepo, PackRecord, PackRepo, SeenRepo, restore_recovery,
};
use swap_discord::{DiscordChannelId, DiscordError, FakeDiscord};
use swap_engine::restore_recovery::{self as recovery, RecoveryOutcome, SKIP_CONFIRMATION};
use swap_engine::{
    DeliveryWorker, Effect, EventSettings, JoinRequest, PassthroughPreparer, SubmitRequest, claim,
    create_event_with_secret, generate_schedule, join_with_seed, lock_roster, open_round,
    open_seed_round, start_event, submit,
};
use swap_files::BlobStore;

const EVENT: &str = "evt-1";
const SECRET: &str = "0000000000000000000000000000002a";
const T0: i64 = 1_800_000_000;

fn seed_bytes(tag: u8) -> Vec<u8> {
    let mut bytes = b"IMPM".to_vec();
    bytes.push(tag);
    bytes.resize(64, tag);
    bytes
}

struct Drill {
    _dir: tempfile::TempDir,
    data: PathBuf,
    root: PathBuf,
    blob_root: PathBuf,
    store: BlobStore,
    discord: FakeDiscord,
}

impl Drill {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        let blob_root = data.join("files");
        Self {
            root: backup::backup_root(&dir.path().join("usb")),
            store: BlobStore::new(&blob_root),
            blob_root,
            data,
            _dir: dir,
            discord: FakeDiscord::new(),
        }
    }

    fn open(&self) -> Arc<Mutex<Db>> {
        Arc::new(Mutex::new(Db::open(self.data.join("monsquaz.db")).unwrap()))
    }

    async fn drain(&self, db: &Arc<Mutex<Db>>, now: i64) -> usize {
        DeliveryWorker::new(db.clone(), self.store.clone())
            .with_fallback_channel("fallback")
            .drain(&self.discord, now, 500)
            .await
            .unwrap()
            .sent
    }

    fn backup(&self, db: &Arc<Mutex<Db>>, now: i64) -> String {
        let db = db.lock().unwrap();
        backup::create_backup(
            &db,
            &BackupTarget {
                root: &self.root,
                blob_root: &self.blob_root,
                app_version: "test",
            },
            BackupKind::Manual,
            now,
            Retention::default(),
        )
        .unwrap()
        .id
    }

    fn restore(&self, id: &str, now: i64) -> Arc<Mutex<Db>> {
        backup::restore_backup(
            &self.root,
            id,
            RESTORE_CONFIRMATION,
            &self.data,
            "monsquaz.db",
            &self.blob_root,
            now,
        )
        .unwrap();
        self.open()
    }
}

/// Four people, the plan, the start, and round 1 (index 0) with its offers
/// sent. Returns the offers as (user, assignment, track).
async fn active_event(drill: &Drill) -> (Arc<Mutex<Db>>, Vec<(String, String, String)>) {
    let db = drill.open();
    let offers = {
        let db = db.lock().unwrap();
        create_event_with_secret(
            &db,
            EVENT,
            "Restore Swap",
            42,
            &EventSettings::default(),
            Some(SECRET),
            T0,
        )
        .unwrap();
        MetaRepo::set(db.conn(), "host.current_event", EVENT).unwrap();
        let blob = drill.store.store(b"IMPMdrill-pack").unwrap();
        PackRepo::insert(
            db.conn(),
            &PackRecord {
                id: "pack-1".to_string(),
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
        for index in 0..4 {
            join_with_seed(
                &db,
                &drill.store,
                &PassthroughPreparer,
                &JoinRequest {
                    event_id: EVENT,
                    user_id: &format!("user-{index}"),
                    display_name: &format!("User {index}"),
                    timezone: "Europe/Stockholm",
                    max_handoffs: 20,
                    filename: "seed.it",
                    bytes: &seed_bytes(index),
                },
                T0 + 10,
            )
            .unwrap();
        }
        lock_roster(&db, EVENT, T0 + 100).unwrap();
        generate_schedule(&db, EVENT, T0 + 110).unwrap();
        start_event(&db, EVENT, T0 + 120).unwrap();
        open_round(&db, EVENT, 0, T0 + 200)
            .unwrap()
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
            .collect::<Vec<_>>()
    };
    drill.drain(&db, T0 + 201).await;
    (db, offers)
}

fn claim_and_maybe_submit(
    drill: &Drill,
    db: &Arc<Mutex<Db>>,
    offer: &(String, String, String),
    submit_it: bool,
    at: i64,
) {
    let db = db.lock().unwrap();
    claim(&db, &drill.store, EVENT, &offer.1, &offer.0, at).unwrap();
    if submit_it {
        submit(
            &db,
            &drill.store,
            &PassthroughPreparer,
            &SubmitRequest {
                event_id: EVENT,
                user_id: &offer.0,
                filename: "edit.it",
                bytes: &seed_bytes(90),
            },
            at + 5,
        )
        .unwrap();
    }
}

fn seen(db: &Arc<Mutex<Db>>, track: &str, user: &str) -> bool {
    SeenRepo::has(db.lock().unwrap().conn(), EVENT, track, user).unwrap()
}

fn status(db: &Arc<Mutex<Db>>, id: &str) -> AssignmentStatus {
    AssignmentRepo::get(db.lock().unwrap().conn(), id)
        .unwrap()
        .unwrap()
        .status
}

fn fallback() -> DiscordChannelId {
    DiscordChannelId::new("fallback")
}

// scenario: A restore during an event reads the bot DMs before the bot sends
#[tokio::test]
async fn a_restore_finds_the_turns_after_the_backup_before_anything_is_sent() {
    let drill = Drill::new();
    let (db, offers) = active_event(&drill).await;
    // One file waits in the outbox when the backup is made.
    claim_and_maybe_submit(&drill, &db, &offers[2], false, T0 + 250);
    let backup = drill.backup(&db, T0 + 300);

    // After the backup: two claims and one submission reach Discord.
    claim_and_maybe_submit(&drill, &db, &offers[0], true, T0 + 400);
    claim_and_maybe_submit(&drill, &db, &offers[1], false, T0 + 410);
    drill.drain(&db, T0 + 420).await;
    drop(db);

    let db = drill.restore(&backup, T0 + 500);
    assert!(restore_recovery::is_pending(db.lock().unwrap().conn()).unwrap());
    assert!(!seen(&db, &offers[0].2, &offers[0].0));

    // Sending stays paused: the outbox keeps its rows.
    let before = drill.discord.sent_dms().len() + drill.discord.sent_files().len();
    assert_eq!(drill.drain(&db, T0 + 510).await, 0);
    // The file that waited in the outbox at backup time is queued again.
    assert_eq!(pending_files(&db), 1);

    let outcome = recovery::recover(&db, &drill.discord, Some(&fallback()), T0 + 520)
        .await
        .unwrap();
    let RecoveryOutcome::Finished(summary) = outcome else {
        panic!("the recovery must finish: {outcome:?}");
    };
    assert_eq!(summary.turns, 2);
    assert_eq!(summary.files, 1);
    assert_eq!(summary.decisions, 0);
    // The recovery itself sends nothing.
    assert_eq!(
        drill.discord.sent_dms().len() + drill.discord.sent_files().len(),
        before
    );
    for offer in &offers[..2] {
        assert!(seen(&db, &offer.2, &offer.0), "{offer:?} must be seen");
        assert_eq!(status(&db, &offer.1), AssignmentStatus::Claimed);
    }
    assert!(!seen(&db, &offers[3].2, &offers[3].0));
    assert_eq!(status(&db, &offers[3].1), AssignmentStatus::Offered);
    assert!(!restore_recovery::is_pending(db.lock().unwrap().conn()).unwrap());
    // It reached the DM after the backup, so it does not go out twice.
    assert_eq!(pending_files(&db), 0);

    // Sending resumes, and the host summary is in the outbox.
    let alerts = DeliveryRepo::due(db.lock().unwrap().conn(), T0 + 600, 500)
        .unwrap()
        .into_iter()
        .filter(|row| row.kind == "host_alert")
        .count();
    assert_eq!(alerts, 1);
    assert!(drill.drain(&db, T0 + 600).await > 0);
}

fn pending_files(db: &Arc<Mutex<Db>>) -> usize {
    DeliveryRepo::pending(db.lock().unwrap().conn(), 1_000)
        .unwrap()
        .into_iter()
        .filter(|row| row.kind == "file")
        .count()
}

// scenario: A restore check that cannot read Discord keeps sending paused
#[tokio::test]
async fn a_failed_read_keeps_sending_paused_and_says_why() {
    let drill = Drill::new();
    let (db, offers) = active_event(&drill).await;
    let backup = drill.backup(&db, T0 + 300);
    claim_and_maybe_submit(&drill, &db, &offers[0], false, T0 + 400);
    drill.drain(&db, T0 + 420).await;
    drop(db);
    let db = drill.restore(&backup, T0 + 500);

    drill
        .discord
        .fail_next_fetch(DiscordError::Transport("offline".to_string()));
    let outcome = recovery::recover(&db, &drill.discord, None, T0 + 520)
        .await
        .unwrap();
    let RecoveryOutcome::Blocked(block) = outcome else {
        panic!("the recovery must stop: {outcome:?}");
    };
    assert_eq!(block.reason, "offline");
    assert_eq!(block.participants, 1);
    let pending = restore_recovery::pending(db.lock().unwrap().conn())
        .unwrap()
        .unwrap();
    assert_eq!(pending.blocked, Some(block));
    assert!(!seen(&db, &offers[0].2, &offers[0].0));
    assert_eq!(drill.drain(&db, T0 + 530).await, 0);

    // The next try reads Discord and finishes.
    let outcome = recovery::recover(&db, &drill.discord, None, T0 + 600)
        .await
        .unwrap();
    assert!(matches!(outcome, RecoveryOutcome::Finished(summary) if summary.turns == 1));
    assert!(seen(&db, &offers[0].2, &offers[0].0));
}

// scenario: The host resumes sending without the restore check
#[tokio::test]
async fn the_host_can_skip_the_check_only_with_the_typed_confirmation() {
    let drill = Drill::new();
    let (db, offers) = active_event(&drill).await;
    claim_and_maybe_submit(&drill, &db, &offers[2], false, T0 + 250);
    let backup = drill.backup(&db, T0 + 300);
    claim_and_maybe_submit(&drill, &db, &offers[0], false, T0 + 400);
    drill.drain(&db, T0 + 420).await;
    drop(db);
    let db = drill.restore(&backup, T0 + 500);
    {
        let db = db.lock().unwrap();
        assert!(recovery::skip_check(&db, "skip", T0 + 510).is_err());
        recovery::skip_check(&db, SKIP_CONFIRMATION, T0 + 520).unwrap();
        // The override alone sends nothing: the next check still reads.
        assert!(restore_recovery::is_pending(db.conn()).unwrap());
    }
    assert_eq!(drill.drain(&db, T0 + 525).await, 0);
    // One participant cannot be read. The check keeps what it read.
    drill.discord.fail_next_fetch(DiscordError::MissingAccess);
    let outcome = recovery::recover(&db, &drill.discord, None, T0 + 530)
        .await
        .unwrap();
    let RecoveryOutcome::Finished(summary) = outcome else {
        panic!("the check must finish after the override: {outcome:?}");
    };
    assert!(summary.skipped);
    assert_eq!(summary.unread, 1);
    assert!(!restore_recovery::is_pending(db.lock().unwrap().conn()).unwrap());
    assert!(drill.drain(&db, T0 + 540).await > 0);
}

// scenario: A restore check finds a turn in a round that the backup does not have
#[tokio::test]
async fn a_turn_in_a_round_after_the_backup_is_seen_and_needs_a_decision() {
    let drill = Drill::new();
    let (db, offers) = active_event(&drill).await;
    for (index, offer) in offers.iter().enumerate() {
        claim_and_maybe_submit(&drill, &db, offer, true, T0 + 300 + index as i64);
    }
    drill.drain(&db, T0 + 350).await;
    let backup = drill.backup(&db, T0 + 400);

    // Round 2 opens after the backup, and one person claims and submits.
    let second = {
        let db = db.lock().unwrap();
        open_round(&db, EVENT, 1, T0 + 500).unwrap().effects
    };
    drill.drain(&db, T0 + 501).await;
    let Some(Effect::Offer {
        user_id,
        assignment_id,
        track_code,
        ..
    }) = second.first().cloned()
    else {
        panic!("round 2 must have an offer");
    };
    let turn = (user_id, assignment_id, track_code);
    claim_and_maybe_submit(&drill, &db, &turn, true, T0 + 600);
    drill.drain(&db, T0 + 700).await;
    drop(db);

    let db = drill.restore(&backup, T0 + 800);
    let outcome = recovery::recover(&db, &drill.discord, None, T0 + 810)
        .await
        .unwrap();
    let RecoveryOutcome::Finished(summary) = outcome else {
        panic!("the recovery must finish: {outcome:?}");
    };
    assert_eq!(summary.turns, 1);
    assert_eq!(summary.decisions, 1);
    assert!(seen(&db, &turn.2, &turn.0));

    // Round 2 opens again: the person does not get the track a second time.
    let reopened = {
        let db = db.lock().unwrap();
        open_round(&db, EVENT, 1, T0 + 900).unwrap()
    };
    assert!(reopened.effects.iter().all(|effect| !matches!(
        effect,
        Effect::Offer { user_id, track_code, .. } if *user_id == turn.0 && *track_code == turn.2
    )));
}

#[tokio::test]
async fn a_restore_before_the_roster_lock_needs_no_check() {
    let drill = Drill::new();
    let db = drill.open();
    {
        let db = db.lock().unwrap();
        create_event_with_secret(
            &db,
            EVENT,
            "Early Swap",
            42,
            &EventSettings::default(),
            Some(SECRET),
            T0,
        )
        .unwrap();
    }
    let backup = drill.backup(&db, T0 + 1);
    drop(db);
    let db = drill.restore(&backup, T0 + 2);
    assert!(!restore_recovery::is_pending(db.lock().unwrap().conn()).unwrap());
    assert!(matches!(
        recovery::recover(&db, &drill.discord, None, T0 + 3)
            .await
            .unwrap(),
        RecoveryOutcome::NotNeeded
    ));
}

#[test]
fn the_parser_reads_every_message_that_names_a_track() {
    use recovery::{Evidence, evidence};
    let file = swap_engine::delivery::track_file_caption("S7F3A", T0);
    assert_eq!(
        evidence(&file),
        Some(("S7F3A".to_string(), Evidence::Claimed))
    );
    let receipt = swap_engine::delivery::receipt_content(3, "S7F3A");
    assert_eq!(
        evidence(&receipt),
        Some(("S7F3A".to_string(), Evidence::Submitted))
    );
    let offer = swap_engine::delivery::offer_content("S7F3A", T0);
    assert_eq!(evidence(&offer), None, "an offer alone is not seen");
    assert_eq!(evidence("Track . Your turn"), None);
    assert_eq!(evidence("Hello"), None);
}
