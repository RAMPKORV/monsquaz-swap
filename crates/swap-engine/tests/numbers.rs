//! MSW-285: one number, one source. The mission count, the roster count, the
//! status post, and the handover sheet agree on the same event.

use std::collections::HashSet;

use swap_core::{AssignmentStatus, Membership};
use swap_db::{AssignmentRepo, Db, EventRepo, ParticipantRepo, PlanRepo, SeenRepo, TrackRepo};
use swap_engine::{
    EventSettings, JoinRequest, LeaveActor, Mode, PassthroughPreparer, async_coverage, claim,
    counts, create_event_with_secret, generate_schedule, handover_sheet, join_with_seed,
    leave_event, lock_roster, open_seed_round, set_participant_ready, start_async_event,
    start_event, status_post_text,
};
use swap_files::BlobStore;

const EVENT: &str = "evt-numbers";
const SECRET: &str = "0000000000000000000000000000002a";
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
    /// `fill_ins` people sign up and the host makes them fill-ins, so the
    /// lock keeps them (D-117 drops a plain signup with no track).
    fn new(seeds: usize, fill_ins: usize, settings: EventSettings) -> Self {
        let settings = EventSettings { ..settings };
        let directory = tempfile::tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let db = Db::open_in_memory().unwrap();
        create_event_with_secret(&db, EVENT, "Test Swap", 42, &settings, Some(SECRET), T0).unwrap();
        open_seed_round(&db, EVENT, T2 + 200_000, None, T0).unwrap();
        let fixture = Self {
            db,
            store,
            _directory: directory,
        };
        for index in 0..seeds {
            fixture.join(index);
        }
        for index in 0..fill_ins {
            let user_id = user(seeds + index);
            swap_engine::signup(
                &fixture.db,
                EVENT,
                &user_id,
                &format!("Signup {index}"),
                "Europe/Stockholm",
                3,
                T0,
            )
            .unwrap();
            let mut person = ParticipantRepo::get(fixture.db.conn(), EVENT, &user_id)
                .unwrap()
                .unwrap();
            person.role = swap_core::Role::FillIn;
            ParticipantRepo::upsert(fixture.db.conn(), &person).unwrap();
        }
        fixture
    }

    fn join(&self, index: usize) {
        join_with_seed(
            &self.db,
            &self.store,
            &PassthroughPreparer,
            &JoinRequest {
                event_id: EVENT,
                user_id: &user(index),
                display_name: &format!("Person {index}"),
                timezone: "Europe/Stockholm",
                max_handoffs: 4,
                filename: "seed.it",
                bytes: &seed_bytes(index as u8),
            },
            T1,
        )
        .unwrap();
    }
}

fn user(index: usize) -> String {
    format!("user-{index}")
}

fn seed_bytes(tag: u8) -> Vec<u8> {
    let mut bytes = b"IMPM".to_vec();
    bytes.push(tag);
    bytes.resize(64, tag);
    bytes
}

fn number_after(text: &str, marker: &str) -> usize {
    let rest = text
        .split_once(marker)
        .unwrap_or_else(|| panic!("{marker} is missing in {text}"))
        .1;
    rest.split(|c: char| !c.is_ascii_digit())
        .next()
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| panic!("no number after {marker} in {text}"))
}

/// The roster counts, from the same inputs the host DTO and the status post
/// read.
fn roster(db: &Db) -> counts::RosterCounts {
    let participants = ParticipantRepo::list_for_event(db.conn(), EVENT).unwrap();
    let active = AssignmentRepo::list_active(db.conn(), EVENT).unwrap();
    let holders = counts::holding_ids(&active);
    let late: HashSet<&str> = active
        .iter()
        .filter(|assignment| assignment.status == AssignmentStatus::Overdue)
        .map(|assignment| assignment.participant_id.as_str())
        .collect();
    counts::roster_counts(&participants, &holders, &late)
}

#[test]
fn the_status_post_and_the_handover_sheet_agree_on_one_event() {
    let fixture = Fixture::new(
        6,
        2,
        EventSettings {
            rounds: Some(3),
            ..EventSettings::default()
        },
    );
    lock_roster(&fixture.db, EVENT, T1).unwrap();
    generate_schedule(&fixture.db, EVENT, T2).unwrap();
    start_event(&fixture.db, EVENT, T3).unwrap();
    // One person pauses, so the roster and the post must both leave them out
    // of Ready.
    set_participant_ready(&fixture.db, EVENT, &user(0), false, T4).unwrap();

    let participants = ParticipantRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let expected = roster(&fixture.db);

    let text = status_post_text(&fixture.db, EVENT, T4)
        .unwrap()
        .expect("the status post renders during a live event");

    // People: the mission "People" count and the status post "Joined" agree.
    assert_eq!(
        counts::people(&participants),
        expected.active + expected.gone + expected.fill_ins
    );
    assert_eq!(
        number_after(&text, "Joined "),
        counts::people(&participants)
    );
    // Fill-ins are their own total, never part of active.
    assert_eq!(counts::fill_ins(&participants), 2);
    assert!(expected.fill_ins == 2, "{expected:?}");
    assert_eq!(expected.active, 6, "six seeded participants edit");
    // Ready: the status post uses the roster rule, so the two cannot drift.
    assert_eq!(number_after(&text, "Ready "), expected.ready);
    assert_eq!(expected.ready, 5, "one participant paused");

    // Round total: the post, the handover sheet, and the DTO all read one
    // function.
    let plan = PlanRepo::latest(fixture.db.conn(), EVENT).unwrap();
    let seeds = TrackRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .len();
    let exchanges = plan.as_ref().map(|plan| plan.rounds).unwrap();
    let total = counts::total_rounds(Some(exchanges), true, seeds, Some(3));
    assert_eq!(total, exchanges + 1);
    let sheet = handover_sheet(&fixture.db, EVENT, T4).unwrap();
    assert_eq!(sheet.header.rounds, total);
    // S9: the post starts with the name and the about line.
    let phase = text.lines().nth(2).unwrap();
    assert!(
        phase.contains(&format!("of {total}")),
        "phase {phase} names the same round total"
    );
    assert_eq!(
        sheet.header.gaps, 0,
        "a complete plan has no unplanned cell"
    );

    // A planned cell that a leaver vacates is not an unplanned cell.
    leave_event(&fixture.db, EVENT, &user(1), LeaveActor::Participant, T4).unwrap();
    let after = handover_sheet(&fixture.db, EVENT, T4).unwrap();
    assert_eq!(
        after.header.gaps, 0,
        "the header counts only cells that the plan never filled"
    );
}

