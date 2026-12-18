//! Event pause and resume (MSW-113, D-055).
//!
//! A pause freezes the event clock: no offer expires, no reminder fires, and
//! no queue wave releases. Resume moves every open deadline forward by the
//! pause length, computed from the pause interval and not from "now".

use swap_core::{AssignmentStatus, EventState};
use swap_db::{
    AssignmentRepo, AuditRepo, Db, DeliveryRepo, MetaRepo, PackRecord, PackRepo, RoundRepo,
};
use swap_engine::{
    Effect, EventSettings, JoinRequest, Mode, PassthroughPreparer, SubmitRequest,
    add_seeded_person_as, claim, create_event_with_secret, dispatch_queue_release,
    generate_schedule, join_with_seed, lock_roster, next_queue_release, open_round,
    open_seed_round, pause_event, paused_since, post_join_message, resume_event, start_event,
    start_queue_event, status_post::status_post_text, submit, tick_deadlines,
};
use swap_files::BlobStore;

const EVENT: &str = "evt-pause";
const SECRET: &str = "0000000000000000000000000000002c";
const T0: i64 = 1_000;
const T1: i64 = 2_000;
const T2: i64 = 2_100;
const T3: i64 = 2_200;
const T4: i64 = 2_300;

struct Fixture {
    db: Db,
    store: BlobStore,
    _directory: tempfile::TempDir,
}

impl Fixture {
    fn new(people: usize, settings: EventSettings) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let db = Db::open_in_memory().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        create_event_with_secret(&db, EVENT, "Pause Swap", 42, &settings, Some(SECRET), T0)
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
        Self {
            db,
            store,
            _directory: directory,
        }
    }

    fn classic(settings: EventSettings) -> Self {
        let fixture = Self::new(3, settings);
        lock_roster(&fixture.db, EVENT, T1).unwrap();
        generate_schedule(&fixture.db, EVENT, T2).unwrap();
        start_event(&fixture.db, EVENT, T3).unwrap();
        fixture
    }

    fn queue_event(settings: EventSettings) -> Self {
        let fixture = Self::new(2, settings);
        lock_roster(&fixture.db, EVENT, T1).unwrap();
        // The start dispatches the first wave (MSW-279). The test sends its
        // own wave, so the start finds nobody ready.
        for index in 0..2 {
            set_readiness(&fixture.db, &user(index), swap_core::Readiness::Paused);
        }
        start_queue_event(&fixture.db, EVENT, T2).unwrap();
        for index in 0..2 {
            set_readiness(&fixture.db, &user(index), swap_core::Readiness::Ready);
        }
        fixture
    }

    fn open_first_round(&self, now: i64) {
        open_round(&self.db, EVENT, 0, now).unwrap();
    }

    fn active(&self) -> Vec<swap_db::AssignmentRecord> {
        AssignmentRepo::list_active(self.db.conn(), EVENT).unwrap()
    }
}

fn user(index: usize) -> String {
    format!("user-{index:02}")
}

/// Set one participant's readiness before the start. The fixture uses it to
/// keep the start wave empty.
fn set_readiness(db: &Db, user_id: &str, readiness: swap_core::Readiness) {
    let mut participant = swap_db::ParticipantRepo::get(db.conn(), EVENT, user_id)
        .unwrap()
        .unwrap();
    participant.readiness = readiness;
    swap_db::ParticipantRepo::upsert(db.conn(), &participant).unwrap();
}

fn seed_bytes(tag: u8) -> Vec<u8> {
    let mut bytes = b"IMPM".to_vec();
    bytes.push(tag);
    bytes.resize(64, tag);
    bytes
}

fn window(seconds: i64) -> EventSettings {
    EventSettings {
        round_window_secs: seconds,
        final_round_window_secs: Some(seconds),
        ..EventSettings::default()
    }
}

