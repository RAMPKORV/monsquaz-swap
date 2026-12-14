//! The queue start, its frozen windows, its stop, and a claimed miss
//! (MSW-279, MSW-280).

use swap_core::{AssignmentStatus, TrackState};
use swap_db::{
    AssignmentRepo, Db, DeliveryRepo, EventRepo, PackRecord, PackRepo, SeenRepo, TrackRepo,
};
use swap_discord::FakeDiscord;
use swap_engine::{
    Effect, EngineError, EventSettings, JoinRequest, PassthroughPreparer, RoundLengthReason, claim,
    create_event_with_secret, dispatch_pending, dispatch_queue_release, dispatch_queue_wave,
    join_with_seed, link_accounts, lock_roster, next_queue_release, open_decisions,
    open_seed_round, pause_event, queue_coverage, queue_done, queue_phase, queue_title_deadline,
    queue_title_window_passed, queue_tracks_out, resume_event, reveal,
    set_track_title_for_user_on_track, start_queue_event, status_post_text, stop_queue_event,
    submit, tick_deadlines, title_candidates, titles_waiting, update_event_settings,
};
use swap_files::BlobStore;

const EVENT: &str = "evt-queue-start";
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
    /// A locked queue roster in schedule review: the queue has not started.
    fn locked(people: usize, settings: EventSettings) -> Self {
        let fixture = Self::signup(people, settings);
        lock_roster(&fixture.db, EVENT, T1).unwrap();
        fixture
    }

    /// An open signup with the seeds and no roster lock: a paused signup is
    /// still not a started queue (D-126).
    fn signup(people: usize, settings: EventSettings) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let db = Db::open(directory.path().join("swap.db")).unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        create_event_with_secret(&db, EVENT, "Queue Swap", 42, &settings, Some(SECRET), T0)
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
        swap_db::MetaRepo::set(db.conn(), "host.current_event", EVENT).unwrap();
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
        Self {
            db,
            store,
            _directory: directory,
        }
    }

    /// A started queue. The start dispatches the first wave.
    fn started(people: usize, settings: EventSettings) -> Self {
        let fixture = Self::locked(people, settings);
        start_queue_event(&fixture.db, EVENT, T2).unwrap();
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

fn queue_settings() -> EventSettings {
    EventSettings {
        mode: swap_engine::Mode::Queue,
        handoff_policy: Some("Flexible".to_string()),
        // No cooldown or pause, so one tick can empty the queue.
        ..EventSettings::default()
    }
}

// scenario: The host starts and stops the queue explicitly
#[test]
fn the_start_dispatches_the_first_wave() {
    let fixture = Fixture::locked(3, queue_settings());
    let wave = start_queue_event(&fixture.db, EVENT, T2).unwrap();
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

// D-122: the queue has no expected-tracks number. A seeded person who left
// does not block the start; their track still goes round.
// scenario: The queue starts with the tracks that arrived
#[test]
fn a_seeded_person_who_left_does_not_block_the_start() {
    let fixture = Fixture::locked(4, queue_settings());
    swap_engine::leave_event(
        &fixture.db,
        EVENT,
        &user(3),
        swap_engine::LeaveActor::Participant,
        T1 + 1,
    )
    .unwrap();
    let wave = start_queue_event(&fixture.db, EVENT, T2).unwrap();
    assert_eq!(wave.offers, 3);
    // An old event with the removed setting still reads and starts.
    let old = serde_json::json!({ "mode": "async", "async_expected_songs": 10 });
    let settings: EventSettings = serde_json::from_value(old).unwrap();
    assert!(
        !serde_json::to_string(&settings)
            .unwrap()
            .contains("expected")
    );
}

// D-122: a participant with no track is the one case that blocks the start.
// The error names the person and the way out, in plain words.
// scenario: The queue starts with the tracks that arrived
#[test]
fn a_participant_without_a_track_blocks_the_start_with_a_way_out() {
    let fixture = Fixture::locked(3, queue_settings());
    swap_db::ParticipantRepo::upsert(
        fixture.db.conn(),
        &swap_db::ParticipantRecord {
            event_id: EVENT.to_string(),
            user_id: "user-77".to_string(),
            display_name: "Kwame".to_string(),
            role: swap_core::Role::Participant,
            membership: swap_core::Membership::Active,
            readiness: swap_core::Readiness::Ready,
            timezone: "Europe/Stockholm".to_string(),
            max_handoffs: 20,
            created_at: T1,
            updated_at: T1,
        },
    )
    .unwrap();
    let refused = start_queue_event(&fixture.db, EVENT, T2).unwrap_err();
    assert!(
        matches!(refused, EngineError::QueueTargetMismatch { .. }),
        "{refused:?}"
    );
    let text = refused.to_string();
    assert_eq!(
        text,
        "Kwame has no track. Remove them in People, or reopen joining so that they can send one. Then start the queue."
    );
    assert!(!text.contains("Some("), "{text}");
}

// scenario: The host sees the next batch that has not gone out
#[test]
fn the_next_batch_counts_the_batches_that_went_out() {
    let fixture = Fixture::started(3, queue_settings());
    // The start sent batch 1, so the next batch is batch 2.
    let next = next_queue_release(&fixture.db, EVENT, T3).unwrap();
    assert_eq!(next.batch, 2);
    // The release at the next release time sends batch 2.
    dispatch_queue_release(&fixture.db, EVENT, next.next_at).unwrap();
    let after = next_queue_release(&fixture.db, EVENT, next.next_at + 1).unwrap();
    assert_eq!(after.batch, 3);
    let audit = swap_db::AuditRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let release = audit
        .iter()
        .find(|entry| entry.action == "Async release batch")
        .expect("the release is audited");
    assert_eq!(release.subject.as_deref(), Some("Batch 2"));
}

// scenario: The host starts and stops the queue explicitly
#[test]
fn the_edit_window_is_frozen_after_the_start() {
    let fixture = Fixture::locked(3, queue_settings());
    let mut longer = queue_settings();
    longer.round_window_secs = 48 * 60 * 60;
    // Before the start the host can still set the edit window.
    update_event_settings(
        &fixture.db,
        EVENT,
        "Queue Swap",
        &longer,
        "Host",
        RoundLengthReason::GroupNeedsTime,
        T3,
    )
    .unwrap();

    start_queue_event(&fixture.db, EVENT, T2).unwrap();
    let mut later = longer.clone();
    later.round_window_secs = 72 * 60 * 60;
    let error = update_event_settings(
        &fixture.db,
        EVENT,
        "Queue Swap",
        &later,
        "Host",
        RoundLengthReason::GroupNeedsTime,
        T3,
    )
    .unwrap_err();
    assert!(matches!(error, EngineError::QueueWindowLocked));
    assert_eq!(
        error.to_string(),
        "The queue claim and edit windows lock when the queue starts. Extend one offer to give a participant more time."
    );
}

// scenario: The host starts and stops the queue explicitly
#[test]
fn the_stop_freezes_further_dispatch() {
    let fixture = Fixture::started(4, queue_settings());
    // The start wave expires, so four ready people wait for the queue.
    tick_deadlines(&fixture.db, T2 + DAY + 1).unwrap();
    assert!(fixture.active().is_empty());

    stop_queue_event(&fixture.db, EVENT, T3).unwrap();
    assert!(matches!(
        dispatch_queue_wave(&fixture.db, EVENT, T3).unwrap_err(),
        EngineError::QueueStopped
    ));
    let release = dispatch_queue_release(&fixture.db, EVENT, 86_460).unwrap();
    assert_eq!(release.offers, 0, "a stopped queue sends no wave");
    assert!(fixture.active().is_empty(), "the stop sends no offer");
}

// scenario: The host stops the queue and reports what it stops
#[test]
fn the_stop_reports_the_open_turns_and_starts_the_title_round() {
    let fixture = Fixture::started(4, queue_settings());
    let turn = fixture
        .active()
        .into_iter()
        .find(|assignment| assignment.participant_id == user(0))
        .expect("the first wave offers user 0 a track");
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &turn.id,
        &turn.participant_id,
        T2 + 60,
    )
    .unwrap();
    submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &swap_engine::SubmitRequest {
            event_id: EVENT,
            user_id: &turn.participant_id,
            filename: "edit.it",
            bytes: &seed_bytes(40),
        },
        T2 + 120,
    )
    .unwrap();
    let open_before = fixture.active().len();
    let stop = stop_queue_event(&fixture.db, EVENT, T3).unwrap();
    assert!(!stop.already_stopped);
    assert_eq!(stop.open_turns, open_before);
    assert!(
        stop.tracks_out >= 1,
        "the stop reports the tracks still out"
    );
    assert_eq!(stop.titles_asked, 1, "the final editor is asked once");
    assert!(stop.title_due_at.is_some());
    assert_eq!(
        queue_phase(&fixture.db, EVENT, T3).unwrap(),
        swap_engine::QueuePhase::Stopped
    );
    assert!(
        !stop.effects.iter().any(|effect| matches!(
            effect,
            Effect::Dm { user_id, content, .. }
                if user_id == &turn.participant_id && content.contains("The host stopped the queue")
        )),
        "a submitted turn is not an open turn"
    );
    assert!(
        stop.effects
            .iter()
            .filter(|effect| matches!(effect, Effect::Dm { .. }))
            .count()
            == open_before,
        "one stop DM for each open turn"
    );
    assert!(stop.effects.iter().any(|effect| matches!(
        effect,
        Effect::Prompt { user_id, content, .. }
            if user_id == &turn.participant_id && content.contains("Name the track")
    )));
    assert_eq!(
        queue_title_deadline(&fixture.db, EVENT).unwrap(),
        stop.title_due_at
    );
    // A second stop changes nothing and sends no second message.
    let again = stop_queue_event(&fixture.db, EVENT, T3 + 10).unwrap();
    assert!(again.already_stopped);
    assert!(again.effects.is_empty());
    // The status post reports the truth.
    let post = status_post_text(&fixture.db, EVENT, T3).unwrap().unwrap();
    assert!(post.contains("Queue stopped"), "{post}");
}

