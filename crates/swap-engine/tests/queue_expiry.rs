//! Queue expiry (D-118), the last-resort re-offer, claim reminder, and the zoned release
//! (MSW-084..MSW-087).

use swap_core::{AssignmentStatus, Readiness, TrackState};
use swap_db::{
    AssignmentRepo, Db, DeliveryRepo, ExpiredPairRepo, ExpiryStateRepo, HostDecisionRepo, MetaRepo,
    PackRecord, PackRepo, ParticipantRepo, SeenRepo, TrackRepo,
};
use swap_engine::{
    Effect, EventSettings, JoinRequest, PassthroughPreparer, claim, create_event_with_secret,
    dispatch_pending, dispatch_queue_wave, join_with_seed, lock_roster, next_queue_release,
    open_seed_round, queue_coverage, set_participant_ready, skip, start_queue_event,
    tick_deadlines,
};
use swap_files::BlobStore;

const EVENT: &str = "evt-queue";
const SECRET: &str = "0000000000000000000000000000002b";
const T0: i64 = 1_000;
const T1: i64 = 2_000;
const T2: i64 = 2_100;
const T3: i64 = 2_200;
const DAY: i64 = 24 * 60 * 60;

struct Fixture {
    db: Db,
    store: BlobStore,
    _directory: tempfile::TempDir,
    /// The wave that the start dispatched (MSW-279). The first call to
    /// `offers` reads it instead of dispatching an empty second wave.
    first_wave: std::cell::RefCell<Option<swap_engine::QueueWaveOutcome>>,
}

