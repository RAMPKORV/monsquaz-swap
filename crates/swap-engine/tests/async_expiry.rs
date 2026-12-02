//! Async expiry protection, re-offer, claim reminder, and the zoned release
//! (MSW-084..MSW-087).

use swap_core::{AssignmentStatus, Readiness, TrackState};
use swap_db::{
    AssignmentRepo, Db, DeliveryRepo, ExpiredPairRepo, ExpiryStateRepo, HostDecisionRepo, MetaRepo,
    PackRecord, PackRepo, ParticipantRepo, SeenRepo, TrackRepo,
};
use swap_engine::{
    Effect, EngineError, EventSettings, ExpiryProtection, JoinRequest, PassthroughPreparer,
    ReofferAfterExpiry, accept_late_seed, async_coverage, claim, create_event_with_secret,
    decide_expiry, dispatch_async_wave, dispatch_pending, join_with_seed, late_seed_feasibility,
    lock_roster, next_async_release, open_decisions, open_seed_round, pending_late_seeds,
    set_participant_ready, skip, start_async_event, tick_deadlines,
};
use swap_files::BlobStore;

const EVENT: &str = "evt-async";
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
    first_wave: std::cell::RefCell<Option<swap_engine::AsyncWaveOutcome>>,
}

impl Fixture {
    fn new(people: usize, settings: EventSettings) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let db = Db::open(directory.path().join("swap.db")).unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        create_event_with_secret(&db, EVENT, "Async Swap", 42, &settings, Some(SECRET), T0)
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
        let first_wave = start_async_event(&db, EVENT, T2).unwrap();
        Self {
            db,
            store,
            _directory: directory,
            first_wave: std::cell::RefCell::new(Some(first_wave)),
        }
    }

    fn first_wave(&self) -> swap_engine::AsyncWaveOutcome {
        self.first_wave
            .borrow_mut()
            .take()
            .expect("the start dispatches the first wave")
    }

    fn offers(&self, now: i64) -> Vec<(String, String, String)> {
        if self.first_wave.borrow().is_some() {
            return offers(&self.first_wave().effects);
        }
        offers(&dispatch_async_wave(&self.db, EVENT, now).unwrap().effects)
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

fn async_settings() -> EventSettings {
    EventSettings {
        mode: swap_engine::Mode::Async,
        handoff_policy: Some("Flexible".to_string()),
        ..EventSettings::default()
    }
}

// scenario: The default expiry preset asks the host
#[test]
fn the_default_on_a_missed_turn_opens_a_decision_and_does_not_pause() {
    let fixture = Fixture::new(3, async_settings());
    let first = fixture.offers(T3);
    fixture.expire_all(T3 + DAY + 1);
    for (user_id, assignment_id, _) in &first {
        assert_eq!(
            fixture.readiness(user_id),
            Readiness::Ready,
            "the default must not pause a person who never got a file"
        );
        assert!(
            HostDecisionRepo::open_for_assignment(fixture.db.conn(), assignment_id, "expiry")
                .unwrap()
                .is_some(),
            "the expiry opens a host decision"
        );
    }
}

// scenario: The queue skips a participant in cooldown and reports why
// scenario: An expiry state survives a release wave
#[test]
fn the_default_preset_starts_a_cooldown_and_skips_the_queue() {
    let fixture = Fixture::new(
        3,
        EventSettings {
            expiry_protection: ExpiryProtection::StrikeCooldown,
            ..async_settings()
        },
    );
    let first = fixture.offers(T3);
    assert_eq!(first.len(), 3);
    fixture.expire_all(T3 + DAY + 1);

    for (user_id, _, _) in &first {
        let state = fixture.state(user_id).expect("the expiry is recorded");
        assert_eq!(state.strikes, 1);
        assert_eq!(state.cooldown_until, Some(T3 + DAY + 1 + DAY));
        assert_eq!(fixture.readiness(user_id), Readiness::Ready);
    }
    let skipped = dispatch_async_wave(&fixture.db, EVENT, T3 + DAY + 2).unwrap();
    assert_eq!(skipped.offers, 0);
    assert_eq!(skipped.skips.len(), 3);
    assert!(
        skipped
            .skips
            .iter()
            .all(|skip| skip.reason.contains("cooldown"))
    );
    for (user_id, _, _) in &first {
        let state = fixture.state(user_id).unwrap();
        assert_eq!(state.strikes, 1, "a wave keeps the strike");
        assert!(state.cooldown_until.is_some(), "a wave keeps the cooldown");
    }
}

// scenario: The expiry cooldown is 24 hours
#[test]
fn the_expiry_cooldown_is_24_hours() {
    assert_eq!(swap_engine::engine::EXPIRY_COOLDOWN_SECS, 24 * 60 * 60);
}

// scenario: The second expiry pauses the participant and alerts the host
// scenario: The Ready gate prevents a loop
#[test]
fn the_second_expiry_pauses_and_alerts_the_host() {
    let fixture = Fixture::new(
        3,
        EventSettings {
            expiry_protection: ExpiryProtection::StrikeCooldown,
            ..async_settings()
        },
    );
    let first = fixture.offers(T3);
    fixture.expire_all(T3 + DAY + 1);

    // The cooldown ends, and the queue offers again.
    let second_at = T3 + 2 * DAY + 2;
    let second = fixture.offers(second_at);
    assert_eq!(second.len(), 3);
    fixture.expire_all(second_at + DAY + 1);

    for (user_id, _, _) in &first {
        assert_eq!(fixture.readiness(user_id), Readiness::Paused);
        let state = fixture.state(user_id).unwrap();
        assert_eq!(state.strikes, 2);
        assert!(state.paused_at.is_some());
    }
    let alerts = DeliveryRepo::pending(fixture.db.conn(), 100).unwrap();
    assert!(
        alerts.iter().filter(|row| row.kind == "host_alert").count() >= 3,
        "every auto-pause queues one host alert"
    );
    let audit = swap_db::AuditRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    assert!(
        audit
            .iter()
            .any(|entry| entry.action == "Participant auto-paused")
    );
    let paused_wave = dispatch_async_wave(&fixture.db, EVENT, T3 + 3 * DAY).unwrap();
    assert_eq!(paused_wave.offers, 0, "a paused participant gets no offer");
}

// scenario: A resume resets the expiry strikes
#[test]
fn a_resume_resets_the_strikes_and_the_cooldown() {
    let fixture = Fixture::new(3, async_settings());
    let first = fixture.offers(T3);
    fixture.expire_all(T3 + DAY + 1);
    let person = &first[0].0;
    assert!(fixture.state(person).is_some());

    set_participant_ready(&fixture.db, EVENT, person, true, T3 + DAY + 2).unwrap();
    assert!(fixture.state(person).is_none());
    assert!(
        swap_db::AuditRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .iter()
            .any(|entry| entry.action == "Expiry state reset")
    );
}

// scenario: The cooldown-only preset never pauses a participant
#[test]
fn cooldown_only_keeps_the_participant_ready() {
    let settings = EventSettings {
        expiry_protection: ExpiryProtection::CooldownOnly,
        ..async_settings()
    };
    let fixture = Fixture::new(3, settings);
    let first = fixture.offers(T3);
    fixture.expire_all(T3 + DAY + 1);
    let second_at = T3 + 2 * DAY + 2;
    fixture.offers(second_at);
    fixture.expire_all(second_at + DAY + 1);

    for (user_id, _, _) in &first {
        assert_eq!(fixture.readiness(user_id), Readiness::Ready);
        let state = fixture.state(user_id).unwrap();
        assert_eq!(state.strikes, 2);
        assert!(state.cooldown_until.is_some());
    }
}

// scenario: The host-review preset opens a decision without an automatic pause
#[test]
fn host_review_opens_a_decision_without_an_automatic_pause() {
    let settings = EventSettings {
        expiry_protection: ExpiryProtection::HostReview,
        ..async_settings()
    };
    let fixture = Fixture::new(3, settings);
    let first = fixture.offers(T3);
    fixture.expire_all(T3 + DAY + 1);

    let person = first[0].0.clone();
    assert_eq!(fixture.readiness(&person), Readiness::Ready);
    let state = fixture.state(&person).unwrap();
    assert_eq!(state.strikes, 1);
    assert!(state.cooldown_until.is_none());
    let decisions = open_decisions(&fixture.db, EVENT).unwrap();
    assert_eq!(decisions.len(), 3);
    assert!(decisions.iter().all(|decision| decision.kind == "expiry"));

    decide_expiry(&fixture.db, &decisions[0].id, "pause", T3 + DAY + 10).unwrap();
    let assignment = AssignmentRepo::get(
        fixture.db.conn(),
        decisions[0].assignment_id.as_deref().unwrap(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(
        fixture.readiness(&assignment.participant_id),
        Readiness::Paused
    );
    assert!(open_decisions(&fixture.db, EVENT).unwrap().len() == 2);
}

// scenario: The none preset has no automatic effect
#[test]
fn the_none_preset_has_no_automatic_effect() {
    let settings = EventSettings {
        expiry_protection: ExpiryProtection::None,
        ..async_settings()
    };
    let fixture = Fixture::new(3, settings);
    let first = fixture.offers(T3);
    fixture.expire_all(T3 + DAY + 1);

    for (user_id, _, _) in &first {
        assert_eq!(fixture.readiness(user_id), Readiness::Ready);
        let state = fixture.state(user_id).unwrap();
        assert_eq!(state.strikes, 1);
        assert!(state.cooldown_until.is_none());
    }
    let next = fixture.offers(T3 + DAY + 2);
    assert_eq!(next.len(), 3);
}

// scenario: An expired pair can return after the cooldown
#[test]
fn after_cooldown_reoffers_the_pair() {
    let settings = EventSettings {
        expiry_protection: ExpiryProtection::StrikeCooldown,
        reoffer_after_expiry: ReofferAfterExpiry::AfterCooldown,
        ..async_settings()
    };
    let fixture = Fixture::new(2, settings);
    let first = fixture.offers(T3);
    assert_eq!(first.len(), 2);
    fixture.expire_all(T3 + DAY + 1);

    // The pair cooldown ends at T3 + 2 * DAY + 1.
    let blocked = fixture.offers(T3 + 2 * DAY);
    assert!(
        !blocked
            .iter()
            .any(|offer| offer.0 == first[0].0 && offer.2 == first[0].2),
        "the pair is blocked one second before the cooldown ends"
    );
    let second = fixture.offers(T3 + 2 * DAY + 2);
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
    assert!(audit.iter().any(|entry| {
        entry.action == "Async offer" && entry.detail_json.contains("re-offer after the cooldown")
    }));
}

// scenario: The last-resort rule uses the pair only when nobody else can take it
#[test]
fn last_resort_does_not_use_the_pair_when_someone_else_can_take_it() {
    let settings = EventSettings {
        reoffer_after_expiry: ReofferAfterExpiry::LastResort,
        expiry_protection: ExpiryProtection::None,
        ..async_settings()
    };
    let fixture = Fixture::new(3, settings);
    let first = fixture.offers(T3);
    assert_eq!(first.len(), 3);
    fixture.expire_all(T3 + DAY + 1);

    let wave = dispatch_async_wave(&fixture.db, EVENT, T3 + DAY + 2).unwrap();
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
    let settings = EventSettings {
        reoffer_after_expiry: ReofferAfterExpiry::LastResort,
        expiry_protection: ExpiryProtection::None,
        ..async_settings()
    };
    let fixture = Fixture::new(2, settings);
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

// scenario: The host-review preset opens a decision without an automatic pause
#[test]
fn a_host_review_blocks_the_after_cooldown_reoffer_until_the_host_decides() {
    let settings = EventSettings {
        expiry_protection: ExpiryProtection::HostReview,
        reoffer_after_expiry: ReofferAfterExpiry::AfterCooldown,
        ..async_settings()
    };
    let fixture = Fixture::new(2, settings);
    let first = fixture.offers(T3);
    fixture.expire_all(T3 + DAY + 1);
    let (person, _, track) = first[0].clone();

    // The host has not decided, so the pair stays out even though no pair
    // cooldown exists.
    let blocked = fixture.offers(T3 + DAY + 2);
    assert!(
        !blocked
            .iter()
            .any(|offer| offer.0 == person && offer.2 == track)
    );
    let decisions = open_decisions(&fixture.db, EVENT).unwrap();
    let decision = decisions
        .iter()
        .find(|decision| decision.assignment_id.as_deref() == Some(first[0].1.as_str()))
        .unwrap();
    decide_expiry(&fixture.db, &decision.id, "ignore", T3 + DAY + 3).unwrap();
    let active = AssignmentRepo::list_active(fixture.db.conn(), EVENT).unwrap();
    for assignment in active {
        skip(&fixture.db, EVENT, &assignment.participant_id, T3 + DAY + 4).unwrap();
    }
    let allowed = fixture.offers(T3 + DAY + 5);
    assert!(
        allowed
            .iter()
            .any(|offer| offer.0 == person && offer.2 == track)
    );
}

// scenario: The host decides a same-track re-offer
#[test]
fn host_decides_reoffers_only_on_the_host_command() {
    let settings = EventSettings {
        reoffer_after_expiry: ReofferAfterExpiry::HostDecides,
        expiry_protection: ExpiryProtection::None,
        ..async_settings()
    };
    let fixture = Fixture::new(2, settings);
    let first = fixture.offers(T3);
    fixture.expire_all(T3 + DAY + 1);
    let (person, _, track) = first[0].clone();

    let early = fixture.offers(T3 + DAY + 2);
    assert!(
        !early
            .iter()
            .any(|offer| offer.0 == person && offer.2 == track),
        "the pair waits for the host"
    );
    let decisions = open_decisions(&fixture.db, EVENT).unwrap();
    assert_eq!(decisions.len(), 2);
    let decision = decisions
        .iter()
        .find(|decision| decision.assignment_id.as_deref() == Some(first[0].1.as_str()))
        .expect("the expired offer opens a decision");
    decide_expiry(&fixture.db, &decision.id, "reoffer", T3 + DAY + 10).unwrap();
    let active = AssignmentRepo::list_active(fixture.db.conn(), EVENT).unwrap();
    assert!(active.iter().any(|assignment| {
        assignment.participant_id == person
            && assignment.track_code == track
            && assignment.status == AssignmentStatus::Offered
    }));
    let pending = DeliveryRepo::pending(fixture.db.conn(), 100).unwrap();
    assert!(pending.iter().any(|row| row.kind == "offer"));
}

// scenario: The default re-offer rule never returns an expired pair
#[test]
fn the_default_rule_never_returns_an_expired_pair() {
    let fixture = Fixture::new(2, async_settings());
    let first = fixture.offers(T3);
    fixture.expire_all(T3 + DAY + 1);
    let (person, _, track) = first[0].clone();
    let next = fixture.offers(T3 + 10 * DAY);
    assert!(
        !next
            .iter()
            .any(|offer| offer.0 == person && offer.2 == track),
        "the default is never"
    );
    assert!(
        ExpiredPairRepo::get(fixture.db.conn(), EVENT, &track, &person)
            .unwrap()
            .is_some()
    );
}
// scenario: The claim reminder names both answers

// scenario: The bot reminds the participant to claim
#[tokio::test]
async fn the_claim_reminder_fires_once_with_the_remaining_time() {
    let settings = EventSettings {
        claim_reminder_secs: Some(6 * 60 * 60),
        ..async_settings()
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
            .all(|content| content.contains("Press Claim to take it, or Skip to pass it on."))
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
        reoffer_after_expiry: ReofferAfterExpiry::AfterCooldown,
        expiry_protection: ExpiryProtection::None,
        ..async_settings()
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
        ..async_settings()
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
        ..async_settings()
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
        mode: swap_engine::Mode::Async,
        async_release_time: Some("18:00".to_string()),
        host_timezone: Some("Europe/Stockholm".to_string()),
        async_wave_offset_secs: 2 * 60 * 60,
        ..EventSettings::default()
    };
    let fixture = Fixture::new(2, settings);
    let winter = next_async_release(&fixture.db, EVENT, 1_768_435_200).unwrap();
    assert_eq!(winter.next_at, 1_768_496_400);
    let summer = next_async_release(&fixture.db, EVENT, 1_784_073_600).unwrap();
    assert_eq!(summer.next_at, 1_784_131_200);
}

// scenario: A release time in the spring-forward gap moves forward
#[test]
fn a_release_time_in_the_spring_forward_gap_moves_forward() {
    let settings = EventSettings {
        mode: swap_engine::Mode::Async,
        async_release_time: Some("02:30".to_string()),
        host_timezone: Some("Europe/Stockholm".to_string()),
        ..EventSettings::default()
    };
    let fixture = Fixture::new(2, settings);
    // 2026-03-29 00:00 UTC is before the gap. 02:30 does not exist and moves
    // to 03:30 local, which is 01:30 UTC.
    let release = next_async_release(&fixture.db, EVENT, 1_774_742_400).unwrap();
    assert_eq!(release.next_at, 1_774_747_800);
}

// scenario: A release time in the fall-back overlap uses the earlier offset
#[test]
fn a_release_time_in_the_fall_back_overlap_uses_the_earlier_offset() {
    let settings = EventSettings {
        mode: swap_engine::Mode::Async,
        async_release_time: Some("02:30".to_string()),
        host_timezone: Some("Europe/Stockholm".to_string()),
        ..EventSettings::default()
    };
    let fixture = Fixture::new(2, settings);
    // 2026-10-25 00:00 UTC. 02:30 happens twice; the earlier offset is CEST.
    let release = next_async_release(&fixture.db, EVENT, 1_792_886_400).unwrap();
    assert_eq!(release.next_at, 1_792_888_200);
}

// scenario: A daily window runs two dispatch waves
#[test]
fn a_daily_window_runs_two_dispatch_waves() {
    let settings = EventSettings {
        async_release_time: Some("18:00".to_string()),
        host_timezone: Some("UTC".to_string()),
        ..async_settings()
    };
    let fixture = Fixture::new(4, settings);
    // The start wave holds every track. Let it expire so the daily window
    // starts with ready people.
    fixture.expire_all(T2 + DAY + 1);
    let paused = user(3);
    set_participant_ready(&fixture.db, EVENT, &paused, false, T3).unwrap();
    // 2026-01-15 18:00 UTC.
    let first_at = 1_768_500_000;
    let first = swap_engine::dispatch_async_release(&fixture.db, EVENT, first_at).unwrap();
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
    let second = swap_engine::dispatch_async_release(&fixture.db, EVENT, first_at + 7_200).unwrap();
    assert!(second.offers >= 1);
}

// scenario: A changed host zone moves the next release
#[test]
fn a_changed_host_zone_moves_the_next_release() {
    let stockholm = EventSettings {
        mode: swap_engine::Mode::Async,
        async_release_time: Some("18:00".to_string()),
        host_timezone: Some("Europe/Stockholm".to_string()),
        ..EventSettings::default()
    };
    let fixture = Fixture::new(2, stockholm);
    let before = next_async_release(&fixture.db, EVENT, 1_768_435_200).unwrap();

    let new_york = EventSettings {
        mode: swap_engine::Mode::Async,
        async_release_time: Some("18:00".to_string()),
        host_timezone: Some("America/New_York".to_string()),
        ..EventSettings::default()
    };
    let other = Fixture::new(2, new_york);
    let after = next_async_release(&other.db, EVENT, 1_768_435_200).unwrap();
    assert_ne!(before.next_at, after.next_at);
}

// scenario: An expiry returns the track without a seen mark
// scenario: An expired offer does not mark the pair seen
#[test]
fn an_expired_pair_is_not_seen() {
    // The cooldown preset keeps the host out of a plain expiry.
    let fixture = Fixture::new(
        3,
        EventSettings {
            expiry_protection: ExpiryProtection::StrikeCooldown,
            ..async_settings()
        },
    );
    let first = fixture.offers(T3);
    fixture.expire_all(T3 + DAY + 1);
    let (person, _, track) = first[0].clone();
    assert!(!SeenRepo::has(fixture.db.conn(), EVENT, &track, &person).unwrap());
    let decision = HostDecisionRepo::list_open(fixture.db.conn(), EVENT).unwrap();
    assert!(decision.is_empty());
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
    // The cooldown ends, and the queue offers the track to another person.
    let after_cooldown = T3 + 2 * DAY + 2;
    let next = fixture.offers(after_cooldown);
    assert!(
        next.iter()
            .any(|(user_id, _, code)| user_id != &person && code == &track),
        "another eligible participant gets the track: {next:?}"
    );
    // The default re-offer rule never returns the pair to that participant.
    for day in 2..=4 {
        let later = offers(
            &dispatch_async_wave(&fixture.db, EVENT, T3 + day * DAY + 3)
                .unwrap()
                .effects,
        );
        assert!(
            !later
                .iter()
                .any(|(user_id, _, code)| user_id == &person && code == &track),
            "the expired pair stays out on day {day}: {later:?}"
        );
    }
}

// scenario: A host re-offer is refused under the never rule
#[test]
fn a_host_reoffer_is_refused_under_the_never_rule() {
    let settings = EventSettings {
        expiry_protection: ExpiryProtection::HostReview,
        reoffer_after_expiry: ReofferAfterExpiry::Never,
        ..async_settings()
    };
    let fixture = Fixture::new(2, settings);
    fixture.offers(T3);
    fixture.expire_all(T3 + DAY + 1);
    let decisions = open_decisions(&fixture.db, EVENT).unwrap();
    let refused =
        decide_expiry(&fixture.db, &decisions[0].id, "reoffer", T3 + DAY + 3).unwrap_err();
    assert!(matches!(refused, EngineError::ReofferNotAllowed));
}

// scenario: The host dismisses all expired offers at once
// scenario: A new expiry after a dismiss opens a new alert
#[test]
fn a_dismiss_keeps_the_track_and_the_strikes_and_a_new_expiry_alerts_again() {
    let settings = EventSettings {
        expiry_protection: ExpiryProtection::HostReview,
        ..async_settings()
    };
    let fixture = Fixture::new(3, settings);
    let first = fixture.offers(T3);
    fixture.expire_all(T3 + DAY + 1);
    let decisions = open_decisions(&fixture.db, EVENT).unwrap();
    assert_eq!(decisions.len(), first.len());

    // One Dismiss per expired offer.
    for decision in &decisions {
        decide_expiry(&fixture.db, &decision.id, "ignore", T3 + DAY + 2).unwrap();
        let closed = HostDecisionRepo::get(fixture.db.conn(), &decision.id)
            .unwrap()
            .unwrap();
        assert_eq!(closed.status, "addressed");
        assert_eq!(closed.reason.as_deref(), Some("ignore"));
    }
    assert!(open_decisions(&fixture.db, EVENT).unwrap().is_empty());
    for (person, _, _) in &first {
        assert_eq!(fixture.state(person).unwrap().strikes, 1, "strikes stay");
        assert_eq!(fixture.readiness(person), Readiness::Ready);
    }

    // The tracks stay in the queue: the next wave offers every expired track.
    let next = fixture.offers(T3 + DAY + 3);
    for (_, _, track) in &first {
        assert!(
            next.iter().any(|offer| &offer.2 == track),
            "track {track} stays in the queue: {next:?}"
        );
    }

    // A new expiry after the dismiss opens a new alert.
    fixture.expire_all(T3 + 2 * DAY + 4);
    let again = open_decisions(&fixture.db, EVENT).unwrap();
    assert_eq!(again.len(), next.len());
    assert!(again.iter().all(|decision| decision.kind == "expiry"));
    assert!(
        again
            .iter()
            .all(|decision| !decisions.iter().any(|old| old.id == decision.id))
    );
}

// scenario: An offer does not deliver a file
#[tokio::test]
async fn an_offer_delivers_the_claim_deadline_and_no_file() {
    let settings = async_settings();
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
    let settings = async_settings();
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
    assert!(caption.contains("edit the file and send it back here."));
    assert!(caption.contains("The deadline is on your track card."));
    assert!(!caption.contains("<t:"), "{caption}");
    // The pair is seen, and the edit deadline starts at the claim time.
    assert!(SeenRepo::has(fixture.db.conn(), EVENT, &track, &person).unwrap());
    let row = AssignmentRepo::get(fixture.db.conn(), &assignment)
        .unwrap()
        .unwrap();
    assert_eq!(row.due_at, Some(due));
    assert_eq!(window, 24 * 60 * 60, "the default edit window is 24 hours");
}

// MSW-153: the queue stops at the claim cap (REQ-ASYNC-004, ClaimsWithinCap).
// scenario: The queue stops offers at the claim cap
#[test]
fn the_queue_stops_offers_at_the_claim_cap() {
    let settings = EventSettings {
        async_claims_per_participant: Some(1),
        ..async_settings()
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

    let next = dispatch_async_wave(&fixture.db, EVENT, T3 + 3).unwrap();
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
    let later = dispatch_async_wave(&fixture.db, EVENT, T3 + 4).unwrap();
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
}

// MSW-156: a pause that commits while a wave waits for the write lock
// stops the offer. The wave reads its inputs inside the write transaction.
// scenario: A pause during a release wave stops the offer
#[test]
fn a_pause_during_a_wave_stops_the_offer() {
    let settings = EventSettings {
        expiry_protection: ExpiryProtection::None,
        ..async_settings()
    };
    let fixture = Fixture::new(3, settings);
    // The start wave expires, so the next wave has tracks to offer.
    fixture.expire_all(T2 + DAY + 1);
    let wave_at = T2 + DAY + 2;
    let path = fixture._directory.path().join("swap.db");
    let wave_db = Db::open(&path).unwrap();
    let host = Db::open(&path).unwrap();
    host.conn().execute_batch("BEGIN IMMEDIATE").unwrap();
    let wave = std::thread::spawn(move || dispatch_async_wave(&wave_db, EVENT, wave_at));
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

// scenario: A paused or cooling-down participant does not count for the late track
#[test]
fn a_paused_or_cooling_participant_does_not_count_for_the_late_track() {
    let settings = EventSettings {
        expiry_protection: ExpiryProtection::StrikeCooldown,
        async_claims_per_participant: Some(1),
        async_late_seeds: Some(true),
        ..async_settings()
    };
    let fixture = Fixture::new(2, settings);
    let first = fixture.offers(T3);
    assert_eq!(first.len(), 2);
    // One participant pauses, and both offers expire, so both are cooling down.
    let paused = first[0].0.clone();
    set_participant_ready(&fixture.db, EVENT, &paused, false, T3 + 10).unwrap();
    fixture.expire_all(T3 + DAY + 1);
    assert_eq!(fixture.readiness(&paused), Readiness::Paused);
    assert!(fixture.state(&paused).unwrap().cooldown_until.is_some());
    assert!(
        fixture.state(&first[1].0).unwrap().cooldown_until.is_some(),
        "the other participant is in cooldown"
    );

    let late = user(7);
    let held = join_with_seed(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: &late,
            display_name: "Late Person",
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &seed_bytes(7),
        },
        T3 + DAY + 2,
    )
    .unwrap();
    assert!(held.held, "the late seed waits for the host");
    let seed = pending_late_seeds(&fixture.db, EVENT).unwrap().remove(0);
    let check = late_seed_feasibility(&fixture.db, EVENT, &seed.id, T3 + DAY + 2).unwrap();
    assert!(!check.allowed, "nobody can claim another track: {check:?}");
    assert_eq!(check.reason_code, Some("capacity_full"));
    assert_eq!(check.track_min_editors, Some(1));
    assert!(matches!(
        accept_late_seed(&fixture.db, EVENT, &seed.id, T3 + DAY + 3),
        Err(EngineError::LateSeedInfeasible(_))
    ));

    // Only the people who can claim count. The paused participant resumes, so
    // one editor remains and the late track fits.
    set_participant_ready(&fixture.db, EVENT, &paused, true, T3 + DAY + 4).unwrap();
    let allowed = late_seed_feasibility(&fixture.db, EVENT, &seed.id, T3 + DAY + 5).unwrap();
    assert!(allowed.allowed, "one ready editor is enough: {allowed:?}");
}

// scenario: Exposure completeness is reported, not forced
#[test]
fn exposure_completeness_reports_the_unexposed_pairs_and_never_forces_them() {
    let settings = EventSettings {
        async_claims_per_participant: Some(6),
        ..async_settings()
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

    let coverage = async_coverage(&fixture.db, EVENT).unwrap();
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
            &dispatch_async_wave(&fixture.db, EVENT, T3 + day * DAY + 2)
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
    let settings = EventSettings {
        expiry_protection: ExpiryProtection::None,
        ..async_settings()
    };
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