// scenario: A queue with the open schedule shows who edited what so far
#[test]
fn the_open_schedule_shows_the_queue_history() {
    let settings = EventSettings {
        mode: swap_engine::Mode::Queue,
        schedule_visibility: Some("Open".to_string()),
        ..queue_settings()
    };
    let fixture = Fixture::started(3, settings);
    let turn = fixture
        .active()
        .into_iter()
        .find(|assignment| assignment.participant_id == user(0))
        .expect("the start wave offers user 0 a track");
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &turn.id,
        &turn.participant_id,
        T2 + 60,
    )
    .unwrap();
    submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &swap_engine::SubmitRequest {
            event_id: EVENT,
            user_id: &turn.participant_id,
            filename: "edit.it",
            bytes: &seed_bytes(70),
        },
        T2 + 120,
    )
    .unwrap();
    let view = swap_engine::participant_schedule(&fixture.db, EVENT, &user(1), T2 + 130).unwrap();
    let history = view.queue_history.clone().expect("the open queue history");
    assert_eq!(history.len(), 3, "one line for each track");
    let edited: Vec<_> = history
        .iter()
        .filter(|track| !track.editors.is_empty())
        .collect();
    assert_eq!(edited.len(), 1);
    assert_eq!(edited[0].editors, vec!["User 0".to_string()]);
}

// scenario: A paused queue is not done
#[test]
fn a_paused_queue_is_not_done() {
    let fixture = Fixture::started(2, queue_settings());
    for index in 0..2 {
        swap_engine::set_participant_ready(&fixture.db, EVENT, &user(index), false, T2 + 30)
            .unwrap();
    }
    tick_deadlines(&fixture.db, T2 + DAY + 1).unwrap();
    assert!(fixture.active().is_empty());
    assert!(!queue_done(&fixture.db, EVENT, T2 + DAY + 2).unwrap());
    assert_eq!(
        queue_phase(&fixture.db, EVENT, T2 + DAY + 2).unwrap(),
        swap_engine::QueuePhase::Running
    );
}

// D-126/R9-3: a paused queue whose turns are all resolved can publish. A
// finished queue keeps its tracks Submitted, so the done check uses the same
// no-wave preview as the active queue (R10-1).
// scenario: A paused settled queue is done
#[test]
fn a_paused_settled_queue_is_done() {
    let settings = EventSettings {
        mode: swap_engine::Mode::Queue,
        queue_claims_per_participant: Some(1),
        ..queue_settings()
    };
    let fixture = Fixture::started(2, settings);
    let offers = fixture.active();
    assert_eq!(offers.len(), 2, "each person gets one offer");
    for (index, turn) in offers.iter().enumerate() {
        claim(
            &fixture.db,
            &fixture.store,
            EVENT,
            &turn.id,
            &turn.participant_id,
            T2 + 60,
        )
        .unwrap();
        submit(
            &fixture.db,
            &fixture.store,
            &PassthroughPreparer,
            &swap_engine::SubmitRequest {
                event_id: EVENT,
                user_id: &turn.participant_id,
                filename: "edit.it",
                bytes: &seed_bytes(150 + index as u8),
            },
            T2 + 120,
        )
        .unwrap();
    }
    assert!(fixture.active().is_empty());
    assert!(
        queue_done(&fixture.db, EVENT, T2 + 130).unwrap(),
        "the queue is done before the pause"
    );
    pause_event(&fixture.db, EVENT, T2 + 140).unwrap();
    assert!(
        queue_done(&fixture.db, EVENT, T2 + 150).unwrap(),
        "every turn is resolved and no wave can offer a track"
    );
    assert_eq!(
        queue_phase(&fixture.db, EVENT, T2 + 150).unwrap(),
        swap_engine::QueuePhase::Done
    );
    reveal(&fixture.db, EVENT, T2 + 160).expect("the settled pause can publish");
}