impl Fixture {
    fn new(people: usize, settings: EventSettings) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let db = Db::open(directory.path().join("swap.db")).unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        create_event_with_secret(&db, EVENT, "Queue Swap", 42, &settings, Some(SECRET), T0)
            .unwrap();
        MetaRepo::set(db.conn(), "host.current_event", EVENT).unwrap();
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
        let first_wave = start_queue_event(&db, EVENT, T2).unwrap();
        Self {
            db,
            store,
            _directory: directory,
            first_wave: std::cell::RefCell::new(Some(first_wave)),
        }
    }

    fn first_wave(&self) -> swap_engine::QueueWaveOutcome {
        self.first_wave
            .borrow_mut()
            .take()
            .expect("the start dispatches the first wave")
    }

    fn offers(&self, now: i64) -> Vec<(String, String, String)> {
        if self.first_wave.borrow().is_some() {
            return offers(&self.first_wave().effects);
        }
        offers(&dispatch_queue_wave(&self.db, EVENT, now).unwrap().effects)
    }

    fn expire_all(&self, now: i64) {
        tick_deadlines(&self.db, now).unwrap();
    }

    fn readiness(&self, user_id: &str) -> Readiness {
        ParticipantRepo::get(self.db.conn(), EVENT, user_id)
            .unwrap()
            .unwrap()
            .readiness
    }

    fn state(&self, user_id: &str) -> Option<swap_db::ExpiryStateRecord> {
        ExpiryStateRepo::get(self.db.conn(), EVENT, user_id).unwrap()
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

fn offers(effects: &[Effect]) -> Vec<(String, String, String)> {
    effects
        .iter()
        .map(|effect| match effect {
            Effect::Offer {
                user_id,
                assignment_id,
                track_code,
                ..
            } => (user_id.clone(), assignment_id.clone(), track_code.clone()),
            other => panic!("expected an offer, got {other:?}"),
        })
        .collect()
}

fn queue_settings() -> EventSettings {
    EventSettings {
        mode: swap_engine::Mode::Queue,
        handoff_policy: Some("Flexible".to_string()),
        ..EventSettings::default()
    }
}

// scenario: An expired offer lowers the fill-in rank and tells the host
// scenario: A missed offer tells the person that nothing is needed
#[test]
fn an_expiry_counts_tells_the_host_and_never_pauses() {
    let fixture = Fixture::new(3, queue_settings());
    let first = fixture.offers(T3);
    assert_eq!(first.len(), 3);
    fixture.expire_all(T3 + DAY + 1);
    for (user_id, assignment_id, _) in &first {
        assert_eq!(fixture.readiness(user_id), Readiness::Ready);
        let state = fixture.state(user_id).expect("the expiry is counted");
        assert_eq!(state.expiries, 1);
        assert!(
            HostDecisionRepo::open_for_assignment(fixture.db.conn(), assignment_id, "expiry")
                .unwrap()
                .is_none(),
            "an expiry opens no host decision"
        );
    }
    let pending = DeliveryRepo::pending(fixture.db.conn(), 100).unwrap();
    assert!(
        pending
            .iter()
            .filter(|row| row.kind == "host_alert")
            .count()
            >= 3,
        "the host hears about every expiry"
    );
    for (user_id, _, _) in &first {
        let dms: Vec<String> = pending
            .iter()
            .filter_map(|row| swap_engine::PendingDelivery::decode(&row.payload).ok())
            .filter_map(|delivery| match delivery {
                swap_engine::PendingDelivery::Dm {
                    user_id: to,
                    content,
                    ..
                } if &to == user_id => Some(content),
                _ => None,
            })
            .filter(|content| content.starts_with("Your offer expired."))
            .collect();
        assert_eq!(
            dms,
            vec![
                "Your offer expired. Nothing to do. Your next offer arrives here if there is one."
                    .to_string()
            ],
            "one DM for {user_id}"
        );
    }
    // The next wave offers again at once: nobody is blocked.
    let wave = dispatch_queue_wave(&fixture.db, EVENT, T3 + DAY + 2).unwrap();
    assert_eq!(wave.offers, 3);
    assert!(
        wave.skips
            .iter()
            .all(|skip| !skip.reason.contains("cooldown"))
    );
    // A second expiry counts again and still does not pause.
    fixture.expire_all(T3 + 2 * DAY + 3);
    for (user_id, _, _) in &first {
        assert_eq!(fixture.readiness(user_id), Readiness::Ready);
        assert_eq!(fixture.state(user_id).unwrap().expiries, 2);
    }
}

// scenario: A resume keeps the expiry count
#[test]
fn a_resume_keeps_the_expiry_count() {
    let fixture = Fixture::new(3, queue_settings());
    let first = fixture.offers(T3);
    fixture.expire_all(T3 + DAY + 1);
    let person = &first[0].0;
    set_participant_ready(&fixture.db, EVENT, person, false, T3 + DAY + 2).unwrap();
    set_participant_ready(&fixture.db, EVENT, person, true, T3 + DAY + 3).unwrap();
    assert_eq!(fixture.state(person).unwrap().expiries, 1);
}

// scenario: The last-resort rule uses the pair only when nobody else can take it
#[test]
fn last_resort_does_not_use_the_pair_when_someone_else_can_take_it() {
    let fixture = Fixture::new(3, queue_settings());
    let first = fixture.offers(T3);
    assert_eq!(first.len(), 3);
    fixture.expire_all(T3 + DAY + 1);

    let wave = dispatch_queue_wave(&fixture.db, EVENT, T3 + DAY + 2).unwrap();
    for (person, _, track) in &first {
        assert!(
            !offers(&wave.effects)
                .iter()
                .any(|offer| &offer.0 == person && &offer.2 == track),
            "another person can take the track"
        );
    }
}

// scenario: The last-resort rule uses the pair only when nobody else can take it
#[test]
fn last_resort_returns_the_pair_when_no_other_person_can() {
    let fixture = Fixture::new(2, queue_settings());
    let first = fixture.offers(T3);
    assert_eq!(first.len(), 2);
    fixture.expire_all(T3 + DAY + 1);
    let second = fixture.offers(T3 + DAY + 2);
    assert_eq!(
        second
            .iter()
            .map(|offer| (offer.0.clone(), offer.2.clone()))
            .collect::<Vec<_>>(),
        first
            .iter()
            .map(|offer| (offer.0.clone(), offer.2.clone()))
            .collect::<Vec<_>>()
    );
    let audit = swap_db::AuditRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let reasons: Vec<String> = audit
        .iter()
        .filter(|entry| entry.action == "Async offer" && entry.at == T3 + DAY + 2)
        .map(|entry| {
            let detail: serde_json::Value = serde_json::from_str(&entry.detail_json).unwrap();
            detail["reason"].as_str().unwrap_or_default().to_string()
        })
        .collect();
    assert_eq!(reasons.len(), 2);
    assert!(
        reasons
            .iter()
            .all(|reason| reason == "re-offer as a last resort"),
        "the host audit states the last-resort reason: {reasons:?}"
    );
}
// scenario: The claim reminder names both answers

// scenario: The bot reminds the participant to claim
#[tokio::test]
async fn the_claim_reminder_fires_once_with_the_remaining_time() {
    let settings = EventSettings {
        claim_reminder_secs: Some(6 * 60 * 60),
        ..queue_settings()
    };
    let fixture = Fixture::new(3, settings);
    fixture.offers(T3);
    let before = tick_deadlines(&fixture.db, T3 + 17 * 60 * 60).unwrap();
    assert_eq!(before.reminders, 0);
    let at = tick_deadlines(&fixture.db, T3 + 18 * 60 * 60 + 1).unwrap();
    assert_eq!(at.reminders, 3);
    let again = tick_deadlines(&fixture.db, T3 + 18 * 60 * 60 + 2).unwrap();
    assert_eq!(again.reminders, 0);

    let discord = swap_discord::FakeDiscord::new();
    dispatch_pending(
        &fixture.db,
        &fixture.store,
        &discord,
        T3 + 19 * 60 * 60,
        100,
    )
    .await
    .unwrap();
    let prompts: Vec<String> = discord
        .sent_dms()
        .into_iter()
        .map(|dm| dm.message.content)
        .filter(|content| content.contains("still unclaimed"))
        .collect();
    assert_eq!(prompts.len(), 3);
    assert!(
        prompts
            .iter()
            .all(|content| content.contains("Press Claim to take it, or Skip to let it go."))
    );
    assert!(
        prompts
            .iter()
            .all(|content| content.matches("<t:").count() == 1)
    );
    assert!(prompts.iter().all(|content| !content.contains("(due ")));
    // The reminder says "Press Claim or Skip"; the buttons must be there.
    let buttons: Vec<Vec<String>> = discord
        .sent_dms()
        .into_iter()
        .filter(|dm| dm.message.content.contains("still unclaimed"))
        .map(|dm| {
            dm.message
                .buttons
                .iter()
                .map(|button| button.label.clone())
                .collect()
        })
        .collect();
    assert!(
        buttons
            .iter()
            .all(|labels| labels == &["Claim", "Skip", "What happens?", "Leave event"]),
        "{buttons:?}"
    );
}

// scenario: A claim cancels the claim reminder
#[test]
fn a_claim_cancels_the_reminder_and_a_reoffer_gets_a_new_one() {
    let settings = EventSettings {
        claim_reminder_secs: Some(6 * 60 * 60),
        ..queue_settings()
    };
    let fixture = Fixture::new(3, settings);
    let first = fixture.offers(T3);
    let (person, assignment, _) = first[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment,
        &person,
        T3 + 60,
    )
    .unwrap();
    skip(&fixture.db, EVENT, &person, T3 + 120).unwrap();
    tick_deadlines(&fixture.db, T3 + 18 * 60 * 60 + 1).unwrap();
    assert!(!AssignmentRepo::claim_reminder_sent(fixture.db.conn(), &assignment).unwrap());
    assert!(
        AssignmentRepo::list_active(fixture.db.conn(), EVENT)
            .unwrap()
            .iter()
            .filter(|row| row.status == AssignmentStatus::Offered)
            .all(|row| AssignmentRepo::claim_reminder_sent(fixture.db.conn(), &row.id).unwrap()),
        "the unclaimed offers get their one reminder"
    );

    // The other offers expire. The person is ready and gets a new offer.
    tick_deadlines(&fixture.db, T3 + DAY + 1).unwrap();
    let next = fixture.offers(T3 + DAY + 2);
    let (_, new_assignment, _) = next
        .into_iter()
        .find(|offer| offer.0 == person)
        .expect("the ready person gets a new offer");
    assert_ne!(new_assignment, assignment);
    let reminder_at = T3 + DAY + 2 + 18 * 60 * 60 + 1;
    tick_deadlines(&fixture.db, reminder_at).unwrap();
    assert!(
        AssignmentRepo::claim_reminder_sent(fixture.db.conn(), &new_assignment).unwrap(),
        "a re-offer gets a new reminder"
    );
}

// scenario: A claim cancels the claim reminder
#[tokio::test]
async fn a_claim_cancels_a_queued_reminder() {
    let settings = EventSettings {
        claim_reminder_secs: Some(6 * 60 * 60),
        ..queue_settings()
    };
    let fixture = Fixture::new(3, settings);
    let first = fixture.offers(T3);
    let (person, assignment, _) = first[0].clone();
    tick_deadlines(&fixture.db, T3 + 18 * 60 * 60 + 1).unwrap();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment,
        &person,
        T3 + 18 * 60 * 60 + 2,
    )
    .unwrap();

    let discord = swap_discord::FakeDiscord::new();
    let report = dispatch_pending(
        &fixture.db,
        &fixture.store,
        &discord,
        T3 + 18 * 60 * 60 + 3,
        100,
    )
    .await
    .unwrap();
    assert!(report.cancelled >= 1, "the queued reminder is cancelled");
    let prompts: Vec<String> = discord
        .sent_dms()
        .into_iter()
        .map(|dm| dm.message.content)
        .filter(|content| content.contains("still unclaimed"))
        .collect();
    assert_eq!(prompts.len(), 2, "the claimed offer gets no reminder");
}

