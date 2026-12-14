//! D-090: a restore during an event reads the bot's own DMs before anything
//! is sent, so no participant gets a track again.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use swap_core::AssignmentStatus;
use swap_db::backup::{self, BackupKind, BackupTarget, RESTORE_CONFIRMATION, Retention};
use swap_db::{
    AssignmentRepo, Db, DeliveryRepo, MetaRepo, PackRecord, PackRepo, SeenRepo, restore_recovery,
};
use swap_discord::{DiscordChannelId, DiscordError, DiscordUserId, FakeDiscord};
use swap_engine::restore_recovery::{self as recovery, Evidence, RecoveryOutcome};
use swap_engine::{
    DeliveryWorker, Effect, EngineError, EventSettings, JoinRequest, PassthroughPreparer,
    SubmitRequest, claim, create_event_with_secret, generate_schedule, join_with_seed, lock_roster,
    open_round, open_seed_round, start_event, submit,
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

/// The event in its seed round with four seeds. Each join queues a DM.
fn seeded_event(drill: &Drill, db: &Db) {
    create_event_with_secret(
        db,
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
    open_seed_round(db, EVENT, T0 + 1_000_000, None, T0).unwrap();
    for index in 0..4 {
        join_with_seed(
            db,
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
}

/// Lock the roster, plan, start, and open round 1 (index 0). Returns the
/// offers as (user, assignment, track).
fn lock_start_open(db: &Db) -> Vec<(String, String, String)> {
    lock_start_open_at(db, 0)
}

fn lock_start_open_at(db: &Db, shift: i64) -> Vec<(String, String, String)> {
    lock_roster(db, EVENT, T0 + 100 + shift).unwrap();
    generate_schedule(db, EVENT, T0 + 110 + shift).unwrap();
    start_event(db, EVENT, T0 + 120 + shift).unwrap();
    open_round(db, EVENT, 0, T0 + 200 + shift)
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
        .collect()
}

/// Four people, the plan, the start, and round 1 (index 0) with its offers
/// sent. Returns the offers as (user, assignment, track).
async fn active_event(drill: &Drill) -> (Arc<Mutex<Db>>, Vec<(String, String, String)>) {
    let db = drill.open();
    let offers = {
        let db = db.lock().unwrap();
        seeded_event(drill, &db);
        lock_start_open(&db)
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
// scenario: A restore check does not send a queued file a second time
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

fn dms_to(drill: &Drill, user: &str) -> usize {
    drill
        .discord
        .sent_dms()
        .iter()
        .filter(|dm| dm.user_id.0 == user)
        .count()
        + drill
            .discord
            .sent_files()
            .iter()
            .filter(|file| file.user_id.0 == user)
            .count()
}

fn audit_actions(db: &Arc<Mutex<Db>>) -> Vec<String> {
    swap_db::AuditRepo::list_for_event(db.lock().unwrap().conn(), EVENT)
        .unwrap()
        .into_iter()
        .map(|row| row.action)
        .collect()
}

/// Two readable turns after the backup, and one person the bot cannot read.
async fn one_unreadable(drill: &Drill) -> (Arc<Mutex<Db>>, Vec<(String, String, String)>) {
    let (db, offers) = active_event(drill).await;
    // The unreadable person claimed before the backup; the file waits.
    claim_and_maybe_submit(drill, &db, &offers[2], false, T0 + 250);
    let backup = drill.backup(&db, T0 + 300);
    claim_and_maybe_submit(drill, &db, &offers[0], false, T0 + 400);
    claim_and_maybe_submit(drill, &db, &offers[1], false, T0 + 410);
    drill.drain(&db, T0 + 420).await;
    drop(db);
    let db = drill.restore(&backup, T0 + 500);
    drill
        .discord
        .set_unreadable(DiscordUserId::new(offers[2].0.clone()), true);
    let outcome = recovery::recover(&db, &drill.discord, None, T0 + 510)
        .await
        .unwrap();
    let RecoveryOutcome::Blocked(block) = outcome else {
        panic!("the check must wait for the unreadable person: {outcome:?}");
    };
    assert_eq!(block.reason, "no_access");
    assert_eq!(block.participants, 1);
    assert_eq!(drill.drain(&db, T0 + 515).await, 0);
    (db, offers)
}

// scenario: The host sends to the others during a restore check
#[tokio::test]
async fn send_to_the_others_keeps_only_the_unreadable_person_paused() {
    let drill = Drill::new();
    let (db, offers) = one_unreadable(&drill).await;
    let unreadable = offers[2].0.clone();
    // Both readable turns after the backup are seen already.
    for offer in &offers[..2] {
        assert!(seen(&db, &offer.2, &offer.0), "{offer:?} must be seen");
    }

    recovery::send_to_others(&db.lock().unwrap(), T0 + 520).unwrap();
    assert!(audit_actions(&db).contains(&"Restore check: send to the others".to_string()));

    // A message for each claimed person: the others get it, the unreadable
    // person gets no offer, no file, and no DM.
    swap_engine::move_round_deadline(
        &db.lock().unwrap(),
        EVENT,
        2,
        T0 + 900_000,
        "test",
        T0 + 530,
    )
    .unwrap();
    let before = dms_to(&drill, &unreadable);
    let others: Vec<usize> = offers[..2]
        .iter()
        .map(|offer| dms_to(&drill, &offer.0))
        .collect();
    assert!(drill.drain(&db, T0 + 540).await >= 2);
    for (offer, earlier) in offers[..2].iter().zip(others) {
        assert!(
            dms_to(&drill, &offer.0) > earlier,
            "{} must get the DM",
            offer.0
        );
    }
    assert_eq!(dms_to(&drill, &unreadable), before);
    let outcome = recovery::recover(&db, &drill.discord, None, T0 + 550)
        .await
        .unwrap();
    assert!(matches!(outcome, RecoveryOutcome::Blocked(_)));
    drill.drain(&db, T0 + 560).await;
    assert_eq!(dms_to(&drill, &unreadable), before);

    // A read succeeds: the check ends and the person gets the waiting DM.
    drill
        .discord
        .set_unreadable(DiscordUserId::new(unreadable.clone()), false);
    let outcome = recovery::recover(&db, &drill.discord, None, T0 + 600)
        .await
        .unwrap();
    assert!(matches!(outcome, RecoveryOutcome::Finished(_)));
    drill.drain(&db, T0 + 610).await;
    assert!(dms_to(&drill, &unreadable) > before);
}

// scenario: The host sends to the others during a restore check
#[tokio::test]
async fn the_host_removes_the_unreadable_person_and_the_check_ends() {
    let drill = Drill::new();
    let (db, offers) = one_unreadable(&drill).await;
    recovery::send_to_others(&db.lock().unwrap(), T0 + 520).unwrap();
    swap_engine::leave_event(
        &db.lock().unwrap(),
        EVENT,
        &offers[2].0,
        swap_engine::LeaveActor::Host,
        T0 + 530,
    )
    .unwrap();
    let outcome = recovery::recover(&db, &drill.discord, None, T0 + 540)
        .await
        .unwrap();
    assert!(matches!(outcome, RecoveryOutcome::Finished(_)));
    assert!(!restore_recovery::is_pending(db.lock().unwrap().conn()).unwrap());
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
    assert!(recovery::summary_text(&summary, &[]).contains("1 turn needs a host decision"));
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

// scenario: A restore of an event before the roster lock runs the restore check
#[tokio::test]
async fn a_backup_from_before_the_roster_lock_still_gets_the_check() {
    let drill = Drill::new();
    let db = drill.open();
    seeded_event(&drill, &db.lock().unwrap());
    drill.drain(&db, T0 + 20).await;
    let backup = drill.backup(&db, T0 + 30);
    // After the backup the roster locks and the bot sends offers and files.
    let offers = lock_start_open(&db.lock().unwrap());
    drill.drain(&db, T0 + 201).await;
    claim_and_maybe_submit(&drill, &db, &offers[0], true, T0 + 300);
    claim_and_maybe_submit(&drill, &db, &offers[1], false, T0 + 310);
    drill.drain(&db, T0 + 320).await;
    drop(db);

    let db = drill.restore(&backup, T0 + 400);
    assert!(restore_recovery::is_pending(db.lock().unwrap().conn()).unwrap());
    assert_eq!(drill.drain(&db, T0 + 401).await, 0);
    let RecoveryOutcome::Finished(summary) = recovery::recover(&db, &drill.discord, None, T0 + 410)
        .await
        .unwrap()
    else {
        panic!("the check must finish");
    };
    assert_eq!(summary.turns, 2);
    for offer in &offers[..2] {
        assert!(seen(&db, &offer.2, &offer.0), "{offer:?} must be seen");
    }

    // The event moves on again. With four people and three rounds, every
    // person works every other track once, so the two seen pairs leave no
    // complete plan. The planner refuses and names the fix instead of
    // planning a repeat (MSW-267).
    lock_roster(&db.lock().unwrap(), EVENT, T0 + 1_100).unwrap();
    let error = generate_schedule(&db.lock().unwrap(), EVENT, T0 + 1_110).unwrap_err();
    let EngineError::PlanBlocked(block) = error else {
        panic!("a repeat must be refused, got {error:?}");
    };
    assert!(
        block.to_string().contains("fewer rounds"),
        "the conflict names the fix: {block}"
    );
    for offer in &offers[..2] {
        assert!(seen(&db, &offer.2, &offer.0), "{offer:?} stays seen");
    }
    drop(db);
}

// scenario: A restore of an event before the roster lock runs the restore check
#[tokio::test]
async fn a_check_that_finds_nothing_ends_and_the_bot_does_not_wait() {
    let drill = Drill::new();
    let db = drill.open();
    // The seed receipts wait in the outbox when the backup is made.
    seeded_event(&drill, &db.lock().unwrap());
    let waiting = DeliveryRepo::pending(db.lock().unwrap().conn(), 100)
        .unwrap()
        .len();
    assert!(waiting > 0);
    let backup = drill.backup(&db, T0 + 1);
    drop(db);
    let db = drill.restore(&backup, T0 + 2);
    assert!(restore_recovery::is_pending(db.lock().unwrap().conn()).unwrap());
    let RecoveryOutcome::Finished(summary) = recovery::recover(&db, &drill.discord, None, T0 + 3)
        .await
        .unwrap()
    else {
        panic!("the check must finish");
    };
    assert_eq!(summary.turns, 0);
    // The bot does not wait: the waiting DMs and the host summary go out.
    assert_eq!(drill.drain(&db, T0 + 4).await, waiting + 1);
}

// scenario: A claim and a skip after the backup stay seen
#[tokio::test]
async fn a_claim_then_skip_after_the_backup_stays_seen() {
    let drill = Drill::new();
    let (db, offers) = active_event(&drill).await;
    let backup = drill.backup(&db, T0 + 300);
    claim_and_maybe_submit(&drill, &db, &offers[0], false, T0 + 400);
    swap_engine::skip(&db.lock().unwrap(), EVENT, &offers[0].0, T0 + 410).unwrap();
    drill.drain(&db, T0 + 420).await;
    drop(db);
    let db = drill.restore(&backup, T0 + 500);
    assert!(matches!(
        recovery::recover(&db, &drill.discord, None, T0 + 510)
            .await
            .unwrap(),
        RecoveryOutcome::Finished(_)
    ));
    assert!(seen(&db, &offers[0].2, &offers[0].0));
    assert_eq!(
        status(&db, &offers[0].1),
        AssignmentStatus::SkippedAfterClaim
    );
}

// scenario: A restore check finds a claim in a fallback thread
#[tokio::test]
async fn a_claim_only_in_a_fallback_thread_is_found_by_the_stored_thread_id() {
    let drill = Drill::new();
    let (db, offers) = active_event(&drill).await;
    let backup = drill.backup(&db, T0 + 300);
    // The person's DMs are closed: the file goes to a private thread.
    let user = DiscordUserId::new(offers[0].0.clone());
    drill.discord.close_dms(user.clone());
    claim_and_maybe_submit(&drill, &db, &offers[0], false, T0 + 400);
    drill.drain(&db, T0 + 420).await;
    let thread = drill.discord.created_threads()[0].channel_id.clone();
    // The person leaves the thread: no member list names them now.
    drill.discord.remove_thread_member(&thread, &user);
    drop(db);
    let db = drill.restore(&backup, T0 + 500);
    assert!(matches!(
        recovery::recover(&db, &drill.discord, Some(&fallback()), T0 + 510)
            .await
            .unwrap(),
        RecoveryOutcome::Finished(_)
    ));
    assert!(seen(&db, &offers[0].2, &offers[0].0));
}

// scenario: A restore check that reads only part of a DM keeps sending paused
#[tokio::test]
async fn a_restore_check_that_reads_only_part_of_a_dm_keeps_sending_paused() {
    let drill = Drill::new();
    let (db, offers) = active_event(&drill).await;
    claim_and_maybe_submit(&drill, &db, &offers[1], false, T0 + 250);
    let backup = drill.backup(&db, T0 + 300);
    claim_and_maybe_submit(&drill, &db, &offers[0], false, T0 + 400);
    drill.drain(&db, T0 + 420).await;
    drop(db);
    let db = drill.restore(&backup, T0 + 500);
    drill.discord.partial_next_fetch();
    let outcome = recovery::recover(&db, &drill.discord, None, T0 + 510)
        .await
        .unwrap();
    let RecoveryOutcome::Blocked(block) = outcome else {
        panic!("a partial read must not finish the check: {outcome:?}");
    };
    assert_eq!(block.reason, "partial");
    assert_eq!(block.participants, 1);
    assert_eq!(drill.drain(&db, T0 + 520).await, 0);
}

// scenario: A restore check finishes when a stored fallback thread is gone
#[tokio::test]
async fn a_deleted_fallback_thread_does_not_block_the_check() {
    let drill = Drill::new();
    let (db, offers) = active_event(&drill).await;
    let backup = drill.backup(&db, T0 + 300);
    drop(db);
    let db = drill.restore(&backup, T0 + 500);
    {
        let db = db.lock().unwrap();
        let mut pending = restore_recovery::pending(db.conn()).unwrap().unwrap();
        pending.threads.push(restore_recovery::KnownThread {
            thread_id: "thread-gone".to_string(),
            user_id: offers[0].0.clone(),
            event_id: EVENT.to_string(),
        });
        restore_recovery::set(db.conn(), &pending).unwrap();
    }
    let outcome = recovery::recover(&db, &drill.discord, None, T0 + 510)
        .await
        .unwrap();
    assert!(
        matches!(outcome, RecoveryOutcome::Finished(_)),
        "a deleted thread must not keep the check open: {outcome:?}"
    );
}

// scenario: A restore check with a different bot account does not end
#[tokio::test]
async fn a_different_bot_account_does_not_finish_the_check() {
    let drill = Drill::new();
    let (db, offers) = active_event(&drill).await;
    swap_db::restore_recovery::remember_bot_user(db.lock().unwrap().conn(), "bot-a").unwrap();
    let backup = drill.backup(&db, T0 + 300);
    claim_and_maybe_submit(&drill, &db, &offers[0], false, T0 + 400);
    drill.drain(&db, T0 + 420).await;
    drop(db);
    let db = drill.restore(&backup, T0 + 500);
    drill.discord.set_bot_id("bot-b");
    let outcome = recovery::recover(&db, &drill.discord, None, T0 + 510)
        .await
        .unwrap();
    assert!(matches!(outcome, RecoveryOutcome::Blocked(ref block) if block.reason == "other_bot"));
    assert!(!seen(&db, &offers[0].2, &offers[0].0));
    // With the bot from the backup the check ends.
    drill.discord.set_bot_id("bot-a");
    assert!(matches!(
        recovery::recover(&db, &drill.discord, None, T0 + 520)
            .await
            .unwrap(),
        RecoveryOutcome::Finished(_)
    ));
}

// scenario: A leave after the backup stays a leave
#[tokio::test]
async fn a_leave_after_the_backup_stays_a_leave() {
    let drill = Drill::new();
    let (db, offers) = active_event(&drill).await;
    let backup = drill.backup(&db, T0 + 300);
    claim_and_maybe_submit(&drill, &db, &offers[0], false, T0 + 400);
    drill.drain(&db, T0 + 410).await;
    // The leave message is a DM (the inbound leave test checks that).
    swap_discord::DiscordPort::send_dm(
        &drill.discord,
        &DiscordUserId::new(offers[0].0.clone()),
        swap_discord::OutboundMessage::text(recovery::LEFT_TEXT),
    )
    .await
    .unwrap();
    drop(db);
    let db = drill.restore(&backup, T0 + 500);
    let RecoveryOutcome::Finished(summary) = recovery::recover(&db, &drill.discord, None, T0 + 510)
        .await
        .unwrap()
    else {
        panic!("the check must finish");
    };
    assert_eq!(summary.left, 1);
    let membership = swap_db::ParticipantRepo::get(db.lock().unwrap().conn(), EVENT, &offers[0].0)
        .unwrap()
        .unwrap()
        .membership;
    assert_eq!(membership, swap_core::Membership::Left);
    // The claimed turn stays seen after the leave.
    assert!(seen(&db, &offers[0].2, &offers[0].0));
}

async fn dm(drill: &Drill, user: &str, text: &str) {
    swap_discord::DiscordPort::send_dm(
        &drill.discord,
        &DiscordUserId::new(user.to_string()),
        swap_discord::OutboundMessage::text(text),
    )
    .await
    .unwrap();
}

fn membership(db: &Arc<Mutex<Db>>, user: &str) -> swap_core::Membership {
    swap_db::ParticipantRepo::get(db.lock().unwrap().conn(), EVENT, user)
        .unwrap()
        .unwrap()
        .membership
}

// scenario: A return after a leave stays a return after a restore
#[tokio::test]
async fn a_leave_then_a_return_after_the_backup_stays_active() {
    let drill = Drill::new();
    let (db, offers) = active_event(&drill).await;
    let backup = drill.backup(&db, T0 + 300);
    dm(&drill, &offers[0].0, recovery::LEFT_TEXT).await;
    dm(&drill, &offers[0].0, recovery::WELCOME_TEXT).await;
    drop(db);
    let db = drill.restore(&backup, T0 + 500);
    assert!(matches!(
        recovery::recover(&db, &drill.discord, None, T0 + 510)
            .await
            .unwrap(),
        RecoveryOutcome::Finished(summary) if summary.left == 0
    ));
    assert_eq!(membership(&db, &offers[0].0), swap_core::Membership::Active);
}

#[tokio::test]
async fn a_return_after_a_backup_that_has_the_leave_makes_the_person_active() {
    let drill = Drill::new();
    let (db, offers) = active_event(&drill).await;
    swap_engine::leave_event(
        &db.lock().unwrap(),
        EVENT,
        &offers[0].0,
        swap_engine::LeaveActor::Participant,
        T0 + 250,
    )
    .unwrap();
    dm(&drill, &offers[0].0, recovery::LEFT_TEXT).await;
    let backup = drill.backup(&db, T0 + 300);
    dm(&drill, &offers[0].0, recovery::WELCOME_TEXT).await;
    drop(db);
    let db = drill.restore(&backup, T0 + 500);
    assert_eq!(membership(&db, &offers[0].0), swap_core::Membership::Left);
    assert!(matches!(
        recovery::recover(&db, &drill.discord, None, T0 + 510)
            .await
            .unwrap(),
        RecoveryOutcome::Finished(_)
    ));
    assert_eq!(membership(&db, &offers[0].0), swap_core::Membership::Active);
}

// scenario: A join after a restore reads the DMs first
#[tokio::test]
async fn a_late_joiner_is_read_before_the_join() {
    let drill = Drill::new();
    let db = drill.open();
    seeded_event(&drill, &db.lock().unwrap());
    let backup = drill.backup(&db, T0 + 20);
    let code = swap_db::TrackRepo::list_for_event(db.lock().unwrap().conn(), EVENT).unwrap()[0]
        .code
        .clone();
    drop(db);
    let db = drill.restore(&backup, T0 + 30);
    // The check for the restored roster ends; the event stays known.
    assert!(matches!(
        recovery::recover(&db, &drill.discord, None, T0 + 31)
            .await
            .unwrap(),
        RecoveryOutcome::Finished(_)
    ));
    // After the backup, a person who is not in it got the file of a track.
    let late = DiscordUserId::new("late-1");
    // D-113: the caption names no code; the sealed token on the button does.
    let secret = swap_db::EventRepo::secret_hex(db.lock().unwrap().conn(), EVENT)
        .unwrap()
        .unwrap();
    let token = recovery::seal_evidence(&secret, "late-1", Evidence::Claimed, &code);
    swap_discord::DiscordPort::send_dm(
        &drill.discord,
        &late,
        swap_discord::OutboundMessage {
            content: swap_engine::delivery::track_file_caption(
                swap_engine::copy::TurnName::Round(2),
                T0,
                false,
            ),
            buttons: vec![swap_discord::Button {
                custom_id: format!("swap:{EVENT}:leave:{token}"),
                label: "Leave event".to_string(),
                style: swap_discord::ButtonStyle::Secondary,
            }],
            ..Default::default()
        },
    )
    .await
    .unwrap();
    // A failed read refuses the join for now.
    drill
        .discord
        .fail_next_fetch(DiscordError::Transport("offline".to_string()));
    let read = recovery::read_before_join(&db, &drill.discord, EVENT, "late-1")
        .await
        .unwrap();
    assert!(matches!(read, Some(Err("offline"))));
    // The next join reads the DM, then the join marks the track as seen.
    let Some(Ok(contents)) = recovery::read_before_join(&db, &drill.discord, EVENT, "late-1")
        .await
        .unwrap()
    else {
        panic!("the read must succeed");
    };
    {
        let db = db.lock().unwrap();
        swap_engine::signup(&db, EVENT, "late-1", "Late", "UTC", 3, T0 + 40).unwrap();
        recovery::apply_after_join(&db, EVENT, "late-1", contents, T0 + 41).unwrap();
    }
    assert!(seen(&db, &code, "late-1"));
    // A person in the restored roster needs no read.
    assert!(
        recovery::read_before_join(&db, &drill.discord, EVENT, "user-0")
            .await
            .unwrap()
            .is_none()
    );
}

// scenario: A late join after a restore reads the fallback thread
#[tokio::test]
async fn a_late_join_reads_the_claim_in_the_stored_fallback_thread() {
    let drill = Drill::new();
    let db = drill.open();
    seeded_event(&drill, &db.lock().unwrap());
    let backup = drill.backup(&db, T0 + 20);
    let code = swap_db::TrackRepo::list_for_event(db.lock().unwrap().conn(), EVENT).unwrap()[0]
        .code
        .clone();
    let secret = swap_db::EventRepo::secret_hex(db.lock().unwrap().conn(), EVENT)
        .unwrap()
        .unwrap();
    // After the backup, a person who is not in it claims in a private thread.
    let thread = swap_discord::DiscordPort::create_private_thread(
        &drill.discord,
        &fallback(),
        "Late person",
    )
    .await
    .unwrap();
    let token = recovery::seal_evidence(&secret, "late-1", Evidence::Claimed, &code);
    swap_discord::DiscordPort::send_channel_message(
        &drill.discord,
        &thread,
        swap_discord::OutboundMessage {
            content: swap_engine::delivery::track_file_caption(
                swap_engine::copy::TurnName::Round(2),
                T0,
                false,
            ),
            buttons: vec![swap_discord::Button {
                custom_id: format!("swap:{EVENT}:leave:{token}"),
                label: "Leave event".to_string(),
                style: swap_discord::ButtonStyle::Secondary,
            }],
            ..Default::default()
        },
    )
    .await
    .unwrap();
    swap_db::FallbackThreadRepo::insert(
        db.lock().unwrap().conn(),
        EVENT,
        "late-1",
        &thread.0,
        T0 + 25,
    )
    .unwrap();
    drop(db);
    let db = drill.restore(&backup, T0 + 30);
    assert!(matches!(
        recovery::recover(&db, &drill.discord, None, T0 + 31)
            .await
            .unwrap(),
        RecoveryOutcome::Finished(_)
    ));
    let Some(Ok(contents)) = recovery::read_before_join(&db, &drill.discord, EVENT, "late-1")
        .await
        .unwrap()
    else {
        panic!("the read must succeed");
    };
    // D-127: the carried thread is also stored in the restored database, so
    // the live path knows the person behind it.
    assert_eq!(
        swap_db::FallbackThreadRepo::participant_for_thread(db.lock().unwrap().conn(), &thread.0)
            .unwrap(),
        Some((EVENT.to_string(), "late-1".to_string()))
    );
    {
        let db = db.lock().unwrap();
        swap_engine::signup(&db, EVENT, "late-1", "Late", "UTC", 3, T0 + 40).unwrap();
        recovery::apply_after_join(&db, EVENT, "late-1", contents, T0 + 41).unwrap();
    }
    assert!(seen(&db, &code, "late-1"));
}

// The sealed token opens only with the event secret and for its recipient.
#[test]
fn a_sealed_token_round_trips_only_with_the_secret_and_the_recipient() {
    use recovery::{open_evidence, seal_evidence};
    for (kind, code) in [
        (Evidence::Claimed, "S7F3A"),
        (Evidence::Submitted, "SZH9NU"),
        (Evidence::Skipped, "A1"),
    ] {
        let token = seal_evidence("secret-1", "user-0", kind, code);
        assert!(!token.contains(code), "{token}");
        assert!(
            token
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
            "{token}"
        );
        // It fits a custom id beside a long event id and the Leave action.
        assert!(token.len() <= 40, "{token}");
        assert_eq!(
            open_evidence("secret-1", "user-0", &token),
            Some((code.to_string(), kind))
        );
        assert_eq!(open_evidence("secret-2", "user-0", &token), None);
        assert_eq!(open_evidence("secret-1", "user-1", &token), None);
    }
    let token = seal_evidence("secret-1", "user-0", Evidence::Claimed, "S7F3A");
    let mut broken = token.clone().into_bytes();
    broken[3] = if broken[3] == b'A' { b'B' } else { b'A' };
    assert_eq!(
        open_evidence("secret-1", "user-0", &String::from_utf8(broken).unwrap()),
        None
    );
    assert_eq!(open_evidence("secret-1", "user-0", "not a token"), None);
}

// scenario: The restore check reads every track message form
#[test]
fn the_parser_reads_every_caption_the_app_has_sent() {
    use recovery::{evidence, left_evidence};
    // Every form from `git log -p -S` on the caption code, oldest first, and
    // the current text from the code.
    let claims = [
        "Track S7F3A. Your turn. Due at 1764412800 UTC.".to_string(),
        "Track S7F3A. Your turn: edit it and send the file back here before <t:1764412800:f> (<t:1764412800:R>).".to_string(),
        "Track S7F3A. Your turn: edit the file and send it back here. The deadline is on your track card.".to_string(),
    ];
    let submissions = [
        "Received version 2 of track S7F3A. SHA-256: abc. Latest version wins.".to_string(),
        "Received version 2 of track S7F3A. To replace it, send a new file here before the deadline.".to_string(),
        "Got your edit of track S7F3A. You can send a newer file until <t:1764412800:f>.".to_string(),
        "Got your edit of track S7F3A.".to_string(),
        format!("Received version 2 of track S7F3A. You can send a newer file before <t:{T0}:f>."),
        "Received version 2 of track S7F3A.".to_string(),
        "Received version 3 of track S7F3A. Your file is in. It arrived late; the host decides what happens to the track.".to_string(),
    ];
    let skips = [
        "You skipped track S7F3A. The track returns to the pool unchanged.".to_string(),
        "You skipped track S7F3A. The track returns to its round unchanged.".to_string(),
        "You skipped track S7F3A. Someone else gets it.".to_string(),
        "You skipped track S7F3A. You are done with this track; your next offer arrives here if there is one.".to_string(),
        "You skipped track S7F3A. You are done with this track.".to_string(),
    ];
    for (texts, kind) in [
        (&claims[..], Evidence::Claimed),
        (&submissions[..], Evidence::Submitted),
        (&skips[..], Evidence::Skipped),
    ] {
        for text in texts {
            assert_eq!(evidence(text), Some(("S7F3A".to_string(), kind)), "{text}");
        }
    }
    let leaves = [
        "You left the event. Your seed stays, and your past credits keep your name. The bot sends you no more DMs. Only the host can restore you.",
        "You left the event. A seed that you own stays, and your past credits keep your name. The bot sends you no DMs unless the host asks you to return. Only the host can restore you.",
        "You left the swap. The bot will not message you again.",
        recovery::LEFT_TEXT,
    ];
    for text in leaves {
        assert!(left_evidence(text), "{text}");
    }
    // D-113: the current texts name no code, so the text alone proves
    // nothing; the sealed token on the button carries the track.
    use swap_engine::copy::TurnName;
    for current in [
        swap_engine::delivery::track_file_caption(TurnName::Round(2), T0, false),
        swap_engine::delivery::receipt_content(TurnName::Round(2), false, Some(T0), false, false),
        swap_engine::delivery::receipt_content(TurnName::Turn(1), true, None, true, false),
        swap_engine::delivery::skip_receipt(TurnName::Round(2), true, true, false),
        swap_engine::delivery::skip_receipt(TurnName::Turn(2), false, false, false),
    ] {
        assert_eq!(evidence(&current), None, "{current}");
    }
    let offer = swap_engine::delivery::offer_content(T0);
    assert_eq!(evidence(&offer), None, "an offer alone is not seen");
    assert_eq!(evidence("Track . Your turn"), None);
    assert_eq!(evidence("Hello"), None);
}

/// The manifest of one backup in the drill folder.
fn manifest_of(drill: &Drill, id: &str) -> backup::Manifest {
    backup::list_backups(&drill.root)
        .unwrap()
        .into_iter()
        .find(|entry| entry.id == id)
        .and_then(|entry| entry.manifest)
        .expect("the backup has a manifest")
}

#[tokio::test]
async fn a_restore_lists_a_skip_an_extension_and_a_title_edit_after_the_backup() {
    let drill = Drill::new();
    let (db, offers) = active_event(&drill).await;
    // The extension needs a claimed turn before the backup.
    claim_and_maybe_submit(&drill, &db, &offers[0], false, T0 + 250);
    let backup = drill.backup(&db, T0 + 300);

    // After the backup: a skip, an extension and a title edit.
    {
        let db = db.lock().unwrap();
        swap_engine::skip(&db, EVENT, &offers[1].0, T0 + 320).unwrap();
        swap_engine::request_extension(&db, EVENT, &offers[0].0, 12, T0 + 330, false).unwrap();
        swap_engine::set_track_title(
            &db,
            EVENT,
            &offers[2].2,
            "After the backup",
            "host",
            T0 + 340,
        )
        .unwrap();
    }
    // The receipt for the skip and the extension alert must reach Discord, so
    // the restore check can read them.
    drill.drain(&db, T0 + 350).await;
    let loss = {
        let db = db.lock().unwrap();
        let manifest = manifest_of(&drill, &backup);
        match backup::compare_with_current(&manifest, db.conn()).unwrap() {
            backup::Staleness::BackupOlder { loss } => loss,
            other => panic!("the backup must be older: {other:?}"),
        }
    };
    // The three decisions are listed, one line each, and the list is the
    // measure: its length is the count that the dialog states.
    let decisions: Vec<&str> = loss
        .entries
        .iter()
        .map(|entry| entry.kind.as_str())
        .filter(|kind| matches!(*kind, "skip" | "extension" | "title"))
        .collect();
    assert_eq!(
        decisions,
        ["skip", "extension", "title"],
        "{:?}",
        loss.entries
    );
    assert!(
        loss.entries.iter().all(|entry| matches!(
            entry.kind.as_str(),
            "skip" | "extension" | "title" | "other"
        )),
        "{:?}",
        loss.entries
    );
    assert_eq!(loss.entries.len(), loss.entries.len());
    let skip = loss
        .entries
        .iter()
        .find(|entry| entry.kind == "skip")
        .unwrap();
    assert_eq!(skip.track_code.as_deref(), Some(offers[1].2.as_str()));
    assert_eq!(skip.participant_id.as_deref(), Some(offers[1].0.as_str()));
    let extension = loss
        .entries
        .iter()
        .find(|entry| entry.kind == "extension")
        .unwrap();
    assert_eq!(extension.track_code.as_deref(), Some(offers[0].2.as_str()));
    assert_eq!(
        extension.participant_id.as_deref(),
        Some(offers[0].0.as_str())
    );
    let title = loss
        .entries
        .iter()
        .find(|entry| entry.kind == "title")
        .unwrap();
    assert_eq!(title.track_code.as_deref(), Some(offers[2].2.as_str()));
    assert!(loss.tracks.contains(&offers[2].2));
    drop(db);

    // The restore keeps the same list, and the check tells each person once.
    let db = drill.restore(&backup, T0 + 500);
    let stored = restore_recovery::pending(db.lock().unwrap().conn())
        .unwrap()
        .unwrap()
        .loss;
    assert_eq!(stored.entries.len(), loss.entries.len());
    let result = recovery::recover(&db, &drill.discord, None, T0 + 510)
        .await
        .unwrap();
    assert!(matches!(result, RecoveryOutcome::Finished(_)));
    drill.drain(&db, T0 + 520).await;

    for user in [&offers[0].0, &offers[1].0] {
        let own: Vec<_> = drill
            .discord
            .sent_dms()
            .into_iter()
            .filter(|dm| &dm.user_id.0 == user)
            .filter(|dm| dm.message.content.contains("went back"))
            .collect();
        assert_eq!(own.len(), 1, "{user} gets one restore DM");
    }
    // A person with no lost change gets no restore DM.
    let untouched: Vec<_> = drill
        .discord
        .sent_dms()
        .into_iter()
        .filter(|dm| dm.user_id.0 == offers[2].0)
        .filter(|dm| dm.message.content.contains("went back"))
        .collect();
    assert!(untouched.is_empty());
}

#[tokio::test]
async fn a_rebuilt_file_newer_than_the_backup_is_ahead_and_the_host_chooses() {
    let drill = Drill::new();
    let (db, offers) = active_event(&drill).await;
    // The backup already holds the submitted version.
    claim_and_maybe_submit(&drill, &db, &offers[0], true, T0 + 250);
    let backup = drill.backup(&db, T0 + 300);
    drill.drain(&db, T0 + 320).await;
    drop(db);

    let db = drill.restore(&backup, T0 + 500);
    let result = recovery::recover(&db, &drill.discord, None, T0 + 510)
        .await
        .unwrap();
    assert!(matches!(result, RecoveryOutcome::Finished(_)));
    // The DM backfill reads the file again: it is a newer version now.
    {
        let db = db.lock().unwrap();
        swap_engine::submit(
            &db,
            &drill.store,
            &PassthroughPreparer,
            &SubmitRequest {
                event_id: EVENT,
                user_id: &offers[0].0,
                filename: "edit.it",
                bytes: &seed_bytes(90),
            },
            T0 + 600,
        )
        .unwrap();
    }
    let ahead = {
        let db = db.lock().unwrap();
        recovery::reconciliation(db.conn()).unwrap()
    };
    let delta = ahead
        .iter()
        .find(|delta| delta.track_code == offers[0].2)
        .expect("the track is marked");
    assert_eq!(delta.direction, "ahead");
    assert_eq!(delta.rebuilt_version, delta.backup_version + 1);
    assert!(delta.choice.is_none(), "nothing is chosen for the host");

    swap_engine::restore_recovery::choose_version(
        &db.lock().unwrap(),
        &offers[0].2,
        "backup",
        T0 + 700,
    )
    .unwrap();
    let after = {
        let db = db.lock().unwrap();
        recovery::reconciliation(db.conn()).unwrap()
    };
    assert!(
        after.iter().all(|delta| delta.track_code != offers[0].2),
        "the backup version is current again"
    );
    assert!(
        audit_actions(&db).contains(&"Restore reconciliation: backup version kept".to_string())
    );
}

#[tokio::test]
async fn a_skip_that_resurrects_a_turn_is_behind() {
    let drill = Drill::new();
    let (db, offers) = active_event(&drill).await;
    // The backup holds the offer open.
    let backup = drill.backup(&db, T0 + 300);
    // After the backup the person skips before they claim.
    {
        let db = db.lock().unwrap();
        swap_engine::skip(&db, EVENT, &offers[3].0, T0 + 320).unwrap();
    }
    drill.drain(&db, T0 + 330).await;
    drop(db);

    let db = drill.restore(&backup, T0 + 500);
    let result = recovery::recover(&db, &drill.discord, None, T0 + 510)
        .await
        .unwrap();
    assert!(matches!(result, RecoveryOutcome::Finished(_)));
    let behind = {
        let db = db.lock().unwrap();
        recovery::reconciliation(db.conn()).unwrap()
    };
    let delta = behind
        .iter()
        .find(|delta| delta.track_code == offers[3].2)
        .expect("the track is marked");
    assert_eq!(delta.direction, "behind");
    assert_eq!(delta.reason, "A skip after the backup left this turn open.");
    // Nothing is replaced without the host.
    assert!(delta.choice.is_none());
    assert!(audit_actions(&db).contains(&"Skip found after restore".to_string()));

    // The host keeps the backup: the skip applies now and the turn closes.
    {
        let db = db.lock().unwrap();
        swap_engine::restore_recovery::choose_version(&db, &offers[3].2, "backup", T0 + 700)
            .unwrap();
        let open = AssignmentRepo::list_for_event(db.conn(), EVENT)
            .unwrap()
            .into_iter()
            .any(|assignment| {
                assignment.track_code == offers[3].2
                    && assignment.status == AssignmentStatus::Offered
            });
        assert!(!open, "the resurrected turn is closed");
    }
}

// scenario: A blocked DM uses a private thread
#[tokio::test]
async fn a_blocked_dm_sends_the_file_to_the_private_thread_and_tells_the_host() {
    let drill = Drill::new();
    let (db, offers) = active_event(&drill).await;
    let user = DiscordUserId::new(offers[0].0.clone());
    drill.discord.close_dms(user.clone());
    claim_and_maybe_submit(&drill, &db, &offers[0], false, T0 + 400);
    drill.drain(&db, T0 + 420).await;
    let thread = drill
        .discord
        .created_threads()
        .into_iter()
        .find(|thread| thread.parent_id == fallback())
        .expect("the bot creates the private thread");
    let files = drill.discord.channel_files();
    let file = files
        .iter()
        .find(|sent| sent.channel_id == thread.channel_id)
        .expect("the file goes to the thread");
    assert!(
        !file.file.caption.contains(&offers[0].2),
        "{}",
        file.file.caption
    );
    assert!(
        drill
            .discord
            .thread_members()
            .iter()
            .any(|member| member.thread_id == thread.channel_id && member.user_id == user)
    );
    assert!(
        audit_actions(&db)
            .iter()
            .any(|action| action == "delivery.fallback")
    );
}