// R11: a paused finished queue opens its title round on the next tick, so the
// final editors are asked even though the other deadline work waits.
// scenario: A paused finished queue asks its final editors for a title
#[test]
fn a_paused_finished_queue_asks_for_titles() {
    let settings = EventSettings {
        mode: swap_engine::Mode::Queue,
        queue_claims_per_participant: Some(1),
        ..queue_settings()
    };
    let fixture = Fixture::started(2, settings);
    let offers = fixture.active();
    assert_eq!(offers.len(), 2, "each person gets one offer");
    for (index, turn) in offers.iter().enumerate() {
        claim(
            &fixture.db,
            &fixture.store,
            EVENT,
            &turn.id,
            &turn.participant_id,
            T2 + 60,
        )
        .unwrap();
        submit(
            &fixture.db,
            &fixture.store,
            &PassthroughPreparer,
            &swap_engine::SubmitRequest {
                event_id: EVENT,
                user_id: &turn.participant_id,
                filename: "edit.it",
                bytes: &seed_bytes(170 + index as u8),
            },
            T2 + 120,
        )
        .unwrap();
    }
    pause_event(&fixture.db, EVENT, T2 + 140).unwrap();
    assert_eq!(
        queue_title_deadline(&fixture.db, EVENT).unwrap(),
        Some(T2 + 140 + DAY),
        "the pause opens the title round"
    );
    let asks = DeliveryRepo::pending(fixture.db.conn(), 100)
        .unwrap()
        .iter()
        .filter(|row| row.kind == "prompt")
        .count();
    assert_eq!(asks, 2, "both final editors are asked before any tick");
    reveal(&fixture.db, EVENT, T2 + 150).expect("the host can publish at once");
}

// R13: a reveal before the worker drains cancels the queued title asks, so
// nobody gets a dead "Name the track" button.
// scenario: A reveal cancels queued title asks
#[tokio::test]
async fn a_reveal_cancels_queued_title_asks() {
    let settings = EventSettings {
        mode: swap_engine::Mode::Queue,
        queue_claims_per_participant: Some(1),
        ..queue_settings()
    };
    let fixture = Fixture::started(2, settings);
    let offers = fixture.active();
    assert_eq!(offers.len(), 2, "each person gets one offer");
    for (index, turn) in offers.iter().enumerate() {
        claim(
            &fixture.db,
            &fixture.store,
            EVENT,
            &turn.id,
            &turn.participant_id,
            T2 + 60,
        )
        .unwrap();
        submit(
            &fixture.db,
            &fixture.store,
            &PassthroughPreparer,
            &swap_engine::SubmitRequest {
                event_id: EVENT,
                user_id: &turn.participant_id,
                filename: "edit.it",
                bytes: &seed_bytes(180 + index as u8),
            },
            T2 + 120,
        )
        .unwrap();
    }
    pause_event(&fixture.db, EVENT, T2 + 140).unwrap();
    let asks = DeliveryRepo::pending(fixture.db.conn(), 100)
        .unwrap()
        .iter()
        .filter(|row| row.kind == "prompt")
        .count();
    assert_eq!(asks, 2, "the pause queues both title asks");
    reveal(&fixture.db, EVENT, T2 + 150).expect("the settled pause can publish");
    let left = DeliveryRepo::pending(fixture.db.conn(), 100)
        .unwrap()
        .iter()
        .filter(|row| row.kind == "prompt")
        .count();
    assert_eq!(left, 0, "the reveal cancels the queued title asks");
    let discord = FakeDiscord::new();
    dispatch_pending(&fixture.db, &fixture.store, &discord, T2 + 160, 100)
        .await
        .unwrap();
    let sent = discord.sent_dms();
    assert!(
        sent.iter()
            .all(|sent| !sent.message.content.contains("Name the track")),
        "no title ask is sent: {sent:?}"
    );
    assert!(
        sent.iter().all(|sent| {
            !sent.message.content.contains("Name the track")
                || sent
                    .message
                    .buttons
                    .iter()
                    .all(|button| !button.custom_id.contains(":title:"))
        }),
        "no title-ask button remains: {sent:?}"
    );
}

// D-126/R9-3: a seed-only signup has no queue to stop. A stop there would
// mark it done and reveal an album with no turns.
// scenario: A seed-only signup cannot be stopped
#[test]
fn a_seed_only_signup_cannot_be_stopped() {
    let fixture = Fixture::signup(2, queue_settings());
    pause_event(&fixture.db, EVENT, T2).unwrap();
    assert!(matches!(
        stop_queue_event(&fixture.db, EVENT, T2 + 10),
        Err(EngineError::QueueNotStarted)
    ));
    assert!(!queue_done(&fixture.db, EVENT, T2 + 10).unwrap());
    assert!(matches!(
        reveal(&fixture.db, EVENT, T2 + 10),
        Err(EngineError::QueueNotDone { .. })
    ));
}

// scenario: A finished queue asks its final editors for a title
#[test]
fn a_finished_queue_starts_the_title_round_once() {
    let settings = EventSettings {
        mode: swap_engine::Mode::Queue,
        queue_claims_per_participant: Some(1),
        ..EventSettings::default()
    };
    let fixture = Fixture::started(2, settings);
    let offers = fixture.active();
    assert_eq!(offers.len(), 2, "each person gets one offer");
    for (index, turn) in offers.iter().enumerate() {
        claim(
            &fixture.db,
            &fixture.store,
            EVENT,
            &turn.id,
            &turn.participant_id,
            T2 + 60,
        )
        .unwrap();
        submit(
            &fixture.db,
            &fixture.store,
            &PassthroughPreparer,
            &swap_engine::SubmitRequest {
                event_id: EVENT,
                user_id: &turn.participant_id,
                filename: "edit.it",
                bytes: &seed_bytes(60 + index as u8),
            },
            T2 + 120,
        )
        .unwrap();
    }
    assert!(fixture.active().is_empty());
    assert!(queue_done(&fixture.db, EVENT, T2 + 130).unwrap());
    let report = tick_deadlines(&fixture.db, T2 + 140).unwrap();
    assert_eq!(report.titles_asked, 2, "both final editors are asked");
    assert_eq!(
        queue_phase(&fixture.db, EVENT, T2 + 140).unwrap(),
        swap_engine::QueuePhase::Done
    );
    let post = status_post_text(&fixture.db, EVENT, T2 + 140)
        .unwrap()
        .unwrap();
    assert!(post.contains("Queue finished"), "{post}");
    // A second tick sends no second ask.
    let again = tick_deadlines(&fixture.db, T2 + 150).unwrap();
    assert_eq!(again.titles_asked, 0);
}