// scenario: A disabled claim reminder sends nothing
#[test]
fn a_disabled_claim_reminder_sends_nothing() {
    let settings = EventSettings {
        claim_reminder_secs: None,
        ..queue_settings()
    };
    let fixture = Fixture::new(3, settings);
    fixture.offers(T3);
    let tick = tick_deadlines(&fixture.db, T3 + 23 * 60 * 60).unwrap();
    assert_eq!(tick.reminders, 0);
}

// scenario: The release time keeps its wall-clock time across a DST change
// scenario: The release uses the stored host zone
#[test]
fn the_release_uses_the_host_zone_in_winter_and_summer() {
    let settings = EventSettings {
        mode: swap_engine::Mode::Queue,
        queue_release_time: Some("18:00".to_string()),
        host_timezone: Some("Europe/Stockholm".to_string()),
        queue_wave_offset_secs: 2 * 60 * 60,
        ..EventSettings::default()
    };
    let fixture = Fixture::new(2, settings);
    let winter = next_queue_release(&fixture.db, EVENT, 1_768_435_200).unwrap();
    assert_eq!(winter.next_at, 1_768_496_400);
    let summer = next_queue_release(&fixture.db, EVENT, 1_784_073_600).unwrap();
    assert_eq!(summer.next_at, 1_784_131_200);
}