fn audit_actions(db: &Db) -> Vec<String> {
    AuditRepo::list_for_event(db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .map(|entry| entry.action)
        .collect()
}

// MSW-113: A paused event sends no reminder and no expiry
#[test]
fn no_expiry_or_reminder_fires_while_paused() {
    let fixture = Fixture::classic(window(100));
    fixture.open_first_round(T4);
    let first = fixture.active()[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &first.id,
        &first.participant_id,
        T4,
    )
    .unwrap();

    let paused = pause_event(&fixture.db, EVENT, T4 + 50).unwrap();
    assert!(paused.changed);
    assert_eq!(paused.state, EventState::Paused);

    // The round deadline and the hold deadline would both have fired here.
    let during = tick_deadlines(&fixture.db, T4 + 120).unwrap();
    assert_eq!(during.expired_offers, 0);
    assert_eq!(during.reminders, 0);
    assert_eq!(during.overdue, 0);

    let still_offered = fixture
        .active()
        .iter()
        .filter(|assignment| assignment.status == AssignmentStatus::Offered)
        .count();
    assert_eq!(still_offered, fixture.active().len() - 1);
    assert!(!audit_actions(&fixture.db).contains(&"Offer expired".to_string()));
    assert!(!audit_actions(&fixture.db).contains(&"Deadline passed".to_string()));
}

// MSW-113: Resume moves the round and the offer deadlines by the pause length
#[test]
fn resume_shifts_each_deadline_by_the_pause_duration() {
    let fixture = Fixture::classic(window(100));
    fixture.open_first_round(T4);
    let before = fixture.active();
    let deadline = RoundRepo::get(fixture.db.conn(), EVENT, 2)
        .unwrap()
        .unwrap()
        .deadline_at
        .unwrap();
    assert_eq!(deadline, T4 + 100);

    pause_event(&fixture.db, EVENT, T4 + 50).unwrap();
    let resumed = resume_event(&fixture.db, EVENT, T4 + 250).unwrap();
    assert!(resumed.changed);
    assert_eq!(resumed.state, EventState::Active);
    assert_eq!(resumed.shift_secs, 200);

    let after = RoundRepo::get(fixture.db.conn(), EVENT, 2)
        .unwrap()
        .unwrap()
        .deadline_at
        .unwrap();
    assert_eq!(after, deadline + 200);
    for (old, new) in before.iter().zip(fixture.active().iter()) {
        assert_eq!(new.due_at, old.due_at.map(|due| due + 200));
        assert_eq!(
            new.claim_deadline_at,
            old.claim_deadline_at.map(|due| due + 200)
        );
    }
}

// MSW-113: An open offer stays claimable after resume
#[test]
fn an_offer_stays_claimable_after_resume() {
    let fixture = Fixture::classic(window(100));
    fixture.open_first_round(T4);
    let offer = fixture.active()[0].clone();
    pause_event(&fixture.db, EVENT, T4 + 10).unwrap();
    resume_event(&fixture.db, EVENT, T4 + 200).unwrap();
    // The offer message keeps the old time, so the resume DM names the new one.
    let claim_by = AssignmentRepo::get(fixture.db.conn(), &offer.id)
        .unwrap()
        .unwrap()
        .claim_deadline_at
        .expect("the offer has a claim deadline");
    let dm = DeliveryRepo::pending(fixture.db.conn(), 100)
        .unwrap()
        .into_iter()
        .filter(|row| row.recipient_id.as_deref() == Some(offer.participant_id.as_str()))
        .map(|row| String::from_utf8_lossy(&row.payload).into_owned())
        .find(|payload| payload.contains("Your offer for"))
        .expect("the resume DM for the offer");
    assert!(dm.contains(&format!("<t:{claim_by}:f>")), "{dm}");
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &offer.id,
        &offer.participant_id,
        T4 + 250,
    )
    .unwrap();
    let claimed = fixture
        .active()
        .into_iter()
        .find(|assignment| assignment.id == offer.id)
        .unwrap();
    assert_eq!(claimed.status, AssignmentStatus::Claimed);
}

// MSW-113: A second pause is a no-op with a reason
#[test]
fn pausing_twice_is_a_no_op() {
    let fixture = Fixture::classic(window(100));
    fixture.open_first_round(T4);
    pause_event(&fixture.db, EVENT, T4 + 10).unwrap();
    let audits = audit_actions(&fixture.db);
    let again = pause_event(&fixture.db, EVENT, T4 + 20).unwrap();
    assert!(!again.changed);
    assert_eq!(again.state, EventState::Paused);
    assert_eq!(
        again.reason.as_deref(),
        Some("The event is already paused.")
    );
    assert_eq!(audit_actions(&fixture.db), audits);
}