// scenario: The final editor names a queue track and can correct it until the reveal
// scenario: A final editor changes a title until the reveal
#[test]
fn a_queue_title_is_editable_and_audited() {
    let fixture = Fixture::started(3, queue_settings());
    let turn = fixture
        .active()
        .into_iter()
        .find(|assignment| assignment.participant_id == user(0))
        .expect("the first wave offers user 0 a track");
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &turn.id,
        &turn.participant_id,
        T2 + 60,
    )
    .unwrap();
    submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &swap_engine::SubmitRequest {
            event_id: EVENT,
            user_id: &turn.participant_id,
            filename: "edit.it",
            bytes: &seed_bytes(50),
        },
        T2 + 120,
    )
    .unwrap();
    // Before the stop, a queue title is not open.
    assert!(matches!(
        set_track_title_for_user_on_track(
            &fixture.db,
            EVENT,
            &turn.participant_id,
            Some(&turn.track_code),
            "Too Soon",
            T2 + 130,
        ),
        Err(EngineError::QueueTitlesNotOpen)
    ));
    stop_queue_event(&fixture.db, EVENT, T3).unwrap();
    let first = set_track_title_for_user_on_track(
        &fixture.db,
        EVENT,
        &turn.participant_id,
        Some(&turn.track_code),
        "First Name",
        T3 + 10,
    )
    .unwrap();
    assert_eq!(first.set_by, turn.participant_id);
    let second = set_track_title_for_user_on_track(
        &fixture.db,
        EVENT,
        &turn.participant_id,
        Some(&turn.track_code),
        "Second Name",
        T3 + 20,
    )
    .unwrap();
    assert_eq!(second.title, "Second Name");
    let audit = swap_db::AuditRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    assert!(audit.iter().any(|entry| {
        entry.action == "Track title changed" && entry.detail_json.contains("First Name")
    }));
    let (waiting, holds_final) = titles_waiting(&fixture.db, EVENT, &turn.participant_id).unwrap();
    assert!(waiting.is_empty() && holds_final);
    let (candidates, _) = title_candidates(&fixture.db, EVENT, &turn.participant_id).unwrap();
    assert!(candidates.contains(&turn.track_code));
    // A person who never edited the track cannot name it.
    let other = fixture
        .active()
        .into_iter()
        .map(|assignment| assignment.participant_id)
        .find(|participant| participant != &turn.participant_id)
        .unwrap();
    assert!(matches!(
        set_track_title_for_user_on_track(
            &fixture.db,
            EVENT,
            &other,
            Some(&turn.track_code),
            "Not Mine",
            T3 + 30,
        ),
        Err(EngineError::NotTitleHolder)
    ));
}

// scenario: With auto-skip on, a queue deadline miss returns the track after the grace
// scenario: With auto-skip on, the overdue message says when the bot skips
#[test]
fn a_claimed_miss_marks_the_pair_and_returns_the_track() {
    let fixture = Fixture::started(
        3,
        EventSettings {
            auto_skip_grace_hours: Some(2),
            ..queue_settings()
        },
    );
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

    // During the grace the turn is overdue and the host can decide.
    let report = tick_deadlines(&fixture.db, due).unwrap();
    // S6: the overdue DM says when the bot skips the turn.
    let skip_at = due + 2 * 60 * 60;
    let overdue: Vec<String> = swap_db::DeliveryRepo::pending(fixture.db.conn(), 500)
        .unwrap()
        .into_iter()
        .map(|record| String::from_utf8_lossy(&record.payload).into_owned())
        .collect();
    assert!(
        overdue.iter().any(|payload| payload.contains(&format!(
            "If no file arrives by <t:{skip_at}:F>, the bot skips this turn."
        ))),
        "{overdue:?}"
    );
    assert_eq!(report.missed_edits, 0, "the grace holds the track");
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &offer.id)
            .unwrap()
            .unwrap()
            .status,
        AssignmentStatus::Overdue
    );
    assert_eq!(open_decisions(&fixture.db, EVENT).unwrap().len(), 1);

    let due = due + 2 * 60 * 60;
    let report = tick_deadlines(&fixture.db, due).unwrap();
    assert_eq!(report.missed_edits, 1, "the tick resolves the claimed miss");
    assert!(
        open_decisions(&fixture.db, EVENT).unwrap().is_empty(),
        "the auto-skip closes the host decision"
    );
    // The queue moves the track itself, so the DM never says the host decides.
    let queued: Vec<String> = swap_db::DeliveryRepo::pending(fixture.db.conn(), 500)
        .unwrap()
        .into_iter()
        .map(|record| String::from_utf8_lossy(&record.payload).into_owned())
        .collect();
    assert!(
        queued.iter().any(|payload| payload
            .contains("Your time on your turn 1 ran out, so the track goes to someone else.")),
        "{queued:?}"
    );
    assert!(
        !queued
            .iter()
            .any(|payload| payload.contains("The host decides"))
    );
    assert!(
        queued
            .iter()
            .any(|payload| payload.contains("as your auto-skip setting says")),
        "the host hears that the auto-skip moved the track: {queued:?}"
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

    let coverage = queue_coverage(&fixture.db, EVENT).unwrap();
    assert_eq!(coverage.missed_edits, 1, "the gap report names the miss");
    assert_eq!(
        coverage.exposed_pairs, 1,
        "the claimed miss is counted as one exposed pair"
    );

    // The next wave hands the track to another person.
    let wave = dispatch_queue_wave(&fixture.db, EVENT, due + 1).unwrap();
    let next = fixture
        .active()
        .into_iter()
        .find(|assignment| assignment.track_code == track)
        .expect("the track is offered again");
    assert_ne!(next.participant_id, user(0), "the pair is never repeated");
    assert_eq!(next.status, AssignmentStatus::Offered);
    assert!(wave.offers >= 1);
}