// scenario: A release time in the spring-forward gap moves forward
#[test]
fn a_release_time_in_the_spring_forward_gap_moves_forward() {
    let settings = EventSettings {
        mode: swap_engine::Mode::Queue,
        queue_release_time: Some("02:30".to_string()),
        host_timezone: Some("Europe/Stockholm".to_string()),
        ..EventSettings::default()
    };
    let fixture = Fixture::new(2, settings);
    // 2026-03-29 00:00 UTC is before the gap. 02:30 does not exist and moves
    // to 03:30 local, which is 01:30 UTC.
    let release = next_queue_release(&fixture.db, EVENT, 1_774_742_400).unwrap();
    assert_eq!(release.next_at, 1_774_747_800);
}

// scenario: A release time in the fall-back overlap uses the earlier offset
#[test]
fn a_release_time_in_the_fall_back_overlap_uses_the_earlier_offset() {
    let settings = EventSettings {
        mode: swap_engine::Mode::Queue,
        queue_release_time: Some("02:30".to_string()),
        host_timezone: Some("Europe/Stockholm".to_string()),
        ..EventSettings::default()
    };
    let fixture = Fixture::new(2, settings);
    // 2026-10-25 00:00 UTC. 02:30 happens twice; the earlier offset is CEST.
    let release = next_queue_release(&fixture.db, EVENT, 1_792_886_400).unwrap();
    assert_eq!(release.next_at, 1_792_888_200);
}

// scenario: A daily window runs two dispatch waves
#[test]
fn a_daily_window_runs_two_dispatch_waves() {
    let settings = EventSettings {
        queue_release_time: Some("18:00".to_string()),
        host_timezone: Some("UTC".to_string()),
        ..queue_settings()
    };
    let fixture = Fixture::new(4, settings);
    // The start wave holds every track. Let it expire so the daily window
    // starts with ready people.
    fixture.expire_all(T2 + DAY + 1);
    let paused = user(3);
    set_participant_ready(&fixture.db, EVENT, &paused, false, T3).unwrap();
    // 2026-01-15 18:00 UTC.
    let first_at = 1_768_500_000;
    let first = swap_engine::dispatch_queue_release(&fixture.db, EVENT, first_at).unwrap();
    assert_eq!(first.offers, 3);

    // One offer is claimed and skipped, so the track returns to the pool. The
    // paused person resumes and the second wave offers that track to them.
    let own = TrackRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|track| track.owner_id == paused)
        .unwrap()
        .code;
    let (person, assignment, _) = offers(&first.effects)
        .into_iter()
        .find(|offer| offer.2 != own)
        .expect("a track that the paused person does not own");
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment,
        &person,
        first_at + 60,
    )
    .unwrap();
    skip(&fixture.db, EVENT, &person, first_at + 120).unwrap();
    set_participant_ready(&fixture.db, EVENT, &paused, true, first_at + 180).unwrap();
    let second = swap_engine::dispatch_queue_release(&fixture.db, EVENT, first_at + 7_200).unwrap();
    assert!(second.offers >= 1);
}

