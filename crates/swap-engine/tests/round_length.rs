//! Change the length of a round that has not opened (MSW-114).
//!
//! The host changes the length from the next unopened round onward. The plan
//! and the assignments stay. Every affected deadline moves by the delta. One
//! audit entry and one announcement carry the change.

use swap_core::{EventState, Membership, Readiness, Role};
use swap_db::{
    AssignmentRepo, AuditRepo, Db, DeliveryRepo, EventRepo, ParticipantRecord, ParticipantRepo,
    PlanRepo, RoundRepo,
};
use swap_engine::{
    EventSettings, JoinRequest, PassthroughPreparer, RoundLengthOutcome, RoundLengthReason,
    change_round_length, create_event_with_secret, generate_schedule, join_with_seed, lock_roster,
    open_seed_round, start_event_with_channel,
};
use swap_files::BlobStore;

const EVENT: &str = "evt-1";
const SECRET: &str = "0000000000000000000000000000002a";
const CHANNEL: &str = "chan-1";
const T0: i64 = 1_000;
const T1: i64 = 2_000;
const T2: i64 = 2_100;
const T3: i64 = 2_200;
const HOUR: i64 = 3_600;

fn seed_bytes(tag: u8) -> Vec<u8> {
    let mut bytes = b"IMPM".to_vec();
    bytes.push(tag);
    bytes.resize(64, tag);
    bytes
}

struct Fixture {
    db: Db,
    _directory: tempfile::TempDir,
}