// scenario: With auto-skip off, a queue deadline miss waits for the host
#[test]
fn a_claimed_miss_without_auto_skip_waits_for_the_host() {
    let fixture = Fixture::started(3, queue_settings());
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
    let due = AssignmentRepo::get(fixture.db.conn(), &offer.id)
        .unwrap()
        .unwrap()
        .due_at
        .expect("the claim sets the edit deadline");

    let report = tick_deadlines(&fixture.db, due).unwrap();
    assert_eq!(report.missed_edits, 0, "the track does not move");
    assert_eq!(report.overdue, 1);
    // Days later the track still waits for the host (invariant 5).
    tick_deadlines(&fixture.db, due + 10 * DAY).unwrap();
    let row = AssignmentRepo::get(fixture.db.conn(), &offer.id)
        .unwrap()
        .unwrap();
    assert_eq!(row.status, AssignmentStatus::Overdue);
    assert_eq!(
        TrackRepo::get(fixture.db.conn(), EVENT, &track)
            .unwrap()
            .unwrap()
            .state,
        TrackState::InCustody,
        "the track waits"
    );
    let decisions = open_decisions(&fixture.db, EVENT).unwrap();
    assert_eq!(decisions.len(), 1, "one host decision opens");
    assert_eq!(decisions[0].kind, "overdue");
    let queued: Vec<String> = swap_db::DeliveryRepo::pending(fixture.db.conn(), 500)
        .unwrap()
        .into_iter()
        .map(|record| String::from_utf8_lossy(&record.payload).into_owned())
        .collect();
    assert!(
        !queued
            .iter()
            .any(|payload| payload.contains("the queue offers it to the next person")),
        "the person is not told that the track moved: {queued:?}"
    );

    // The person can still send a late file while the decision is open.
    let bytes = seed_bytes(90);
    swap_engine::submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &swap_engine::SubmitRequest {
            event_id: EVENT,
            user_id: &user(0),
            filename: "edit.it",
            bytes: &bytes,
        },
        due + 10 * DAY + 1,
    )
    .unwrap();
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &offer.id)
            .unwrap()
            .unwrap()
            .status,
        AssignmentStatus::Submitted
    );
}

// The host's next call for a queue must name a batch that would send
// something. Right after the start, every ready person holds an offer, so a
// batch sent then makes no offer. The preview runs the real batch and rolls it
// back, so its count is the batch's count and it changes nothing.
// TODO(scenario): The queue asks the host to send a batch only when it would send an offer (proposal pending approval)
#[test]
fn the_wave_preview_counts_the_batch_and_changes_nothing() {
    use swap_db::DeliveryRepo;
    use swap_engine::queue_wave_preview;

    let fixture = Fixture::locked(3, queue_settings());
    // Before the start, no batch can go out.
    assert!(queue_wave_preview(&fixture.db, EVENT, T2).is_err());
    start_queue_event(&fixture.db, EVENT, T2).unwrap();
    // The start sent the first batch: a batch now would send nothing.
    assert_eq!(queue_wave_preview(&fixture.db, EVENT, T3).unwrap(), 0);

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
    let preview = queue_wave_preview(&fixture.db, EVENT, T3 + 20).unwrap();
    assert!(preview >= 1, "a person who submitted is ready: {preview}");
    assert_eq!(fixture.active().len(), active_before, "no offer was made");
    assert_eq!(
        DeliveryRepo::count_pending(fixture.db.conn()).unwrap(),
        outbox_before,
        "no message was queued"
    );
    // The real batch sends what the preview counted.
    let sent = dispatch_queue_wave(&fixture.db, EVENT, T3 + 20).unwrap();
    assert_eq!(sent.offers, preview);

    // A stopped queue sends no batch, so the preview counts none.
    stop_queue_event(&fixture.db, EVENT, T3 + 30).unwrap();
    assert_eq!(queue_wave_preview(&fixture.db, EVENT, T3 + 40).unwrap(), 0);
}

// scenario: A linked pair does not stall the queue
#[test]
fn a_linked_pair_does_not_roll_back_the_queue_wave() {
    let fixture = Fixture::locked(2, queue_settings());
    link_accounts(&fixture.db, EVENT, &user(0), &user(1), T1).unwrap();
    // Both seeds are own tracks for the linked pair, so the wave has no
    // candidate. It must end cleanly, not roll back on OwnTrackOffer.
    let wave = start_queue_event(&fixture.db, EVENT, T2)
        .expect("a linked pair must not fail the whole wave");
    assert_eq!(wave.offers, 0);
    assert!(fixture.active().is_empty(), "no own track reaches the link");
}

// scenario: The queue reveal waits for the queue
// scenario: A queue reveal waits for the queue
// scenario: The host triggers a stopped queue reveal
#[test]
fn the_reveal_waits_for_the_queue_or_the_host_stop() {
    let fixture = Fixture::locked(3, queue_settings());
    start_queue_event(&fixture.db, EVENT, T2).unwrap();
    for (index, turn) in fixture.active().into_iter().enumerate() {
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
                bytes: &seed_bytes(120 + index as u8),
            },
            T3 + 10,
        )
        .unwrap();
    }
    assert!(fixture.active().is_empty(), "every turn was submitted");
    let out = queue_tracks_out(&fixture.db, EVENT, T3 + 20).unwrap();
    assert_eq!(out.len(), 3, "the page names the tracks still out: {out:?}");
    match reveal(&fixture.db, EVENT, T3 + 20) {
        Err(EngineError::QueueNotDone { tracks }) => assert_eq!(tracks, out),
        other => panic!("expected QueueNotDone, got {other:?}"),
    }
    stop_queue_event(&fixture.db, EVENT, T3 + 30).unwrap();
    assert!(
        queue_tracks_out(&fixture.db, EVENT, T3 + 30)
            .unwrap()
            .is_empty()
    );
    reveal(&fixture.db, EVENT, T3 + 30).expect("a stopped queue can reveal");
}

// scenario: The host triggers a finished queue reveal
#[test]
fn a_finished_queue_reveals_without_a_stop() {
    let settings = EventSettings {
        mode: swap_engine::Mode::Queue,
        queue_claims_per_participant: Some(1),
        ..queue_settings()
    };
    let fixture = Fixture::started(3, settings);
    for (index, turn) in fixture.active().into_iter().enumerate() {
        claim(
            &fixture.db,
            &fixture.store,
            EVENT,
            &turn.id,
            &turn.participant_id,
            T2 + 60,
        )
        .unwrap();
        submit(
            &fixture.db,
            &fixture.store,
            &PassthroughPreparer,
            &swap_engine::SubmitRequest {
                event_id: EVENT,
                user_id: &turn.participant_id,
                filename: "edit.it",
                bytes: &seed_bytes(160 + index as u8),
            },
            T2 + 120,
        )
        .unwrap();
    }
    assert!(fixture.active().is_empty());
    assert!(
        queue_done(&fixture.db, EVENT, T3).unwrap(),
        "every turn is resolved and no wave can offer a track"
    );
    reveal(&fixture.db, EVENT, T3).expect("a finished queue can reveal");
}