// scenario: A changed host zone moves the next release
#[test]
fn a_changed_host_zone_moves_the_next_release() {
    let stockholm = EventSettings {
        mode: swap_engine::Mode::Queue,
        queue_release_time: Some("18:00".to_string()),
        host_timezone: Some("Europe/Stockholm".to_string()),
        ..EventSettings::default()
    };
    let fixture = Fixture::new(2, stockholm);
    let before = next_queue_release(&fixture.db, EVENT, 1_768_435_200).unwrap();

    let new_york = EventSettings {
        mode: swap_engine::Mode::Queue,
        queue_release_time: Some("18:00".to_string()),
        host_timezone: Some("America/New_York".to_string()),
        ..EventSettings::default()
    };
    let other = Fixture::new(2, new_york);
    let after = next_queue_release(&other.db, EVENT, 1_768_435_200).unwrap();
    assert_ne!(before.next_at, after.next_at);
}

// scenario: An expiry returns the track without a seen mark
// scenario: An expired offer does not mark the pair seen
#[test]
fn an_expired_pair_is_not_seen() {
    let fixture = Fixture::new(3, queue_settings());
    let first = fixture.offers(T3);
    fixture.expire_all(T3 + DAY + 1);
    let (person, _, track) = first[0].clone();
    assert!(!SeenRepo::has(fixture.db.conn(), EVENT, &track, &person).unwrap());
    // The track returns to the pool unchanged and waits for a new holder.
    let row = TrackRepo::get(fixture.db.conn(), EVENT, &track)
        .unwrap()
        .unwrap();
    assert_eq!(row.state, TrackState::AwaitingHandoff);
    assert!(
        ExpiredPairRepo::get(fixture.db.conn(), EVENT, &track, &person)
            .unwrap()
            .is_some()
    );
    // At once, the queue offers the track to another person.
    let next = fixture.offers(T3 + DAY + 2);
    assert!(
        next.iter()
            .any(|(user_id, _, code)| user_id != &person && code == &track),
        "another eligible participant gets the track: {next:?}"
    );
}

// scenario: An offer does not deliver a file
#[tokio::test]
async fn an_offer_delivers_the_claim_deadline_and_no_file() {
    let settings = queue_settings();
    let claim_window = settings.claim_window_secs;
    let fixture = Fixture::new(3, settings);
    // A ready participant with no current track gets an offer for a pool track.
    let wave = fixture.first_wave();
    assert_eq!(wave.offers, 3);
    let (person, due_at) = wave
        .effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Offer {
                user_id, due_at, ..
            } => Some((user_id.clone(), *due_at)),
            _ => None,
        })
        .expect("the wave offers a track");
    assert_eq!(
        due_at,
        T2 + claim_window,
        "the offer carries the claim deadline"
    );
    assert!(
        !wave
            .effects
            .iter()
            .any(|effect| matches!(effect, Effect::TrackFile { .. })),
        "an offer sends no track file"
    );

    let discord = swap_discord::FakeDiscord::new();
    dispatch_pending(&fixture.db, &fixture.store, &discord, T3, 100)
        .await
        .unwrap();
    let offer = discord
        .sent_dms()
        .into_iter()
        .find(|dm| dm.user_id.0 == person && dm.message.content.contains("A track for you"))
        .expect("the participant receives the offer");
    assert!(
        offer.message.content.contains(&format!("<t:{due_at}:f>")),
        "the offer states the claim deadline: {}",
        offer.message.content
    );
    // M2: the queue offer names the edit time after the claim.
    assert!(
        offer
            .message
            .content
            .ends_with("After you claim, you have 24 hours to send it back."),
        "{}",
        offer.message.content
    );
    assert!(
        discord
            .sent_files()
            .iter()
            .all(|file| file.user_id.0 != person),
        "the participant receives no file"
    );
    assert!(
        SeenRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .is_empty(),
        "the seen ledger does not change"
    );
}