impl Fixture {
    /// A classic event in Signup with `seeds` seeded tracks.
    fn seeded(seeds: usize) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let db = Db::open(directory.path().join("swap.db")).unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let settings = EventSettings {
            ..EventSettings::default()
        };
        create_event_with_secret(&db, EVENT, "Winter Swap", 42, &settings, Some(SECRET), T0)
            .unwrap();
        open_seed_round(&db, EVENT, T0 + 1_000_000, None, T0).unwrap();
        for index in 0..seeds {
            join_with_seed(
                &db,
                &store,
                &PassthroughPreparer,
                &JoinRequest {
                    event_id: EVENT,
                    user_id: &format!("u-{index}"),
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
        Self {
            db,
            _directory: directory,
        }
    }

    /// The same fixture with the roster locked, the plan generated, and the
    /// event started in a channel.
    fn started(seeds: usize) -> Self {
        let fixture = Self::seeded(seeds);
        lock_roster(&fixture.db, EVENT, T1).unwrap();
        generate_schedule(&fixture.db, EVENT, T2).unwrap();
        start_event_with_channel(&fixture.db, EVENT, Some(CHANNEL), T3).unwrap();
        fixture
    }

    /// The deadlines of the exchange rounds. The seed round keeps its own.
    fn deadlines(&self) -> Vec<(u32, Option<i64>)> {
        RoundRepo::list_for_event(self.db.conn(), EVENT)
            .unwrap()
            .into_iter()
            .filter(|round| round.kind == swap_core::RoundKind::Exchange)
            .map(|round| (round.round_no, round.deadline_at))
            .collect()
    }

    fn settings(&self) -> EventSettings {
        let event = EventRepo::get(self.db.conn(), EVENT).unwrap().unwrap();
        serde_json::from_str(&event.settings_json).unwrap()
    }

    fn audit(&self) -> Vec<swap_db::AuditRecord> {
        AuditRepo::list_for_event(self.db.conn(), EVENT).unwrap()
    }

    /// The pending announcement rows of one kind.
    fn announced(&self, kind: &str) -> Vec<swap_db::DeliveryRecord> {
        DeliveryRepo::pending(self.db.conn(), 1_000)
            .unwrap()
            .into_iter()
            .filter(|row| row.kind == kind)
            .collect()
    }
}

fn change(fixture: &Fixture, from_round: Option<u32>, hours: i64) -> RoundLengthOutcome {
    change_round_length(
        &fixture.db,
        EVENT,
        from_round,
        hours * HOUR,
        RoundLengthReason::GroupNeedsTime,
        "Host",
        T3 + 10,
    )
    .unwrap()
}

#[test]
fn the_next_round_length_moves_later_deadlines_and_keeps_the_plan() {
    let fixture = Fixture::started(5);
    assert_eq!(fixture.settings().round_window_secs, 24 * HOUR);
    let before = fixture.deadlines();
    let plan = PlanRepo::latest(fixture.db.conn(), EVENT).unwrap().unwrap();
    let assignments = PlanRepo::list_assignments(fixture.db.conn(), EVENT, plan.version).unwrap();
    assert_eq!(fixture.settings().rounds, None);

    let outcome = change(&fixture, None, 36);

    assert_eq!(outcome.from_round, 2);
    assert_eq!(outcome.to_round, 5);
    assert_eq!(outcome.delta_secs, 12 * HOUR);
    assert_eq!(outcome.shifted, 4);
    let after = fixture.deadlines();
    // R2 keeps its start and each later round is one new length behind it,
    // so R2 moves by one delta, R3 by two, and so on.
    for (index, ((round, before), (_, after))) in before.iter().zip(after.iter()).enumerate() {
        assert_eq!(
            *after,
            Some(before.unwrap() + (index as i64 + 1) * 12 * HOUR),
            "round {round} keeps the chain"
        );
    }
    // The plan and its assignments are identical.
    let plan_after = PlanRepo::latest(fixture.db.conn(), EVENT).unwrap().unwrap();
    assert_eq!(plan_after.version, plan.version);
    assert_eq!(plan_after.rounds, plan.rounds);
    assert_eq!(
        PlanRepo::list_assignments(fixture.db.conn(), EVENT, plan_after.version).unwrap(),
        assignments
    );
    assert_eq!(fixture.settings().round_window_secs, 36 * HOUR);
    // Every round is still planned, so a later opening uses the new length.
    assert!(
        RoundRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .iter()
            .all(|round| round.status != swap_core::RoundStatus::Open)
    );
    let reveal = EventRepo::reveal_at(fixture.db.conn(), EVENT)
        .unwrap()
        .unwrap();
    // Four 24-hour rounds (the final round follows the round window), then
    // the final round's chained shift of four deltas.
    assert_eq!(reveal, T3 + 4 * 24 * HOUR + 4 * 12 * HOUR);
}

#[test]
fn an_open_round_refuses_and_the_next_round_still_changes() {
    let fixture = Fixture::started(4);
    swap_engine::open_round(&fixture.db, EVENT, 0, T3 + 10).unwrap();
    let before = fixture.deadlines();
    let open_deadline = before
        .iter()
        .find(|(round, _)| *round == 2)
        .unwrap()
        .1
        .unwrap();

    let error = change_round_length(
        &fixture.db,
        EVENT,
        Some(2),
        36 * HOUR,
        RoundLengthReason::Holiday,
        "Host",
        T3 + 20,
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Round 2 is open, so its length stays. Change the length from the next round."
    );
    assert_eq!(fixture.deadlines(), before);

    // The next round onward still changes, and the open round keeps its day.
    change(&fixture, None, 36);
    let after = fixture.deadlines();
    assert_eq!(
        after
            .iter()
            .find(|(round, _)| *round == 2)
            .unwrap()
            .1
            .unwrap(),
        open_deadline
    );
    assert_eq!(
        after
            .iter()
            .find(|(round, _)| *round == 3)
            .unwrap()
            .1
            .unwrap(),
        before
            .iter()
            .find(|(round, _)| *round == 3)
            .unwrap()
            .1
            .unwrap()
            + 12 * HOUR
    );
}

#[test]
fn a_length_below_the_phase_chain_names_the_bound() {
    let fixture = Fixture::started(3);
    let before = fixture.deadlines();

    let error = change_round_length(
        &fixture.db,
        EVENT,
        None,
        12 * HOUR,
        RoundLengthReason::Other,
        "Host",
        T3 + 10,
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "The round must last at least 24 hours: the claim window. Pick 24 hours to 336 hours."
    );
    assert_eq!(fixture.deadlines(), before);
    assert_eq!(fixture.settings().round_window_secs, 24 * HOUR);

    // The queue round is the edit window after a claim, so one hour is the
    // bound there.
    assert_eq!(swap_engine::MIN_ROUND_SECS, HOUR);
}

#[test]
fn the_change_writes_one_audit_entry_and_announces_once() {
    let fixture = Fixture::started(4);
    let people = ParticipantRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .len();
    assert_eq!(people, 4);

    let channels = fixture.announced("channel").len();
    let dms_before = fixture.announced("dm").len();
    change(&fixture, None, 36);
    assert_eq!(
        fixture.announced("channel").len(),
        channels + 1,
        "one channel note"
    );

    let entries: Vec<_> = fixture
        .audit()
        .into_iter()
        .filter(|entry| entry.action == "Round length changed")
        .collect();
    assert_eq!(entries.len(), 1, "{entries:?}");
    let entry = &entries[0];
    assert_eq!(entry.actor, "Host");
    assert_eq!(entry.subject.as_deref(), Some("R2–R4"));
    let detail: serde_json::Value = serde_json::from_str(&entry.detail_json).unwrap();
    assert_eq!(detail["roundFrom"], 2);
    assert_eq!(detail["roundTo"], 4);
    assert_eq!(detail["oldSecs"], 24 * HOUR);
    assert_eq!(detail["newSecs"], 36 * HOUR);
    assert_eq!(detail["reason"], "group_needs_time");

    // The start note is already in the outbox. The change adds one more.
    assert_eq!(
        fixture.announced("dm").len(),
        dms_before + people,
        "one DM for each holder"
    );

    // A second save with the same length writes nothing new.
    let again = change(&fixture, None, 36);
    assert_eq!(again.delta_secs, 0);
    assert_eq!(again.announced, 0);
    assert_eq!(
        fixture
            .audit()
            .into_iter()
            .filter(|entry| entry.action == "Round length changed")
            .count(),
        1
    );
    assert_eq!(fixture.announced("channel").len(), channels + 1);
    assert_eq!(fixture.announced("dm").len(), dms_before + people);
}

#[test]
fn a_planned_holder_record_stays_untouched() {
    // The roster keeps its role and readiness through the change.
    let fixture = Fixture::started(3);
    let before = ParticipantRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    change(&fixture, None, 30);
    let after = ParticipantRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    assert_eq!(before, after);
    assert!(after.iter().all(|person: &ParticipantRecord| {
        person.role == Role::Participant
            && person.membership == Membership::Active
            && person.readiness == Readiness::Ready
    }));
    assert_eq!(
        EventRepo::get(fixture.db.conn(), EVENT)
            .unwrap()
            .unwrap()
            .state,
        EventState::Active
    );
    let plan = PlanRepo::latest(fixture.db.conn(), EVENT).unwrap().unwrap();
    assert!(
        !PlanRepo::list_assignments(fixture.db.conn(), EVENT, plan.version)
            .unwrap()
            .is_empty()
    );
    assert!(
        AssignmentRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .is_empty(),
        "no round is open, so no holder exists yet"
    );
}