// D-124/D-126: a stopped queue with open turns still blocks the reveal, and
// the blocker names the open turns (R7 host M1).
// scenario: A stopped queue with open turns still blocks the reveal
#[test]
fn a_stopped_queue_with_open_turns_still_blocks_the_reveal() {
    let fixture = Fixture::started(3, queue_settings());
    let open = fixture.active();
    assert_eq!(open.len(), 3, "the first wave offers every track");
    stop_queue_event(&fixture.db, EVENT, T3).unwrap();
    assert!(
        !queue_done(&fixture.db, EVENT, T3).unwrap(),
        "open turns keep the queue unfinished"
    );
    let out = queue_tracks_out(&fixture.db, EVENT, T3).unwrap();
    assert_eq!(out.len(), open.len(), "the blocker names the open turns");
    match reveal(&fixture.db, EVENT, T3) {
        Err(EngineError::PendingAssignments { count, .. }) => assert_eq!(count, open.len()),
        other => panic!("expected PendingAssignments, got {other:?}"),
    }
    for turn in open {
        swap_engine::skip_turn(
            &fixture.db,
            EVENT,
            &turn.participant_id,
            Some(&turn.id),
            T3 + 10,
        )
        .unwrap();
    }
    assert!(fixture.active().is_empty());
    assert!(
        queue_tracks_out(&fixture.db, EVENT, T3 + 20)
            .unwrap()
            .is_empty()
    );
    reveal(&fixture.db, EVENT, T3 + 20).expect("no open turn, so the stop can reveal");
}

// R7 host M2: the stop DM for a claimed turn names the edit deadline, not the
// old claim deadline that the claim left in the row.
// scenario: The stop DM names the edit deadline for a claimed turn
#[test]
fn the_stop_dm_names_the_edit_deadline_for_a_claimed_turn() {
    let fixture = Fixture::started(3, queue_settings());
    let offer = fixture
        .active()
        .into_iter()
        .find(|turn| turn.status == AssignmentStatus::Offered)
        .expect("an offer");
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &offer.id,
        &offer.participant_id,
        T2 + 60,
    )
    .unwrap();
    let turn = AssignmentRepo::get(fixture.db.conn(), &offer.id)
        .unwrap()
        .unwrap();
    let due = turn.due_at.expect("the claim sets the edit deadline");
    let claim_deadline = turn
        .claim_deadline_at
        .expect("the offer had a claim deadline");
    assert!(due > claim_deadline, "the edit deadline is later");
    let stop = stop_queue_event(&fixture.db, EVENT, T3).unwrap();
    let dm = stop
        .effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Dm {
                user_id, content, ..
            } if user_id == &offer.participant_id => Some(content.clone()),
            _ => None,
        })
        .expect("the holder gets one stop DM");
    assert!(dm.contains(&format!("<t:{due}:f>")), "{dm}");
    assert!(!dm.contains(&format!("<t:{claim_deadline}:f>")), "{dm}");
    assert!(dm.contains("Finish"), "{dm}");
    assert!(
        stop.effects.iter().any(|effect| matches!(
            effect,
            Effect::Dm {
                user_id,
                file_ask: true,
                ..
            } if user_id == &offer.participant_id
        )),
        "a claimed stop asks for the file"
    );
}

// D-126: the host can stop a paused queue.
// scenario: The host stops a paused queue
#[test]
fn the_host_can_stop_a_paused_queue() {
    let fixture = Fixture::started(3, queue_settings());
    pause_event(&fixture.db, EVENT, T3).unwrap();
    let stop = stop_queue_event(&fixture.db, EVENT, T3 + 10).unwrap();
    assert!(!stop.already_stopped, "the stop is accepted while paused");
    assert_eq!(
        queue_phase(&fixture.db, EVENT, T3 + 10).unwrap(),
        swap_engine::QueuePhase::Stopped
    );
}

// D-126/R9-3: a stop during a pause names no absolute deadline, because the
// resume moves the stored one by a length that the stop cannot know.
// scenario: The stop DM during a pause names no deadline
#[test]
fn the_stop_dm_during_a_pause_names_no_deadline() {
    let fixture = Fixture::started(3, queue_settings());
    let mut open = fixture.active();
    let claimed = open
        .iter()
        .position(|turn| turn.status == AssignmentStatus::Offered)
        .expect("an offered turn");
    let claimed = open.remove(claimed);
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &claimed.id,
        &claimed.participant_id,
        T2 + 60,
    )
    .unwrap();
    let offered = open
        .into_iter()
        .find(|turn| turn.status == AssignmentStatus::Offered)
        .expect("an offered turn");
    pause_event(&fixture.db, EVENT, T2 + 120).unwrap();
    let stop = stop_queue_event(&fixture.db, EVENT, T2 + 1_000).unwrap();
    let dm_for = |user_id: &str| {
        stop.effects
            .iter()
            .find_map(|effect| match effect {
                Effect::Dm {
                    user_id: to,
                    content,
                    ..
                } if to == user_id => Some(content.clone()),
                _ => None,
            })
            .expect("the holder gets one stop DM")
    };
    for turn in [&claimed, &offered] {
        let dm = dm_for(&turn.participant_id);
        assert!(
            !dm.contains("<t:"),
            "a paused stop names no absolute deadline: {dm}"
        );
        assert!(
            dm.contains("moves with the resume"),
            "the stop DM says the deadline moves: {dm}"
        );
    }
}

// D-126: a deadline that already passed at the judgement clock is not named
// as a future time.
// scenario: A stop after the claim window does not name a past time
#[test]
fn a_stop_after_the_claim_window_does_not_name_a_past_time() {
    let fixture = Fixture::started(3, queue_settings());
    let offered = fixture
        .active()
        .into_iter()
        .find(|turn| turn.status == AssignmentStatus::Offered)
        .expect("an offered turn");
    let deadline = offered.claim_deadline_at.or(offered.due_at).unwrap();
    let stop = stop_queue_event(&fixture.db, EVENT, deadline + 10).unwrap();
    let dm = stop
        .effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Dm {
                user_id, content, ..
            } if user_id == &offered.participant_id => Some(content.clone()),
            _ => None,
        })
        .expect("the holder gets one stop DM");
    assert!(!dm.contains("<t:"), "{dm}");
    assert!(dm.contains("claim window has passed"), "{dm}");
}