// scenario: A claim delivers the file and starts the deadline
#[test]
fn a_claim_delivers_the_file_and_starts_the_deadline() {
    let settings = queue_settings();
    let window = settings.round_window_secs;
    let fixture = Fixture::new(3, settings);
    let (person, assignment, track) = fixture.offers(T3)[0].clone();
    assert!(!SeenRepo::has(fixture.db.conn(), EVENT, &track, &person).unwrap());
    let claimed_at = T3 + 60;
    let outcome = claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment,
        &person,
        claimed_at,
    )
    .unwrap();
    // The bot sends the file, and the caption names the next step.
    let caption = outcome
        .effects
        .iter()
        .find_map(|effect| match effect {
            Effect::TrackFile {
                user_id, caption, ..
            } if *user_id == person => Some(caption.clone()),
            _ => None,
        })
        .expect("the claim sends the file");
    let due = claimed_at + window;
    // M1: the caption names the turn and the deadline in both forms.
    assert!(
        caption.contains("Your turn 1. Edit the file and send it back here by <t:"),
        "{caption}"
    );
    assert!(
        caption.contains(&format!("<t:{due}:F> (<t:{due}:R>)")),
        "{caption}"
    );
    assert!(!caption.contains(&track), "{caption}");
    // The pair is seen, and the edit deadline starts at the claim time.
    assert!(SeenRepo::has(fixture.db.conn(), EVENT, &track, &person).unwrap());
    let row = AssignmentRepo::get(fixture.db.conn(), &assignment)
        .unwrap()
        .unwrap();
    assert_eq!(row.due_at, Some(due));
    assert_eq!(window, 24 * 60 * 60, "the default edit window is 24 hours");
}

fn submit_as(fixture: &Fixture, person: &str, tag: u8, now: i64) -> swap_engine::SubmitOutcome {
    try_submit_as(fixture, person, tag, now).unwrap()
}

fn try_submit_as(
    fixture: &Fixture,
    person: &str,
    tag: u8,
    now: i64,
) -> Result<swap_engine::SubmitOutcome, swap_engine::EngineError> {
    swap_engine::submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &swap_engine::SubmitRequest {
            event_id: EVENT,
            user_id: person,
            filename: "edit.it",
            bytes: &seed_bytes(tag),
        },
        now,
    )
}

// R3 M1 (D-121 amendment): once the track went on, the earlier editor
// cannot replace their submitted file.
// scenario: A submitted turn cannot take a newer file after the track goes on
#[test]
fn a_submitted_queue_turn_refuses_a_file_after_the_track_moved() {
    let fixture = Fixture::new(3, queue_settings());
    let (person, assignment, track) = fixture.offers(T3)[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment,
        &person,
        T3 + 1,
    )
    .unwrap();
    submit_as(&fixture, &person, 40, T3 + 2);
    // Before the track moves, a newer file replaces the first one.
    submit_as(&fixture, &person, 41, T3 + 3);
    // The person pauses, so the submitted turn stays their latest turn.
    set_participant_ready(&fixture.db, EVENT, &person, false, T3 + 4).unwrap();
    // The other first offers expire, so the next wave can move this track.
    fixture.expire_all(T3 + DAY + 1);
    let wave = dispatch_queue_wave(&fixture.db, EVENT, T3 + DAY + 2).unwrap();
    let (next, next_assignment, _) = offers(&wave.effects)
        .into_iter()
        .find(|offer| offer.2 == track)
        .expect("the next wave offers the submitted track");
    assert_ne!(next, person);
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &next_assignment,
        &next,
        T3 + DAY + 3,
    )
    .unwrap();
    let before = swap_db::FileRepo::list_for_track(fixture.db.conn(), EVENT, &track)
        .unwrap()
        .len();
    let refused = try_submit_as(&fixture, &person, 42, T3 + DAY + 4).unwrap_err();
    assert!(
        matches!(refused, swap_engine::EngineError::TurnMovedOn(_)),
        "{refused:?}"
    );
    assert_eq!(
        swap_db::FileRepo::list_for_track(fixture.db.conn(), EVENT, &track)
            .unwrap()
            .len(),
        before,
        "no version is stored"
    );
    let row = TrackRepo::get(fixture.db.conn(), EVENT, &track)
        .unwrap()
        .unwrap();
    assert_eq!(row.state, TrackState::InCustody, "the next holder keeps it");
}

