//! The async queue start, its frozen windows, its stop, and a claimed miss
//! (MSW-279, MSW-280).

use swap_core::{AssignmentStatus, TrackState};
use swap_db::{AssignmentRepo, Db, PackRecord, PackRepo, SeenRepo, TrackRepo};
use swap_engine::{
    Effect, EngineError, EventSettings, JoinRequest, PassthroughPreparer, RoundLengthReason,
    async_coverage, claim, create_event_with_secret, dispatch_async_release, dispatch_async_wave,
    join_with_seed, lock_roster, open_seed_round, start_async_event, stop_async_event,
    tick_deadlines, update_event_settings,
};
use swap_files::BlobStore;

const EVENT: &str = "evt-async-start";
const SECRET: &str = "0000000000000000000000000000002c";
const T0: i64 = 1_000;
const T1: i64 = 2_000;
const T2: i64 = 2_100;
const T3: i64 = 2_200;
const DAY: i64 = 24 * 60 * 60;

struct Fixture {
    db: Db,
    store: BlobStore,
    _directory: tempfile::TempDir,
}

impl Fixture {
    /// A locked async roster in schedule review: the queue has not started.
    fn locked(people: usize, settings: EventSettings) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let db = Db::open(directory.path().join("swap.db")).unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        create_event_with_secret(&db, EVENT, "Async Swap", 42, &settings, Some(SECRET), T0)
            .unwrap();
        let blob = store.store(b"IMPMtest-pack").unwrap();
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
        for index in 0..people {
            let user_id = user(index);
            let bytes = seed_bytes(index as u8);
            join_with_seed(
                &db,
                &store,
                &PassthroughPreparer,
                &JoinRequest {
                    event_id: EVENT,
                    user_id: &user_id,
                    display_name: &format!("User {index}"),
                    timezone: "Europe/Stockholm",
                    max_handoffs: 20,
                    filename: "seed.it",
                    bytes: &bytes,
                },
                T0,
            )
            .unwrap();
        }
        lock_roster(&db, EVENT, T1).unwrap();
        Self {
            db,
            store,
            _directory: directory,
        }
    }

    /// A started async queue. The start dispatches the first wave.
    fn started(people: usize, settings: EventSettings) -> Self {
        let fixture = Self::locked(people, settings);
        start_async_event(&fixture.db, EVENT, T2).unwrap();
        fixture
    }

    fn active(&self) -> Vec<swap_db::AssignmentRecord> {
        AssignmentRepo::list_active(self.db.conn(), EVENT).unwrap()
    }
}

fn user(index: usize) -> String {
    format!("user-{index:02}")
}

fn seed_bytes(tag: u8) -> Vec<u8> {
    let mut bytes = b"IMPM".to_vec();
    bytes.push(tag);
    bytes.resize(64, tag);
    bytes
}

fn async_settings() -> EventSettings {
    EventSettings {
        mode: swap_engine::Mode::Async,
        handoff_policy: Some("Flexible".to_string()),
        // No cooldown or pause, so one tick can empty the queue.
        ..EventSettings::default()
    }
}

// scenario: The host starts and stops the queue explicitly
#[test]
fn the_start_dispatches_the_first_wave() {
    let fixture = Fixture::locked(3, async_settings());
    let wave = start_async_event(&fixture.db, EVENT, T2).unwrap();
    assert_eq!(wave.offers, 3, "the start sends one offer for each track");
    assert!(
        wave.effects
            .iter()
            .all(|effect| matches!(effect, Effect::Offer { .. })),
        "the first wave offers tracks: {:?}",
        wave.effects
    );
    let active = fixture.active();
    assert_eq!(active.len(), 3);
    assert!(
        active
            .iter()
            .all(|assignment| assignment.status == AssignmentStatus::Offered),
        "the offers wait for a claim"
    );
}

// scenario: The host starts and stops the queue explicitly
#[test]
fn the_edit_window_is_frozen_after_the_start() {
    let fixture = Fixture::locked(3, async_settings());
    let mut longer = async_settings();
    longer.round_window_secs = 48 * 60 * 60;
    // Before the start the host can still set the edit window.
    update_event_settings(
        &fixture.db,
        EVENT,
        "Async Swap",
        &longer,
        "Host",
        RoundLengthReason::GroupNeedsTime,
        T3,
    )
    .unwrap();

    start_async_event(&fixture.db, EVENT, T2).unwrap();
    let mut later = longer.clone();
    later.round_window_secs = 72 * 60 * 60;
    let error = update_event_settings(
        &fixture.db,
        EVENT,
        "Async Swap",
        &later,
        "Host",
        RoundLengthReason::GroupNeedsTime,
        T3,
    )
    .unwrap_err();
    assert!(matches!(error, EngineError::AsyncWindowLocked));
    assert_eq!(
        error.to_string(),
        "The async claim and edit windows lock when the queue starts. Extend one offer to give a participant more time."
    );
}

// scenario: The host starts and stops the queue explicitly
#[test]
fn the_stop_freezes_further_dispatch() {
    let fixture = Fixture::started(4, async_settings());
    // The start wave expires, so four ready people wait for the queue.
    tick_deadlines(&fixture.db, T2 + DAY + 1).unwrap();
    assert!(fixture.active().is_empty());

    stop_async_event(&fixture.db, EVENT, T3).unwrap();
    assert!(matches!(
        dispatch_async_wave(&fixture.db, EVENT, T3).unwrap_err(),
        EngineError::AsyncQueueStopped
    ));
    let release = dispatch_async_release(&fixture.db, EVENT, 86_460).unwrap();
    assert_eq!(release.offers, 0, "a stopped queue sends no wave");
    assert!(fixture.active().is_empty(), "the stop sends no offer");
}