// D-126/R9-3: a paused stop whose claim window already passed at the pause
// clock says so. It must not promise a claim window that the pause cannot
// move (R10-1).
// scenario: A paused stop after the claim window does not name a time
#[test]
fn a_paused_stop_after_the_claim_window_does_not_name_a_time() {
    let settings = EventSettings {
        claim_window_secs: 60,
        claim_reminder_secs: None,
        ..queue_settings()
    };
    let fixture = Fixture::started(3, settings);
    let offered = fixture
        .active()
        .into_iter()
        .find(|turn| turn.status == AssignmentStatus::Offered)
        .expect("an offered turn");
    let deadline = offered.claim_deadline_at.or(offered.due_at).unwrap();
    assert_eq!(deadline, T2 + 60);
    // The pause starts after the claim window, so the window cannot move it.
    pause_event(&fixture.db, EVENT, T2 + 120).unwrap();
    let stop = stop_queue_event(&fixture.db, EVENT, T2 + 1_000).unwrap();
    let dm = stop
        .effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Dm {
                user_id, content, ..
            } if user_id == &offered.participant_id => Some(content.clone()),
            _ => None,
        })
        .expect("the holder gets one stop DM");
    assert!(!dm.contains("<t:"), "{dm}");
    assert!(dm.contains("claim window has passed"), "{dm}");
    assert!(!dm.contains("moves with the resume"), "{dm}");
}

// D-126: the title window is advisory. After it passes the host can publish,
// and the final editor can still name the track until the reveal.
// scenario: The title window does not block the reveal
#[test]
fn the_title_window_does_not_block_the_reveal() {
    let fixture = Fixture::started(3, queue_settings());
    for (index, turn) in fixture.active().into_iter().enumerate() {
        claim(
            &fixture.db,
            &fixture.store,
            EVENT,
            &turn.id,
            &turn.participant_id,
            T3,
        )
        .unwrap();
        submit(
            &fixture.db,
            &fixture.store,
            &PassthroughPreparer,
            &swap_engine::SubmitRequest {
                event_id: EVENT,
                user_id: &turn.participant_id,
                filename: "edit.it",
                bytes: &seed_bytes(120 + index as u8),
            },
            T3 + 10,
        )
        .unwrap();
    }
    let stop = stop_queue_event(&fixture.db, EVENT, T3 + 20).unwrap();
    let due = stop.title_due_at.expect("the title round has a deadline");
    assert_eq!(due, T3 + 20 + DAY, "the window is 24 hours");
    assert!(!queue_title_window_passed(&fixture.db, EVENT, due).unwrap());
    assert!(queue_title_window_passed(&fixture.db, EVENT, due + 1).unwrap());
    // The window is advisory: the final editor can still rename after it.
    let submitted = AssignmentRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|assignment| assignment.status == AssignmentStatus::Submitted)
        .expect("a submitted turn");
    let renamed = set_track_title_for_user_on_track(
        &fixture.db,
        EVENT,
        &submitted.participant_id,
        Some(&submitted.track_code),
        "Late name",
        due + 1,
    )
    .expect("the final editor can rename after the window");
    assert_eq!(renamed.title, "Late name");
    reveal(&fixture.db, EVENT, due + 1).expect("a missing title is advisory");
}

// D-126: the queue is over after the reveal, not still running.
// scenario: The queue reads as done after the reveal
#[test]
fn the_queue_reads_as_done_after_the_reveal() {
    let fixture = Fixture::started(3, queue_settings());
    for (index, turn) in fixture.active().into_iter().enumerate() {
        claim(
            &fixture.db,
            &fixture.store,
            EVENT,
            &turn.id,
            &turn.participant_id,
            T3,
        )
        .unwrap();
        submit(
            &fixture.db,
            &fixture.store,
            &PassthroughPreparer,
            &swap_engine::SubmitRequest {
                event_id: EVENT,
                user_id: &turn.participant_id,
                filename: "edit.it",
                bytes: &seed_bytes(150 + index as u8),
            },
            T3 + 10,
        )
        .unwrap();
    }
    stop_queue_event(&fixture.db, EVENT, T3 + 20).unwrap();
    reveal(&fixture.db, EVENT, T3 + 20).unwrap();
    assert_eq!(
        queue_phase(&fixture.db, EVENT, T3 + 30).unwrap(),
        swap_engine::QueuePhase::Done
    );
    assert!(queue_done(&fixture.db, EVENT, T3 + 30).unwrap());
    assert!(
        queue_tracks_out(&fixture.db, EVENT, T3 + 30)
            .unwrap()
            .is_empty()
    );
}

// D-126: after a stop, an expiring offer does not promise a new offer.
// scenario: An expired offer after a stop stays out
#[test]
fn an_expired_offer_after_a_stop_says_the_queue_is_stopped() {
    let fixture = Fixture::started(3, queue_settings());
    let offered = fixture
        .active()
        .into_iter()
        .find(|turn| turn.status == AssignmentStatus::Offered)
        .expect("an offered turn");
    stop_queue_event(&fixture.db, EVENT, T3).unwrap();
    let deadline = offered.claim_deadline_at.or(offered.due_at).unwrap();
    tick_deadlines(&fixture.db, deadline + 1).unwrap();
    let queued: Vec<String> = swap_db::DeliveryRepo::pending(fixture.db.conn(), 500)
        .unwrap()
        .into_iter()
        .map(|record| String::from_utf8_lossy(&record.payload).into_owned())
        .collect();
    assert!(
        queued
            .iter()
            .any(|payload| payload.contains("The queue is stopped, so the track stays out")),
        "{queued:?}"
    );
    assert!(
        !queued
            .iter()
            .any(|payload| payload.contains("goes back to the queue")),
        "{queued:?}"
    );
    assert!(
        queued.iter().any(|payload| payload
            .contains("The queue is stopped, so the track stays out and no more offers come")),
        "{queued:?}"
    );
}