// MSW-153: the queue stops at the claim cap (REQ-ASYNC-004, ClaimsWithinCap).
// scenario: The queue stops offers at the claim cap
#[test]
fn the_queue_stops_offers_at_the_claim_cap() {
    let settings = EventSettings {
        queue_claims_per_participant: Some(1),
        ..queue_settings()
    };
    let fixture = Fixture::new(4, settings);
    let first = fixture.offers(T3);
    let (person, assignment_id, _) = first[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &person,
        T3 + 1,
    )
    .unwrap();
    // A skip after a claim counts as seen, so it uses the one claim.
    skip(&fixture.db, EVENT, &person, T3 + 2).unwrap();

    let next = dispatch_queue_wave(&fixture.db, EVENT, T3 + 3).unwrap();
    assert!(
        offers(&next.effects)
            .iter()
            .all(|(user, _, _)| *user != person),
        "the queue must not offer more than the claim cap"
    );
    assert!(
        next.skips
            .iter()
            .any(|skip| skip.participant_id == person && skip.reason.contains("claim cap"))
    );
    // A later wave sends no offer and no second claim cap message.
    let later = dispatch_queue_wave(&fixture.db, EVENT, T3 + 4).unwrap();
    assert!(
        offers(&later.effects)
            .iter()
            .all(|(user, _, _)| *user != person)
    );
    let told = DeliveryRepo::pending(fixture.db.conn(), 1_000)
        .unwrap()
        .into_iter()
        .filter(|row| row.recipient_id.as_deref() == Some(person.as_str()))
        .filter(|row| String::from_utf8_lossy(&row.payload).contains("no claims left"))
        .count();
    assert_eq!(told, 1, "the bot tells the participant once");
    let text = DeliveryRepo::pending(fixture.db.conn(), 1_000)
        .unwrap()
        .into_iter()
        .map(|row| String::from_utf8_lossy(&row.payload).to_string())
        .find(|row| row.contains("no claims left"))
        .expect("the claim cap message");
    assert!(text.contains("Finish any track you hold now."), "{text}");
    assert!(!text.contains("Do not need to do anything"), "{text}");
}

// MSW-156: a pause that commits while a wave waits for the write lock
// stops the offer. The wave reads its inputs inside the write transaction.
// scenario: A pause during a release wave stops the offer
#[test]
fn a_pause_during_a_wave_stops_the_offer() {
    let settings = EventSettings { ..queue_settings() };
    let fixture = Fixture::new(3, settings);
    // The start wave expires, so the next wave has tracks to offer.
    fixture.expire_all(T2 + DAY + 1);
    let wave_at = T2 + DAY + 2;
    let path = fixture._directory.path().join("swap.db");
    let wave_db = Db::open(&path).unwrap();
    let host = Db::open(&path).unwrap();
    host.conn().execute_batch("BEGIN IMMEDIATE").unwrap();
    let wave = std::thread::spawn(move || dispatch_queue_wave(&wave_db, EVENT, wave_at));
    // Give the wave time to reach the write lock. A slow start only reads the
    // pause after the commit, so the test cannot fail on a correct engine.
    std::thread::sleep(std::time::Duration::from_millis(300));
    let paused = user(0);
    let mut participant = ParticipantRepo::get(host.conn(), EVENT, &paused)
        .unwrap()
        .unwrap();
    participant.readiness = Readiness::Paused;
    ParticipantRepo::upsert(host.conn(), &participant).unwrap();
    host.conn().execute_batch("COMMIT").unwrap();

    let outcome = wave.join().unwrap().unwrap();
    assert!(
        offers(&outcome.effects)
            .iter()
            .all(|(user, _, _)| *user != paused),
        "a paused participant must not get an offer"
    );
    assert!(
        AssignmentRepo::list_active(fixture.db.conn(), EVENT)
            .unwrap()
            .iter()
            .all(|assignment| assignment.participant_id != paused)
    );
}