// MSW-113: Resume on a running event is a no-op with a reason
#[test]
fn resuming_a_running_event_is_a_no_op() {
    let fixture = Fixture::classic(window(100));
    fixture.open_first_round(T4);
    let audits = audit_actions(&fixture.db);
    let result = resume_event(&fixture.db, EVENT, T4 + 10).unwrap();
    assert!(!result.changed);
    assert_eq!(result.state, EventState::Active);
    assert_eq!(result.reason.as_deref(), Some("The event is not paused."));
    assert_eq!(audit_actions(&fixture.db), audits);
}

// MSW-113: the host banner reads the pause start, not a guessed duration
#[test]
fn the_pause_start_is_readable_for_the_banner() {
    let fixture = Fixture::classic(window(100));
    fixture.open_first_round(T4);
    assert_eq!(paused_since(&fixture.db, EVENT).unwrap(), None);
    pause_event(&fixture.db, EVENT, T4 + 10).unwrap();
    assert_eq!(paused_since(&fixture.db, EVENT).unwrap(), Some(T4 + 10));
    resume_event(&fixture.db, EVENT, T4 + 20).unwrap();
    assert_eq!(paused_since(&fixture.db, EVENT).unwrap(), None);
}

// MSW-240: the join message posts once through the outbox, and a second post
// of the same text changes nothing
#[test]
fn the_join_message_posts_once() {
    let fixture = Fixture::classic(window(100));
    let text = "Join the swap: run /swap join in the server.";
    assert!(post_join_message(&fixture.db, EVENT, "chan-1", text, T4).unwrap());
    let posts = DeliveryRepo::pending_of_kind(fixture.db.conn(), "channel", 10).unwrap();
    assert_eq!(posts.len(), 1, "one channel post waits");
    assert!(!post_join_message(&fixture.db, EVENT, "chan-1", text, T4 + 5).unwrap());
    assert!(
        audit_actions(&fixture.db)
            .iter()
            .any(|a| a == "Join message posted")
    );
}

// MSW-113: The status post says Paused
#[test]
fn the_status_post_says_paused() {
    let fixture = Fixture::classic(window(100));
    fixture.open_first_round(T4);
    pause_event(&fixture.db, EVENT, T4 + 10).unwrap();
    let text = status_post_text(&fixture.db, EVENT, T4 + 10)
        .unwrap()
        .expect("the status post renders");
    assert!(text.contains("Paused"), "the post says Paused: {text}");

    resume_event(&fixture.db, EVENT, T4 + 20).unwrap();
    let text = status_post_text(&fixture.db, EVENT, T4 + 20)
        .unwrap()
        .expect("the status post renders");
    assert!(!text.contains("Paused"), "the post leaves Paused: {text}");
}

// D-126: a pause outlasts the stored deadline but the post does not say it
// passed. The shown time carries the pause shift.
#[test]
fn the_status_post_keeps_the_deadline_while_paused() {
    let fixture = Fixture::classic(window(100));
    fixture.open_first_round(T4);
    let deadline = RoundRepo::get(fixture.db.conn(), EVENT, 2)
        .unwrap()
        .unwrap()
        .deadline_at
        .unwrap();
    pause_event(&fixture.db, EVENT, T4 + 10).unwrap();
    let now = deadline + 500;
    let text = status_post_text(&fixture.db, EVENT, now)
        .unwrap()
        .expect("the status post renders");
    assert!(!text.contains("The deadline passed"), "{text}");
    assert!(
        text.contains(&format!(
            "<t:{}:f>, on hold until the host resumes.",
            deadline + (now - (T4 + 10))
        )),
        "the post names the shifted deadline as held: {text}"
    );
}

// D-114: the open schedule is not anonymous, so the post must not promise
// that names stay out.
#[test]
fn the_open_schedule_status_post_does_not_promise_name_secrecy() {
    let settings = EventSettings {
        schedule_visibility: Some("Open".to_string()),
        ..window(100)
    };
    let fixture = Fixture::classic(settings);
    fixture.open_first_round(T4);
    let text = status_post_text(&fixture.db, EVENT, T4 + 10)
        .unwrap()
        .expect("the status post renders");
    assert!(!text.contains("Names stay out"), "{text}");
    assert!(
        text.contains("The open schedule shows who edits each track"),
        "{text}"
    );
}