// scenario: An async claimed deadline miss counts as seen
#[test]
fn a_claimed_miss_marks_the_pair_and_returns_the_track() {
    let fixture = Fixture::started(3, async_settings());
    let offer = fixture
        .active()
        .into_iter()
        .find(|assignment| assignment.participant_id == user(0))
        .expect("the first wave offers user 0 a track");
    let track = offer.track_code.clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &offer.id,
        &offer.participant_id,
        T2 + 60,
    )
    .unwrap();
    // The claim moves the deadline to the end of the edit window.
    let due = AssignmentRepo::get(fixture.db.conn(), &offer.id)
        .unwrap()
        .unwrap()
        .due_at
        .expect("the claim sets the edit deadline");

    let report = tick_deadlines(&fixture.db, due).unwrap();
    assert_eq!(report.missed_edits, 1, "the tick resolves the claimed miss");
    // The queue moves the track itself, so the DM never says the host decides.
    let queued: Vec<String> = swap_db::DeliveryRepo::pending(fixture.db.conn(), 500)
        .unwrap()
        .into_iter()
        .map(|record| String::from_utf8_lossy(&record.payload).into_owned())
        .collect();
    assert!(
        queued
            .iter()
            .any(|payload| payload.contains("the queue offers it to the next person")),
        "{queued:?}"
    );
    assert!(
        !queued
            .iter()
            .any(|payload| payload.contains("The host decides"))
    );

    assert!(
        SeenRepo::has(fixture.db.conn(), EVENT, &track, &user(0)).unwrap(),
        "a claimed miss counts as seen"
    );
    let row = AssignmentRepo::get(fixture.db.conn(), &offer.id)
        .unwrap()
        .unwrap();
    assert_eq!(row.status, AssignmentStatus::SkippedAfterClaim);
    assert_eq!(
        TrackRepo::get(fixture.db.conn(), EVENT, &track)
            .unwrap()
            .unwrap()
            .state,
        TrackState::AwaitingHandoff,
        "the track returns to the pool"
    );

    let coverage = async_coverage(&fixture.db, EVENT).unwrap();
    assert_eq!(coverage.missed_edits, 1, "the gap report names the miss");
    assert_eq!(
        coverage.exposed_pairs, 1,
        "the claimed miss is counted as one exposed pair"
    );

    // The next wave hands the track to another person.
    let wave = dispatch_async_wave(&fixture.db, EVENT, due + 1).unwrap();
    let next = fixture
        .active()
        .into_iter()
        .find(|assignment| assignment.track_code == track)
        .expect("the track is offered again");
    assert_ne!(next.participant_id, user(0), "the pair is never repeated");
    assert_eq!(next.status, AssignmentStatus::Offered);
    assert!(wave.offers >= 1);
}

// The host's next call for an async queue must name a batch that would send
// something. Right after the start, every ready person holds an offer, so a
// batch sent then makes no offer. The preview runs the real batch and rolls it
// back, so its count is the batch's count and it changes nothing.
// TODO(scenario): The queue asks the host to send a batch only when it would send an offer (proposal pending approval)
#[test]
fn the_wave_preview_counts_the_batch_and_changes_nothing() {
    use swap_db::DeliveryRepo;
    use swap_engine::async_wave_preview;

    let fixture = Fixture::locked(3, async_settings());
    // Before the start, no batch can go out.
    assert!(async_wave_preview(&fixture.db, EVENT, T2).is_err());
    start_async_event(&fixture.db, EVENT, T2).unwrap();
    // The start sent the first batch: a batch now would send nothing.
    assert_eq!(async_wave_preview(&fixture.db, EVENT, T3).unwrap(), 0);

    // Two people submit. Each track they free is one that the other has not
    // seen, so an offer can go out. The preview counts it and leaves the
    // queue as it was.
    for (index, turn) in fixture.active().into_iter().take(2).enumerate() {
        claim(
            &fixture.db,
            &fixture.store,
            EVENT,
            &turn.id,
            &turn.participant_id,
            T3,
        )
        .unwrap();
        swap_engine::submit(
            &fixture.db,
            &fixture.store,
            &PassthroughPreparer,
            &swap_engine::SubmitRequest {
                event_id: EVENT,
                user_id: &turn.participant_id,
                filename: "edit.it",
                bytes: &seed_bytes(90 + index as u8),
            },
            T3 + 10,
        )
        .unwrap();
    }
    let active_before = fixture.active().len();
    let outbox_before = DeliveryRepo::count_pending(fixture.db.conn()).unwrap();
    let preview = async_wave_preview(&fixture.db, EVENT, T3 + 20).unwrap();
    assert!(preview >= 1, "a person who submitted is ready: {preview}");
    assert_eq!(fixture.active().len(), active_before, "no offer was made");
    assert_eq!(
        DeliveryRepo::count_pending(fixture.db.conn()).unwrap(),
        outbox_before,
        "no message was queued"
    );
    // The real batch sends what the preview counted.
    let sent = dispatch_async_wave(&fixture.db, EVENT, T3 + 20).unwrap();
    assert_eq!(sent.offers, preview);

    // A stopped queue sends no batch, so the preview counts none.
    stop_async_event(&fixture.db, EVENT, T3 + 30).unwrap();
    assert_eq!(async_wave_preview(&fixture.db, EVENT, T3 + 40).unwrap(), 0);
}