#[test]
fn the_queue_lines_use_one_denominator_and_survive_a_leaver() {
    let classic = EventSettings {
        rounds: Some(3),
        ..EventSettings::default()
    };
    let fixture = Fixture::new(10, 0, classic);
    let mut event = EventRepo::get(fixture.db.conn(), EVENT).unwrap().unwrap();
    event.settings_json = serde_json::to_string(&EventSettings {
        mode: Mode::Async,
        async_claims_per_participant: Some(4),
        ..serde_json::from_str(&event.settings_json).unwrap()
    })
    .unwrap();
    fixture
        .db
        .conn()
        .execute(
            "UPDATE events SET settings_json = ?2 WHERE id = ?1",
            [EVENT, &event.settings_json],
        )
        .unwrap();
    lock_roster(&fixture.db, EVENT, T1).unwrap();
    // The start dispatches the first wave (MSW-279).
    let offers = start_async_event(&fixture.db, EVENT, T2).unwrap();
    let (user_id, assignment_id) = offers
        .effects
        .iter()
        .find_map(|effect| match effect {
            swap_engine::Effect::Offer {
                user_id,
                assignment_id,
                ..
            } => Some((user_id.clone(), assignment_id.clone())),
            _ => None,
        })
        .expect("the wave offers at least one turn");
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T3 + 10,
    )
    .unwrap();

    let before = async_coverage(&fixture.db, EVENT).unwrap();
    let participants = ParticipantRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let seen = SeenRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let cap = counts::claim_cap(Some(4), before.tracks);

    // One source for claims, and both DTO names read it.
    assert_eq!(before.claimed_handoffs, counts::claims(&seen));
    assert_eq!(before.exposed_pairs, before.claimed_handoffs);
    // The waiting line is the claims still reachable, not the pair space.
    assert_eq!(
        before.waiting_claims,
        participants.len() * cap - before.exposed_pairs - before.offered_pairs
    );
    assert!(before.waiting_claims < before.possible_pairs);
    // The pair space is the enumeration, so exposed + offered + gaps add up.
    assert_eq!(
        before.exposed_pairs + before.offered_pairs + before.gaps.len(),
        before.possible_pairs
    );

    // A leaver changes both numbers, from the same people list.
    leave_event(
        &fixture.db,
        EVENT,
        &user(9),
        LeaveActor::Participant,
        T3 + 20,
    )
    .unwrap();
    let after = async_coverage(&fixture.db, EVENT).unwrap();
    assert!(after.waiting_claims < before.waiting_claims);
    assert_ne!(after.gaps.len(), before.gaps.len());
    assert_eq!(
        after.exposed_pairs + after.offered_pairs + after.gaps.len(),
        after.possible_pairs,
        "a leaver never breaks the pair sum"
    );
}

#[test]
fn the_status_post_ready_count_excludes_a_holder() {
    let fixture = Fixture::new(
        4,
        0,
        EventSettings {
            rounds: Some(1),
            ..EventSettings::default()
        },
    );
    lock_roster(&fixture.db, EVENT, T1).unwrap();
    generate_schedule(&fixture.db, EVENT, T2).unwrap();
    start_event(&fixture.db, EVENT, T3).unwrap();
    swap_engine::open_round(&fixture.db, EVENT, 0, T4).unwrap();

    let text = status_post_text(&fixture.db, EVENT, T4).unwrap().unwrap();
    let expected = roster(&fixture.db);
    assert_eq!(number_after(&text, "Ready "), expected.ready);

    // An open offer is not a held track, so the person stays Ready.
    let assignment = AssignmentRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|assignment| assignment.status == AssignmentStatus::Offered)
        .expect("the open round offers a turn");
    let participants = ParticipantRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let holder = participants
        .iter()
        .find(|participant| participant.user_id == assignment.participant_id)
        .unwrap();
    assert_eq!(holder.readiness, swap_core::Readiness::Ready);
    assert!(!matches!(
        holder.membership,
        Membership::Left | Membership::Removed
    ));

    let text = status_post_text(&fixture.db, EVENT, T4).unwrap().unwrap();
    let expected = roster(&fixture.db);
    assert_eq!(
        number_after(&text, "Ready "),
        expected.ready,
        "the offer holder stays Ready"
    );
    assert_eq!(expected.ready, participants.len());
}