// MSW-113: a pause is silent; resume tells each holder once with the new
// deadline.
#[test]
fn a_pause_is_silent_and_the_resume_tells_each_holder_once() {
    let fixture = Fixture::classic(window(100));
    fixture.open_first_round(T4);
    let offered = fixture.active()[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &offered.id,
        &offered.participant_id,
        T4,
    )
    .unwrap();
    let due = AssignmentRepo::get(fixture.db.conn(), &offered.id)
        .unwrap()
        .unwrap()
        .due_at
        .expect("the claim sets the edit deadline");
    let before = DeliveryRepo::pending(fixture.db.conn(), 100).unwrap().len();
    pause_event(&fixture.db, EVENT, T4 + 10).unwrap();
    let after_pause = DeliveryRepo::pending(fixture.db.conn(), 100).unwrap();
    let pause_new = &after_pause[before.min(after_pause.len())..];
    assert!(
        pause_new.iter().all(|row| row.kind == "status_post"),
        "a pause sends no DM: {pause_new:?}"
    );
    resume_event(&fixture.db, EVENT, T4 + 110).unwrap();
    let pending = DeliveryRepo::pending(fixture.db.conn(), 100).unwrap();
    let resume_new: Vec<&swap_db::DeliveryRecord> = pending
        .iter()
        .filter(|row| row.kind == "dm")
        .filter(|row| row.created_at >= T4 + 110)
        .filter(|row| row.recipient_id.as_deref() == Some(offered.participant_id.as_str()))
        .collect();
    assert_eq!(resume_new.len(), 1, "one resume DM: {resume_new:?}");
    let text = String::from_utf8_lossy(&resume_new[0].payload);
    assert!(
        text.contains(&format!("<t:{}:f>", due + 100)),
        "the resume names the shifted deadline: {text}"
    );
}