// scenario: Exposure completeness is reported, not forced
#[test]
fn exposure_completeness_reports_the_unexposed_pairs_and_never_forces_them() {
    let settings = EventSettings {
        queue_claims_per_participant: Some(6),
        ..queue_settings()
    };
    let fixture = Fixture::new(20, settings);
    let wave = fixture.first_wave();
    assert_eq!(wave.offers, 20);
    // One person takes a track. Every other offer expires.
    let (claimer, assignment, _) = offers(&wave.effects)[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment,
        &claimer,
        T3 + 60,
    )
    .unwrap();
    fixture.expire_all(T3 + DAY + 1);

    let coverage = queue_coverage(&fixture.db, EVENT).unwrap();
    assert_eq!(coverage.participants, 20);
    assert_eq!(coverage.tracks, 20);
    assert_eq!(coverage.possible_pairs, 20 * 19);
    assert_eq!(coverage.exposed_pairs, 1, "the claim exposed one pair");
    assert!(
        !coverage.gaps.is_empty(),
        "the unexposed pairs are reported, not filled"
    );
    assert!(
        coverage.gaps.iter().all(|gap| !gap.reason.is_empty()),
        "every unexposed pair carries a reason"
    );
    assert!(
        coverage.gaps.iter().any(|gap| gap.reason == "expired"),
        "an expired pair is an exposure gap: {:?}",
        coverage
            .gaps
            .iter()
            .map(|gap| gap.reason.clone())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        coverage.exposed_pairs + coverage.offered_pairs + coverage.gaps.len(),
        coverage.possible_pairs,
        "the report covers every pair"
    );

    // The default re-offer rule never returns an expired pair to a person who
    // did not respond, so the report never grows by force.
    let expired: Vec<(String, String)> = ExpiredPairRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .map(|pair| (pair.participant_id, pair.track_code))
        .collect();
    assert!(!expired.is_empty());
    for day in 1..=3 {
        let later = offers(
            &dispatch_queue_wave(&fixture.db, EVENT, T3 + day * DAY + 2)
                .unwrap()
                .effects,
        );
        for (person, _, track) in &later {
            assert!(
                !expired.contains(&(person.clone(), track.clone())),
                "an unresponsive pair is never forced: {person} {track} on day {day}"
            );
        }
    }
}

// MSW-147: the tick reports a failed release wave instead of dropping it, and
// the failed wave leaves no partial write.
// scenario: A failed release wave sends nothing and runs again
#[test]
fn the_tick_reports_a_failed_release_wave() {
    let settings = EventSettings { ..queue_settings() };
    let fixture = Fixture::new(3, settings);
    // The start wave expires, so the next daily wave has ready people.
    fixture.expire_all(T2 + DAY + 1);
    fixture
        .db
        .conn()
        .execute_batch(
            "CREATE TRIGGER inject_offer_failure BEFORE INSERT ON assignments
             BEGIN SELECT RAISE(ABORT, 'injected offer failure'); END;",
        )
        .unwrap();
    // 18:00 UTC on the second day: the first release wave of that day is due.
    let now = DAY + 18 * 60 * 60;
    let error = tick_deadlines(&fixture.db, now).unwrap_err();
    assert!(
        error.to_string().contains("injected offer failure"),
        "{error}"
    );
    // A second failing check adds no second host log entry.
    tick_deadlines(&fixture.db, now + 60).unwrap_err();
    let failed = swap_db::AuditRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .filter(|entry| entry.action == "Async release batch failed")
        .collect::<Vec<_>>();
    assert_eq!(failed.len(), 1, "the host log shows the failed wave once");
    assert!(failed[0].detail_json.contains("injected offer failure"));
    assert!(
        AssignmentRepo::list_active(fixture.db.conn(), EVENT)
            .unwrap()
            .is_empty()
    );
    assert!(
        MetaRepo::get(
            fixture.db.conn(),
            &format!("async-release:{EVENT}:1970-01-02:1")
        )
        .unwrap()
        .is_none(),
        "a failed wave must not keep its wave mark"
    );
    fixture
        .db
        .conn()
        .execute_batch("DROP TRIGGER inject_offer_failure")
        .unwrap();
    tick_deadlines(&fixture.db, now).unwrap();
    assert_eq!(
        AssignmentRepo::list_active(fixture.db.conn(), EVENT)
            .unwrap()
            .len(),
        3,
        "the next tick sends the wave"
    );
    assert!(
        swap_db::AuditRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .iter()
            .any(|entry| entry.action == "Async release batch")
    );
}