// D-126/R9-3: a skip after a stop does not promise the track back or a next
// offer.
// scenario: A skip after a stop stays out
#[test]
fn a_skip_after_a_stop_says_the_queue_is_stopped() {
    let fixture = Fixture::started(3, queue_settings());
    let offered = fixture
        .active()
        .into_iter()
        .find(|turn| turn.status == AssignmentStatus::Offered)
        .expect("an offered turn");
    stop_queue_event(&fixture.db, EVENT, T3).unwrap();
    swap_engine::skip_turn(
        &fixture.db,
        EVENT,
        &offered.participant_id,
        Some(&offered.id),
        T3 + 10,
    )
    .unwrap();
    let queued: Vec<String> = swap_db::DeliveryRepo::pending(fixture.db.conn(), 500)
        .unwrap()
        .into_iter()
        .map(|record| String::from_utf8_lossy(&record.payload).into_owned())
        .collect();
    assert!(
        queued.iter().any(|payload| payload
            .contains("The queue is stopped, so it stays out and no more offers come")),
        "{queued:?}"
    );
    assert!(
        !queued
            .iter()
            .any(|payload| payload.contains("can come back to you later")),
        "{queued:?}"
    );
}

// D-126: the auto-skip after a stop does not promise that the queue offers
// the track again.
// scenario: An auto-skip after a stop stays out
#[test]
fn an_auto_skip_after_a_stop_says_the_queue_is_stopped() {
    let settings = EventSettings {
        mode: swap_engine::Mode::Queue,
        handoff_policy: Some("Flexible".to_string()),
        auto_skip_grace_hours: Some(2),
        ..EventSettings::default()
    };
    let fixture = Fixture::started(3, settings);
    let offer = fixture
        .active()
        .into_iter()
        .find(|turn| turn.status == AssignmentStatus::Offered)
        .expect("an offered turn");
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &offer.id,
        &offer.participant_id,
        T2 + 60,
    )
    .unwrap();
    let due = AssignmentRepo::get(fixture.db.conn(), &offer.id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    stop_queue_event(&fixture.db, EVENT, T2 + 120).unwrap();
    tick_deadlines(&fixture.db, due + 2 * 60 * 60).unwrap();
    let queued: Vec<String> = swap_db::DeliveryRepo::pending(fixture.db.conn(), 500)
        .unwrap()
        .into_iter()
        .map(|record| String::from_utf8_lossy(&record.payload).into_owned())
        .collect();
    assert!(
        queued
            .iter()
            .any(|payload| payload.contains("The queue is stopped, so the track stays out")),
        "{queued:?}"
    );
    assert!(
        !queued
            .iter()
            .any(|payload| payload.contains("the track goes to someone else")),
        "{queued:?}"
    );
}

// D-126/R9-3: a queue that the host stops while paused opens the title round
// during the pause at the judgement clock + 24 hours. The ask names no
// absolute time, and the resume moves the stored deadline by the pause.
// scenario: The title window moves with the pause
#[test]
fn the_title_window_moves_with_the_pause() {
    let fixture = Fixture::started(3, queue_settings());
    for (index, turn) in fixture.active().into_iter().enumerate() {
        claim(
            &fixture.db,
            &fixture.store,
            EVENT,
            &turn.id,
            &turn.participant_id,
            T3,
        )
        .unwrap();
        submit(
            &fixture.db,
            &fixture.store,
            &PassthroughPreparer,
            &swap_engine::SubmitRequest {
                event_id: EVENT,
                user_id: &turn.participant_id,
                filename: "edit.it",
                bytes: &seed_bytes(120 + index as u8),
            },
            T3 + 10,
        )
        .unwrap();
    }
    let pause_at = T3 + 20;
    pause_event(&fixture.db, EVENT, pause_at).unwrap();
    let stop = stop_queue_event(&fixture.db, EVENT, T3 + 30).unwrap();
    assert_eq!(stop.titles_asked, 3, "the asks go out during the pause");
    assert_eq!(
        queue_title_deadline(&fixture.db, EVENT).unwrap(),
        Some(pause_at + DAY),
        "the window starts at the judgement clock during the pause"
    );
    let asks_before: Vec<String> = swap_db::DeliveryRepo::pending(fixture.db.conn(), 500)
        .unwrap()
        .into_iter()
        .map(|record| String::from_utf8_lossy(&record.payload).into_owned())
        // The title ask, not the turn card: the card now has a "Name the
        // track" button too, and a held turn keeps its due time.
        .filter(|payload| payload.contains("the title window moves with the resume"))
        .collect();
    assert!(
        asks_before.iter().all(|payload| !payload.contains("<t:")),
        "a paused ask names no absolute time: {asks_before:?}"
    );
    assert!(
        asks_before
            .iter()
            .any(|payload| payload.contains("moves with the resume")),
        "{asks_before:?}"
    );
    let resumed = resume_event(&fixture.db, EVENT, T3 + 200).unwrap();
    assert_eq!(resumed.shift_secs, 180);
    let due = T3 + 200 + DAY;
    assert_eq!(
        queue_title_deadline(&fixture.db, EVENT).unwrap(),
        Some(due),
        "the stored window moves with the resume"
    );
    let asks_after = swap_db::DeliveryRepo::pending(fixture.db.conn(), 500)
        .unwrap()
        .into_iter()
        .map(|record| String::from_utf8_lossy(&record.payload).into_owned())
        .filter(|payload| payload.contains("the title window moves with the resume"))
        .count();
    assert_eq!(
        asks_after,
        asks_before.len(),
        "the resume sends no second ask"
    );
    assert!(!queue_title_window_passed(&fixture.db, EVENT, due).unwrap());
    assert!(queue_title_window_passed(&fixture.db, EVENT, due + 1).unwrap());
}

// D-033/D-126: the queue claim window changes in schedule review and locks
// when the queue starts.
// scenario: The queue claim window locks at the queue start
#[test]
fn the_queue_claim_window_locks_at_the_queue_start() {
    let fixture = Fixture::locked(3, queue_settings());
    let mut settings: EventSettings = serde_json::from_str(
        &EventRepo::get(fixture.db.conn(), EVENT)
            .unwrap()
            .unwrap()
            .settings_json,
    )
    .unwrap();
    settings.claim_window_secs = 36 * 3600;
    update_event_settings(
        &fixture.db,
        EVENT,
        "Queue Swap",
        &settings,
        "Host",
        RoundLengthReason::GroupNeedsTime,
        T2,
    )
    .expect("the claim window changes after joining closes");
    start_queue_event(&fixture.db, EVENT, T2 + 10).unwrap();
    settings.claim_window_secs = 48 * 3600;
    let error = update_event_settings(
        &fixture.db,
        EVENT,
        "Queue Swap",
        &settings,
        "Host",
        RoundLengthReason::GroupNeedsTime,
        T2 + 20,
    )
    .unwrap_err();
    assert!(
        error.to_string().contains("after the queue starts"),
        "{error}"
    );
}