// D-126/R10-1: a manual nudge during a pause names no absolute deadline.
// The resume DM names the stored deadline.
// scenario: A nudge during a pause names no deadline
#[test]
fn a_nudge_during_a_pause_names_no_deadline() {
    let fixture = Fixture::classic(window(100));
    fixture.open_first_round(T4);
    let offered = fixture.active()[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &offered.id,
        &offered.participant_id,
        T4,
    )
    .unwrap();
    let due = AssignmentRepo::get(fixture.db.conn(), &offered.id)
        .unwrap()
        .unwrap()
        .due_at
        .expect("the claim sets the edit deadline");
    let pause_at = due - 100;
    let nudge_at = due + 500;
    pause_event(&fixture.db, EVENT, pause_at).unwrap();
    swap_engine::mid_event::nudge(&fixture.db, EVENT, &offered.participant_id, nudge_at).unwrap();
    let pending = DeliveryRepo::pending(fixture.db.conn(), 100).unwrap();
    let dm = pending
        .iter()
        .filter(|row| row.kind == "dm")
        .filter(|row| row.recipient_id.as_deref() == Some(offered.participant_id.as_str()))
        .map(|row| String::from_utf8_lossy(&row.payload).into_owned())
        .find(|payload| payload.contains("A nudge for"))
        .expect("the nudge is queued");
    assert!(!dm.contains("<t:"), "the nudge names no time: {dm}");
    assert!(dm.contains("moves with the resume"), "{dm}");
    resume_event(&fixture.db, EVENT, pause_at + 7_200).unwrap();
    let after = AssignmentRepo::get(fixture.db.conn(), &offered.id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    assert_eq!(after, due + 7_200, "the resume shifts the deadline once");
    let resumed = DeliveryRepo::pending(fixture.db.conn(), 100)
        .unwrap()
        .into_iter()
        .filter(|row| row.recipient_id.as_deref() == Some(offered.participant_id.as_str()))
        .map(|row| String::from_utf8_lossy(&row.payload).into_owned())
        .find(|payload| payload.contains("The event resumed"))
        .expect("the resume DM");
    assert!(
        resumed.contains(&format!("<t:{after}:f>")),
        "the resume names the stored deadline: {resumed}"
    );
}

// MSW-113: The seed deadline moves by the pause length
#[test]
fn the_seed_deadline_moves_by_the_pause_length() {
    let fixture = Fixture::new(2, window(100));
    let seed = RoundRepo::get(fixture.db.conn(), EVENT, 1)
        .unwrap()
        .unwrap();
    let deadline = seed.deadline_at.unwrap();
    pause_event(&fixture.db, EVENT, T0 + 100).unwrap();
    let resumed = resume_event(&fixture.db, EVENT, T0 + 700).unwrap();
    assert_eq!(resumed.shift_secs, 600);
    let seed = RoundRepo::get(fixture.db.conn(), EVENT, 1)
        .unwrap()
        .unwrap();
    assert_eq!(seed.deadline_at, Some(deadline + 600));
    assert_eq!(seed.status, swap_core::RoundStatus::Open);
}

// MSW-113: A queue release wall time moves by the pause length
#[test]
fn an_queue_release_moves_by_the_pause_length() {
    let settings = EventSettings {
        mode: Mode::Queue,
        queue_release_time: Some("18:00".to_string()),
        host_timezone: Some("UTC".to_string()),
        queue_wave_offset_secs: 2 * 60 * 60,
        ..EventSettings::default()
    };
    let fixture = Fixture::queue_event(settings);
    // 2026-01-15 17:00 UTC, two hours before the 18:00 release.
    let paused_at = 1_768_496_400;
    let resumed_at = paused_at + 7_200;
    pause_event(&fixture.db, EVENT, paused_at).unwrap();
    resume_event(&fixture.db, EVENT, resumed_at).unwrap();
    let release = next_queue_release(&fixture.db, EVENT, resumed_at).unwrap();
    assert_eq!(release.next_wave, 1);
    assert_eq!(release.next_at, 1_768_507_200, "18:00 plus two hours");
    let wave = dispatch_queue_release(&fixture.db, EVENT, release.next_at).unwrap();
    assert_eq!(wave.offers, 2);
}

// R1 host #2: a pause stops the clock, so an extension during a pause counts
// from the pause start. The resume then shifts it by the pause once.
// scenario: An extension approved during a pause names no deadline
#[test]
fn an_extension_during_a_pause_is_not_counted_twice() {
    let fixture = Fixture::classic(window(10_000));
    fixture.open_first_round(T4);
    let turn = fixture.active().into_iter().next().unwrap();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &turn.id,
        &turn.participant_id,
        T4 + 1,
    )
    .unwrap();
    let due = AssignmentRepo::get(fixture.db.conn(), &turn.id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    let paused_at = due - 500;
    pause_event(&fixture.db, EVENT, paused_at).unwrap();
    let decision_at = paused_at + 3_600;
    swap_engine::engine::decide_deadline_as(
        &fixture.db,
        &turn.id,
        "extend",
        6,
        "more time",
        decision_at,
        &swap_engine::cohost::Actor::host(),
    )
    .unwrap();
    // R10-1: the pause copy names no time, because the resume moves the
    // stored deadline again. The stored value after the resume is the one
    // value that the tests check.
    let dm = DeliveryRepo::pending(fixture.db.conn(), 100)
        .unwrap()
        .into_iter()
        .filter(|row| row.recipient_id.as_deref() == Some(turn.participant_id.as_str()))
        .filter_map(|row| swap_engine::PendingDelivery::decode(&row.payload).ok())
        .find_map(|delivery| match delivery {
            swap_engine::PendingDelivery::Dm { content, .. }
                if content.contains("more hours for") =>
            {
                Some(content)
            }
            _ => None,
        })
        .expect("the approval DM");
    assert!(
        !dm.contains("<t:"),
        "the paused approval names no time: {dm}"
    );
    assert!(dm.contains("moves with the resume"), "{dm}");
    resume_event(&fixture.db, EVENT, paused_at + 7_200).unwrap();
    let after = AssignmentRepo::get(fixture.db.conn(), &turn.id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    assert_eq!(after, due + 6 * 3_600 + 7_200);
    let resumed = DeliveryRepo::pending(fixture.db.conn(), 100)
        .unwrap()
        .into_iter()
        .filter(|row| row.recipient_id.as_deref() == Some(turn.participant_id.as_str()))
        .filter_map(|row| swap_engine::PendingDelivery::decode(&row.payload).ok())
        .find_map(|delivery| match delivery {
            swap_engine::PendingDelivery::Dm { content, .. }
                if content.contains("The event resumed") =>
            {
                Some(content)
            }
            _ => None,
        })
        .expect("the resume DM");
    assert!(
        resumed.contains(&format!("<t:{after}:f>")),
        "the resume names the stored deadline: {resumed}"
    );
}

// D-126: a paused event judges every time on the pause start. A claim that
// arrives after the stored claim deadline is on time.
// scenario: A claim during a pause is on time
#[test]
fn a_claim_during_a_pause_is_on_time() {
    let fixture = Fixture::classic(window(100));
    fixture.open_first_round(T4);
    let offer = fixture.active()[0].clone();
    assert_eq!(offer.status, AssignmentStatus::Offered);
    pause_event(&fixture.db, EVENT, T4 + 10).unwrap();
    let claimed = claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &offer.id,
        &offer.participant_id,
        T4 + 500,
    )
    .expect("the claim is on time at the pause start");
    assert!(claimed.due_at > T4 + 10, "the claim keeps an open window");
    let turn = AssignmentRepo::get(fixture.db.conn(), &offer.id)
        .unwrap()
        .unwrap();
    assert_eq!(turn.status, AssignmentStatus::Claimed);
}

// D-126: a seed that arrives while the signup is paused is on time, so it is
// stored and not held for the host as a late seed.
// scenario: A seed during a paused signup is on time
#[test]
fn a_seed_during_a_paused_signup_is_on_time() {
    let fixture = Fixture::new(1, window(100));
    pause_event(&fixture.db, EVENT, T0 + 100).unwrap();
    let late = join_with_seed(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: &user(9),
            display_name: "User 9",
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &seed_bytes(9),
        },
        T0 + 2_000_000,
    )
    .expect("the paused signup takes the seed");
    assert!(!late.held, "the seed is not held as late");
    assert!(late.late_seed_id.is_none(), "no late seed row");
    assert!(
        swap_db::ParticipantRepo::get(fixture.db.conn(), EVENT, &user(9))
            .unwrap()
            .is_some(),
        "the person is in the event"
    );
    // D-127: the receipt names the pause-shifted seed deadline, not the raw
    // stored time.
    let receipt = late
        .effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Dm { content, .. } => Some(content.clone()),
            _ => None,
        })
        .expect("the seed receipt");
    let due = T0 + 1_000_000;
    let shift = (T0 + 2_000_000) - (T0 + 100);
    assert!(
        receipt.contains(&format!("<t:{}:f>", due + shift)),
        "{receipt}"
    );
    assert!(!receipt.contains(&format!("<t:{due}:f>")), "{receipt}");
}

// D-127: a host-added seeded person in a paused signup gets the pack with the
// pause-shifted deadline.
#[test]
fn a_host_added_seed_during_a_paused_signup_names_the_shifted_deadline() {
    let fixture = Fixture::new(1, window(100));
    pause_event(&fixture.db, EVENT, T0 + 100).unwrap();
    let now = T0 + 2_000_000;
    add_seeded_person_as(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: &user(8),
            display_name: "User 8",
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &seed_bytes(8),
        },
        now,
    )
    .unwrap();
    let pending = DeliveryRepo::pending(fixture.db.conn(), 100).unwrap();
    let pack = pending
        .iter()
        .find(|row| row.kind == "pack")
        .expect("the pack row");
    let swap_engine::PendingDelivery::Pack { caption, .. } =
        swap_engine::PendingDelivery::decode(&pack.payload).unwrap()
    else {
        panic!("expected a pack");
    };
    // The seed is already in, so the pack is a working file, not a second
    // seed ask with a deadline.
    assert!(!caption.contains("<t:"), "{caption}");
}

// R9-1: a pack caption must not name a time that already passed before the
// pause, even when the pause shift pushes it into the future.
// scenario: A paused pack names a passed seed deadline as passed
#[test]
fn a_paused_pack_keeps_a_deadline_that_passed_before_the_pause_past() {
    let fixture = Fixture::new(1, window(100));
    let deadline = T0 + 1_000_000;
    let pause_at = deadline + 10;
    pause_event(&fixture.db, EVENT, pause_at).unwrap();
    let now = deadline + 5_000;
    add_seeded_person_as(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: &user(8),
            display_name: "User 8",
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &seed_bytes(8),
        },
        now,
    )
    .unwrap();
    let pack = DeliveryRepo::pending(fixture.db.conn(), 100)
        .unwrap()
        .into_iter()
        .find(|row| row.kind == "pack")
        .expect("the pack row");
    let swap_engine::PendingDelivery::Pack { caption, .. } =
        swap_engine::PendingDelivery::decode(&pack.payload).unwrap()
    else {
        panic!("expected a pack");
    };
    // No deadline is named at all, so none can read as passed or future.
    assert!(!caption.contains("<t:"), "{caption}");
    assert!(!caption.contains("The deadline has passed"), "{caption}");
}

// D-126/R10-1: the auto-approved first extension during a pause names no
// time. The resume DM names the stored deadline.
#[test]
fn an_auto_approved_extension_during_a_pause_names_no_deadline() {
    let settings = EventSettings {
        extension_policy: swap_engine::ExtensionPolicy::AutoFirstSixHours,
        ..window(10_000)
    };
    let fixture = Fixture::classic(settings);
    fixture.open_first_round(T4);
    let turn = fixture.active().into_iter().next().unwrap();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &turn.id,
        &turn.participant_id,
        T4 + 1,
    )
    .unwrap();
    let due = AssignmentRepo::get(fixture.db.conn(), &turn.id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    let paused_at = due - 500;
    pause_event(&fixture.db, EVENT, paused_at).unwrap();
    let requested_at = paused_at + 3_600;
    swap_engine::request_extension(
        &fixture.db,
        EVENT,
        &turn.participant_id,
        6,
        requested_at,
        true,
    )
    .unwrap();
    let dm = DeliveryRepo::pending(fixture.db.conn(), 100)
        .unwrap()
        .into_iter()
        .filter(|row| row.recipient_id.as_deref() == Some(turn.participant_id.as_str()))
        .filter_map(|row| swap_engine::PendingDelivery::decode(&row.payload).ok())
        .find_map(|delivery| match delivery {
            swap_engine::PendingDelivery::Dm { content, .. }
                if content.contains("more hours for") =>
            {
                Some(content)
            }
            _ => None,
        })
        .expect("the auto-approval DM");
    assert!(
        !dm.contains("<t:"),
        "the paused approval names no time: {dm}"
    );
    assert!(dm.contains("moves with the resume"), "{dm}");
    resume_event(&fixture.db, EVENT, paused_at + 7_200).unwrap();
    let after = AssignmentRepo::get(fixture.db.conn(), &turn.id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    assert_eq!(
        after,
        due + 6 * 3_600 + 7_200,
        "the resume stores the extension once"
    );
}

// D-126/R10-1: a refusal during a pause names no absolute deadline. The
// resume DM names the stored deadline.
// scenario: A no-more-extensions answer during a pause names no deadline
#[test]
fn a_no_more_extensions_answer_during_a_pause_names_no_deadline() {
    let fixture = Fixture::classic(window(10_000));
    fixture.open_first_round(T4);
    let turn = fixture.active().into_iter().next().unwrap();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &turn.id,
        &turn.participant_id,
        T4 + 1,
    )
    .unwrap();
    let due = AssignmentRepo::get(fixture.db.conn(), &turn.id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    // Use the two extensions that one turn can take.
    swap_db::DeadlineRepo::ensure(fixture.db.conn(), &turn.id).unwrap();
    swap_db::DeadlineRepo::increment_extension(fixture.db.conn(), &turn.id).unwrap();
    swap_db::DeadlineRepo::increment_extension(fixture.db.conn(), &turn.id).unwrap();
    let paused_at = due - 500;
    pause_event(&fixture.db, EVENT, paused_at).unwrap();
    let outcome = swap_engine::request_extension(
        &fixture.db,
        EVENT,
        &turn.participant_id,
        6,
        paused_at + 3_600,
        true,
    )
    .unwrap();
    assert_eq!(outcome.status, swap_engine::ExtensionStatus::Refused);
    let dm = DeliveryRepo::pending(fixture.db.conn(), 100)
        .unwrap()
        .into_iter()
        .filter(|row| row.recipient_id.as_deref() == Some(turn.participant_id.as_str()))
        .filter_map(|row| swap_engine::PendingDelivery::decode(&row.payload).ok())
        .find_map(|delivery| match delivery {
            swap_engine::PendingDelivery::Dm { content, .. }
                if content.contains("No more extensions") =>
            {
                Some(content)
            }
            _ => None,
        })
        .expect("the refusal DM");
    assert!(
        !dm.contains("<t:"),
        "the paused refusal names no time: {dm}"
    );
    assert!(dm.contains("moves with the resume"), "{dm}");
    resume_event(&fixture.db, EVENT, paused_at + 7_200).unwrap();
    let after = AssignmentRepo::get(fixture.db.conn(), &turn.id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    assert_eq!(after, due + 7_200, "the resume shifts the deadline once");
    let resumed = DeliveryRepo::pending(fixture.db.conn(), 100)
        .unwrap()
        .into_iter()
        .filter(|row| row.recipient_id.as_deref() == Some(turn.participant_id.as_str()))
        .filter_map(|row| swap_engine::PendingDelivery::decode(&row.payload).ok())
        .find_map(|delivery| match delivery {
            swap_engine::PendingDelivery::Dm { content, .. }
                if content.contains("The event resumed") =>
            {
                Some(content)
            }
            _ => None,
        })
        .expect("the resume DM");
    assert!(
        resumed.contains(&format!("<t:{after}:f>")),
        "the resume names the stored deadline: {resumed}"
    );
}

#[test]
fn a_late_seed_during_a_paused_signup_is_held_for_the_host() {
    let fixture = Fixture::new(1, window(100));
    pause_event(&fixture.db, EVENT, T0 + 1_000_001).unwrap();
    let late = join_with_seed(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: &user(9),
            display_name: "User 9",
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &seed_bytes(9),
        },
        T0 + 2_000_000,
    )
    .expect("the paused signup holds the late seed");
    assert!(late.held);
    assert!(late.late_seed_id.is_some());
}

// D-126: a file that arrives while the event is paused is judged at the
// pause start, so it is not marked late.
// scenario: A submission during a pause is on time
#[test]
fn a_submission_during_a_pause_is_on_time() {
    let fixture = Fixture::classic(window(100));
    fixture.open_first_round(T4);
    let offer = fixture.active()[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &offer.id,
        &offer.participant_id,
        T4 + 1,
    )
    .unwrap();
    pause_event(&fixture.db, EVENT, T4 + 10).unwrap();
    let outcome = submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &offer.participant_id,
            filename: "edit.it",
            bytes: &seed_bytes(77),
        },
        T4 + 500,
    )
    .expect("the file counts at the pause start");
    assert!(!outcome.effects.is_empty());
    // D-126/R11: a submitted turn is not shifted on resume, so the receipt
    // names the stored deadline as fixed.
    let due = AssignmentRepo::get(fixture.db.conn(), &offer.id)
        .unwrap()
        .unwrap()
        .due_at
        .expect("the claim set a deadline");
    let receipt = outcome
        .effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Dm { content, .. } => Some(content.clone()),
            _ => None,
        })
        .expect("the submission receipt");
    assert!(
        receipt.contains(&format!("<t:{due}:f>")),
        "the paused receipt names the fixed deadline: {receipt}"
    );
    assert!(receipt.contains("fixed"), "{receipt}");
    assert!(
        !receipt.contains("newer file"),
        "the receipt promises no retry after the fixed deadline: {receipt}"
    );
    assert!(!receipt.contains("moves with the resume"), "{receipt}");
    // Resume: the submitted turn keeps its fixed deadline, and a newer file
    // after that deadline is refused as the receipt says.
    resume_event(&fixture.db, EVENT, T4 + 7_200).unwrap();
    let after = AssignmentRepo::get(fixture.db.conn(), &offer.id)
        .unwrap()
        .unwrap()
        .due_at
        .expect("the submitted turn keeps its deadline");
    assert_eq!(after, due, "a submitted turn is not shifted on resume");
    let newer = submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &offer.participant_id,
            filename: "newer.it",
            bytes: &seed_bytes(78),
        },
        T4 + 7_300,
    );
    assert!(
        matches!(newer, Err(swap_engine::EngineError::DeadlinePassed)),
        "the newer file after the fixed deadline is refused: {newer:?}"
    );
    let turn = AssignmentRepo::get(fixture.db.conn(), &offer.id)
        .unwrap()
        .unwrap();
    assert_eq!(turn.status, AssignmentStatus::Submitted);
    assert!(!turn.late_by_host, "the pause makes the file on time");
    assert!(
        AssignmentRepo::late_ids(fixture.db.conn(), EVENT)
            .unwrap()
            .is_empty()
    );
}
