//! Fill-in behaviour: eligibility, the no-repeat guard at offer time, the
//! host-set due time, and the fill-in flows.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use swap_core::{AssignmentStatus, HoleReason, Membership, Readiness, Role, RoundStatus};
use swap_db::{
    AssignmentRepo, AuditRepo, Db, ExpiredPairRecord, ExpiredPairRepo, FillInChainRepo,
    HostDecisionRepo, MetaRepo, PackRecord, PackRepo, ParticipantRecord, ParticipantRepo,
    PlanAssignmentRecord, PlanRepo, RoundRepo, SeenRepo, TrackRepo,
};
use swap_discord::FakeDiscord;
use swap_engine::{
    DeliveryWorker, Effect, EngineError, EventSettings, FillInFlow, FillInTier, JoinRequest,
    LeaveActor, PassthroughPreparer, SubmitRequest, assign_fill_in, claim,
    create_event_with_secret, event_status, fill_in_available, fill_in_candidates, fill_in_review,
    generate_schedule, join_with_seed, leave_event, lock_roster, move_round_deadline, open_round,
    open_seed_round, participant_schedule, pass_fill_in_unchanged, pause_event, resume_event,
    reveal_package, round_holes, set_track_title, skip, start_event, start_event_accepting_gaps,
    start_fill_in_list, submit, tick_deadlines,
};
use swap_files::BlobStore;
const EVENT: &str = "evt-1";
const SECRET: &str = "0000000000000000000000000000002a";
const T0: i64 = 1_000;
const T1: i64 = 2_000;
const T2: i64 = 2_100;
const T3: i64 = 2_200;
const T4: i64 = 2_300;
const T5: i64 = 2_400;

struct Fixture {
    db: Db,
    store: BlobStore,
    plan: Vec<PlanAssignmentRecord>,
    _directory: tempfile::TempDir,
}

impl Fixture {
    fn started(seeded: usize, settings: EventSettings) -> Self {
        Self::started_with_cap(seeded, settings, 20)
    }

    fn started_with_cap(seeded: usize, settings: EventSettings, cap: u32) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let db = Db::open(directory.path().join("swap.db")).unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        seed_event(&db, &store, seeded, &settings, cap);
        lock_roster(&db, EVENT, T1).unwrap();
        let plan = generate_schedule(&db, EVENT, T2).unwrap().assignments;
        start_event_accepting_gaps(&db, EVENT, None, T3).unwrap();
        Self {
            db,
            store,
            plan,
            _directory: directory,
        }
    }

    fn holder(&self, round: u32, track_code: &str) -> String {
        self.plan
            .iter()
            .find(|row| row.round == round && row.track_code == track_code)
            .map(|row| row.participant_id.clone())
            .unwrap()
    }

    fn pause(&self, user_id: &str) {
        let mut participant = ParticipantRepo::get(self.db.conn(), EVENT, user_id)
            .unwrap()
            .unwrap();
        participant.readiness = Readiness::Paused;
        ParticipantRepo::upsert(self.db.conn(), &participant).unwrap();
    }

    fn set_cap(&self, user_id: &str, cap: u32) {
        let mut participant = ParticipantRepo::get(self.db.conn(), EVENT, user_id)
            .unwrap()
            .unwrap();
        participant.max_handoffs = cap;
        ParticipantRepo::upsert(self.db.conn(), &participant).unwrap();
    }

    fn round_rows(&self, round: u32) -> Vec<swap_db::AssignmentRecord> {
        AssignmentRepo::list_for_event(self.db.conn(), EVENT)
            .unwrap()
            .into_iter()
            .filter(|assignment| assignment.round == round)
            .collect()
    }

    fn planned_for(&self, track_code: &str, user_id: &str) -> bool {
        self.plan
            .iter()
            .any(|row| row.track_code == track_code && row.participant_id == user_id)
    }

    /// Open round 0. The first holder skips before the claim, the next
    /// `skippers` holders skip too, and every other holder submits.
    /// Returns the stranded track and the round 0 offers.
    fn strand_round_zero(&self, skippers: usize) -> (String, Vec<(String, String, String)>) {
        let round_zero = offers(&open_round(&self.db, EVENT, 0, T4).unwrap().effects);
        for (index, (user_id, assignment_id, _)) in round_zero.iter().enumerate() {
            if index <= skippers {
                skip(&self.db, EVENT, user_id, T4 + 1).unwrap();
            } else {
                self.claim_and_submit(user_id, assignment_id, T4 + 1);
            }
        }
        (round_zero[0].2.clone(), round_zero)
    }

    fn claim_and_submit(&self, user_id: &str, assignment_id: &str, now: i64) {
        claim(&self.db, &self.store, EVENT, assignment_id, user_id, now).unwrap();
        let bytes = seed_bytes(200);
        submit(
            &self.db,
            &self.store,
            &PassthroughPreparer,
            &SubmitRequest {
                event_id: EVENT,
                user_id,
                filename: "edit.it",
                bytes: &bytes,
            },
            now + 1,
        )
        .unwrap();
    }
}

fn seed_event(db: &Db, store: &BlobStore, seeded: usize, settings: &EventSettings, cap: u32) {
    create_event_with_secret(db, EVENT, "Fill Swap", 42, settings, Some(SECRET), T0).unwrap();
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
    open_seed_round(db, EVENT, T0 + 1_000_000, None, T0).unwrap();
    for index in 0..seeded {
        let user_id = user(index);
        let bytes = seed_bytes(index as u8);
        join_with_seed(
            db,
            store,
            &PassthroughPreparer,
            &JoinRequest {
                event_id: EVENT,
                user_id: &user_id,
                display_name: &format!("User {index}"),
                timezone: "UTC",
                max_handoffs: cap,
                filename: "seed.it",
                bytes: &bytes,
            },
            T0,
        )
        .unwrap();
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
        .filter_map(|effect| match effect {
            Effect::Offer {
                user_id,
                assignment_id,
                track_code,
                ..
            } => Some((user_id.clone(), assignment_id.clone(), track_code.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_round_open_skips_a_planned_pair_that_is_already_seen() {
    let fixture = Fixture::started(4, EventSettings::default());
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    for (user_id, assignment_id, _) in &round_zero {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 1);
    }
    let planned = fixture
        .plan
        .iter()
        .find(|row| row.round == 1)
        .cloned()
        .unwrap();
    SeenRepo::record(
        fixture.db.conn(),
        EVENT,
        &planned.track_code,
        &planned.participant_id,
        "manual-probe",
        "claim",
        T4 + 5,
    )
    .unwrap();

    let outcome = open_round(&fixture.db, EVENT, 1, T4 + 10).unwrap();
    assert_eq!(outcome.offers, 3, "the round opens with one gap");
    let round_one: Vec<_> = AssignmentRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .filter(|assignment| assignment.round == 1)
        .collect();
    assert_eq!(round_one.len(), 3);
    assert!(round_one.iter().all(
        |assignment| assignment.participant_id != planned.participant_id
            || assignment.track_code != planned.track_code
    ));
    let audit = swap_db::AuditRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    assert!(audit.iter().any(|entry| {
        entry.action == "Planned turn skipped"
            && entry
                .detail_json
                .contains("the seen ledger already has this pair")
    }));
}

#[test]
fn a_claim_and_submit_record_the_pair_once_and_a_retry_is_idempotent() {
    let fixture = Fixture::started(3, EventSettings::default());
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (user_id, assignment_id, track_code) = round_zero[0].clone();
    fixture.claim_and_submit(&user_id, &assignment_id, T4 + 1);
    let retry = claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4 + 3,
    );
    assert!(matches!(
        retry,
        Err(EngineError::WrongAssignmentState(
            AssignmentStatus::Submitted
        ))
    ));
    let seen: Vec<_> = SeenRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .filter(|pair| pair.track_code == track_code && pair.participant_id == user_id)
        .collect();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].reason, "claim");
}

fn add_fill_in(db: &Db, user_id: &str) {
    add_fill_in_with_cap(db, user_id, 20);
}

fn add_fill_in_with_cap(db: &Db, user_id: &str, cap: u32) {
    ParticipantRepo::upsert(
        db.conn(),
        &ParticipantRecord {
            event_id: EVENT.to_string(),
            user_id: user_id.to_string(),
            display_name: format!("Volunteer {user_id}"),
            role: Role::FillIn,
            membership: Membership::Active,
            readiness: Readiness::Ready,
            timezone: "UTC".to_string(),
            max_handoffs: cap,
            created_at: T0,
            updated_at: T0,
        },
    )
    .unwrap();
}

const DAY: i64 = 86_400;

#[test]
fn a_fill_in_after_a_missed_deadline_gets_the_fill_in_window() {
    let fixture = Fixture::started(4, EventSettings::default());
    add_fill_in(&fixture.db, "volunteer");
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (_, stranded_id, track) = round_zero[0].clone();
    for (user_id, assignment_id, _) in &round_zero[1..] {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 1);
    }
    let deadline = T4 + DAY;
    tick_deadlines(&fixture.db, deadline).unwrap();
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &stranded_id)
            .unwrap()
            .unwrap()
            .status,
        AssignmentStatus::Expired
    );

    let now = deadline + 600;
    let outcome = assign_fill_in(&fixture.db, EVENT, &track, 2, "volunteer", None, now).unwrap();
    assert_eq!(outcome.due_at, now + DAY);
    let status = event_status(&fixture.db, EVENT).unwrap();
    assert_eq!(status.waiting_fill_ins.len(), 1);
    assert_eq!(status.waiting_fill_ins[0].track_code, track);
    assert_eq!(status.waiting_fill_ins[0].participant_id, "volunteer");
    assert_eq!(status.waiting_fill_ins[0].round_no, 2);
    assert_eq!(status.waiting_fill_ins[0].due_at, Some(now + DAY));

    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &outcome.assignment_id,
        "volunteer",
        now + 60,
    )
    .unwrap();
    let claimed = AssignmentRepo::get(fixture.db.conn(), &outcome.assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(claimed.due_at, Some(now + DAY));
    tick_deadlines(&fixture.db, now + 3_600).unwrap();
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &outcome.assignment_id)
            .unwrap()
            .unwrap()
            .status,
        AssignmentStatus::Claimed
    );
    assert!(matches!(
        open_round(&fixture.db, EVENT, 1, now + 3_600),
        Err(EngineError::RoundNotResolved { round: 0 })
    ));
}

// scenario: The host sets the fill-in due time
#[test]
fn the_host_sets_the_fill_in_due_time_and_a_past_time_is_refused() {
    let fixture = Fixture::started(4, EventSettings::default());
    add_fill_in(&fixture.db, "volunteer");
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (user_id, _, track) = round_zero[0].clone();
    skip(&fixture.db, EVENT, &user_id, T4 + 1).unwrap();

    for past in [T4 + 10, T4 + 5] {
        assert!(matches!(
            assign_fill_in(
                &fixture.db,
                EVENT,
                &track,
                2,
                "volunteer",
                Some(past),
                T4 + 10
            ),
            Err(EngineError::FillInDueInPast)
        ));
    }
    assert!(matches!(
        assign_fill_in(
            &fixture.db,
            EVENT,
            &track,
            2,
            "volunteer",
            Some(T4 + 15 * DAY),
            T4 + 10
        ),
        Err(EngineError::FillInDueTooFar)
    ));
    let chosen = T4 + 3 * DAY;
    let outcome = assign_fill_in(
        &fixture.db,
        EVENT,
        &track,
        2,
        "volunteer",
        Some(chosen),
        T4 + 10,
    )
    .unwrap();
    assert_eq!(outcome.due_at, chosen);
    let offer = AssignmentRepo::get(fixture.db.conn(), &outcome.assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(offer.due_at, Some(chosen));
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &outcome.assignment_id,
        "volunteer",
        T4 + 20,
    )
    .unwrap();
    let claimed = AssignmentRepo::get(fixture.db.conn(), &outcome.assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(claimed.due_at, Some(chosen));
}

#[test]
fn the_default_fill_in_due_time_keeps_a_later_round_deadline() {
    let fixture = Fixture::started(
        4,
        EventSettings {
            fill_in_window_secs: 3_600,
            ..EventSettings::default()
        },
    );
    add_fill_in(&fixture.db, "volunteer");
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (user_id, _, track) = round_zero[0].clone();
    skip(&fixture.db, EVENT, &user_id, T4 + 1).unwrap();
    let outcome =
        assign_fill_in(&fixture.db, EVENT, &track, 2, "volunteer", None, T4 + 10).unwrap();
    assert_eq!(outcome.due_at, T4 + DAY);
}

// scenario: The fill-in review explains each ineligible person
#[test]
fn the_fill_in_review_explains_every_ineligible_person() {
    let fixture = Fixture::started(4, EventSettings::default());
    add_fill_in(&fixture.db, "volunteer");
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (user_id, _, track) = round_zero[0].clone();
    skip(&fixture.db, EVENT, &user_id, T4 + 1).unwrap();
    let review = fill_in_review(&fixture.db, EVENT, &track, 2, T4 + 2).unwrap();
    assert_eq!(
        review
            .candidates
            .iter()
            .map(|candidate| candidate.participant_id.as_str())
            .collect::<Vec<_>>(),
        vec!["volunteer"]
    );
    assert!(!review.ineligible.is_empty());
    assert!(
        review
            .ineligible
            .iter()
            .all(|person| !person.reason.is_empty())
    );
    assert!(
        review
            .ineligible
            .iter()
            .any(|person| person.reason == "the person already holds a track")
    );
    assert!(
        review
            .ineligible
            .iter()
            .any(|person| person.reason == "the person did not submit their own turn in this round")
    );
}

// scenario: A fill-in is available only from a stranded cell in an open round
#[test]
fn a_fill_in_is_available_only_for_a_stranded_cell_in_an_open_round() {
    let fixture = Fixture::started(4, EventSettings::default());
    let (holder, _, track) = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects)
        .first()
        .cloned()
        .unwrap();
    assert!(
        !fill_in_available(&fixture.db, EVENT, &track, 2).unwrap(),
        "an active holder blocks a fill-in"
    );
    assert!(
        !fill_in_available(&fixture.db, EVENT, &track, 3).unwrap(),
        "the next round is not open"
    );
    skip(&fixture.db, EVENT, &holder, T4 + 1).unwrap();
    assert!(
        fill_in_available(&fixture.db, EVENT, &track, 2).unwrap(),
        "the stranded cell takes a fill-in"
    );
}

// scenario: A pause freezes a manual fill-in
#[test]
fn a_pause_freezes_a_manual_fill_in() {
    let fixture = Fixture::started(4, EventSettings::default());
    let (holder, _, track) = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects)
        .first()
        .cloned()
        .unwrap();
    skip(&fixture.db, EVENT, &holder, T4 + 1).unwrap();
    assert!(fill_in_available(&fixture.db, EVENT, &track, 2).unwrap());
    pause_event(&fixture.db, EVENT, T4 + 2).unwrap();
    assert!(
        !fill_in_available(&fixture.db, EVENT, &track, 2).unwrap(),
        "a paused event takes no manual fill-in"
    );
    assert!(matches!(
        assign_fill_in(&fixture.db, EVENT, &track, 2, "volunteer", None, T4 + 10),
        Err(EngineError::WrongEventState { .. })
    ));
}

// D-126: a pause holds the automatic chain and the host list. The offer goes
// out once after the resume, with the resume as its clock.
#[test]
fn a_pause_holds_an_auto_chain_offer_until_the_resume() {
    let fixture = Fixture::started(4, flow(FillInFlow::AutoChain));
    add_fill_in(&fixture.db, "volunteer");
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (holder, _, track) = round_zero[0].clone();
    pause_event(&fixture.db, EVENT, T4 + 1).unwrap();
    skip(&fixture.db, EVENT, &holder, T4 + 2).unwrap();
    assert!(
        fill_in_offer(&fixture.db, &track).is_none(),
        "a paused event sends no offer"
    );
    assert!(matches!(
        start_fill_in_list(
            &fixture.db,
            EVENT,
            &track,
            2,
            &["volunteer".to_string()],
            T4 + 3,
        ),
        Err(EngineError::WrongEventState { .. })
    ));
    resume_event(&fixture.db, EVENT, T4 + 100).unwrap();
    tick_deadlines(&fixture.db, T4 + 101).unwrap();
    let (_, offer_id) = fill_in_offer(&fixture.db, &track).expect("the resumed tick offers once");
    let offer = AssignmentRepo::get(fixture.db.conn(), &offer_id)
        .unwrap()
        .unwrap();
    assert_eq!(offer.offered_at, T4 + 101);
    assert_eq!(offer.claim_deadline_at, Some(T4 + 101 + 6 * 3_600));
    assert_eq!(offer.due_at, Some(T4 + 101 + DAY));
}

fn candidate_ids(fixture: &Fixture, track: &str) -> Vec<String> {
    fill_in_candidates(&fixture.db, EVENT, track, 2, T4)
        .unwrap()
        .into_iter()
        .map(|candidate| candidate.participant_id)
        .collect()
}

fn group_settings() -> EventSettings {
    EventSettings {
        rounds: Some(3),
        group_mode: Some("Lookup".to_string()),
        group_count: Some(2),
        group_size: Some(5),
        ..EventSettings::default()
    }
}

fn group_flow(flow: FillInFlow) -> EventSettings {
    EventSettings {
        fill_in_flow: flow,
        ..group_settings()
    }
}

/// The seeded participants who submitted in round 0, do not own the track,
/// and have no plan row for the track.
fn expected_extra_turns(
    fixture: &Fixture,
    track: &str,
    round_zero: &[(String, String, String)],
    skippers: usize,
) -> Vec<String> {
    let mut expected: Vec<String> = round_zero
        .iter()
        .skip(skippers + 1)
        .map(|(user_id, _, _)| user_id.clone())
        .filter(|user_id| !fixture.planned_for(track, user_id))
        .filter(|user_id| {
            swap_db::TrackRepo::get(fixture.db.conn(), EVENT, track)
                .unwrap()
                .unwrap()
                .owner_id
                != *user_id
        })
        .collect();
    expected.sort();
    expected
}

// scenario: A participant planned for the track is refused
#[test]
fn a_participant_planned_for_the_track_later_is_refused() {
    let fixture = Fixture::started(4, EventSettings::default());
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (user_b, _, track_b) = round_zero[0].clone();
    skip(&fixture.db, EVENT, &user_b, T4 + 1).unwrap();
    let user_a = fixture.holder(1, &track_b);
    let (_, assignment_a, _) = round_zero
        .iter()
        .find(|(user_id, _, _)| *user_id == user_a)
        .cloned()
        .unwrap();
    fixture.claim_and_submit(&user_a, &assignment_a, T4 + 2);

    assert!(!candidate_ids(&fixture, &track_b).contains(&user_a));
    let refused = assign_fill_in(&fixture.db, EVENT, &track_b, 2, &user_a, None, T4 + 10);
    assert!(
        matches!(refused, Err(EngineError::FillInNotEligible(_))),
        "got {refused:?}"
    );
    assert!(!SeenRepo::has(fixture.db.conn(), EVENT, &track_b, &user_a).unwrap());
}

// scenario: A participant who receives every track is never a candidate
// scenario: No eligible fill-in exists
#[test]
fn a_participant_who_sees_every_track_is_never_a_candidate() {
    let fixture = Fixture::started(4, EventSettings::default());
    let (track, _) = fixture.strand_round_zero(0);
    assert!(candidate_ids(&fixture, &track).is_empty());
}

// scenario: A seeded participant can take one extra turn
// scenario: A fill-in rescue is credited
#[test]
fn a_group_participant_who_submitted_is_an_extra_turn_candidate() {
    let fixture = Fixture::started(10, group_settings());
    let (track, round_zero) = fixture.strand_round_zero(0);
    let expected = expected_extra_turns(&fixture, &track, &round_zero, 0);
    assert!(
        !expected.is_empty(),
        "the group plan must leave someone out"
    );
    let candidates = fill_in_candidates(&fixture.db, EVENT, &track, 2, T4).unwrap();
    let mut ids: Vec<String> = candidates
        .iter()
        .map(|candidate| candidate.participant_id.clone())
        .collect();
    ids.sort();
    assert_eq!(ids, expected);
    assert!(
        candidates
            .iter()
            .all(|candidate| candidate.tier == FillInTier::ExtraTurn)
    );
    let chosen = &candidates[0].participant_id;
    let outcome = assign_fill_in(&fixture.db, EVENT, &track, 2, chosen, None, T4 + 10).unwrap();
    fixture.claim_and_submit(chosen, &outcome.assignment_id, T4 + 20);
    let package = swap_engine::reveal_package(&fixture.db, EVENT).unwrap();
    let credits = &package
        .album
        .iter()
        .find(|entry| entry.track_code == track)
        .unwrap()
        .credits;
    assert!(
        credits
            .iter()
            .any(|credit| credit.participant_id == *chosen && credit.fill_in),
        "the extra turn must be credited as a fill-in: {credits:?}"
    );
    assert!(
        credits
            .iter()
            .filter(|credit| credit.participant_id != *chosen)
            .all(|credit| !credit.fill_in)
    );
}

// scenario: A participant who skipped is not eligible
#[test]
fn a_participant_who_skipped_is_not_eligible() {
    let fixture = Fixture::started(10, group_settings());
    let (track, round_zero) = fixture.strand_round_zero(4);
    let skipped: Vec<String> = round_zero[1..5]
        .iter()
        .map(|(user_id, _, _)| user_id.clone())
        .filter(|user_id| !fixture.planned_for(&track, user_id))
        .collect();
    assert!(!skipped.is_empty(), "a skipper must lack a plan row");
    let ids = candidate_ids(&fixture, &track);
    for user_id in &skipped {
        assert!(!ids.contains(user_id));
        let refused = assign_fill_in(&fixture.db, EVENT, &track, 2, user_id, None, T4 + 10);
        assert!(matches!(refused, Err(EngineError::FillInNotEligible(_))));
    }
}

// scenario: The fill-in pool has two tiers in classic mode
#[test]
fn an_extra_turn_is_hidden_while_a_volunteer_is_eligible() {
    let fixture = Fixture::started(10, group_settings());
    add_fill_in(&fixture.db, "volunteer");
    let (track, round_zero) = fixture.strand_round_zero(0);
    let extra = expected_extra_turns(&fixture, &track, &round_zero, 0);
    assert!(!extra.is_empty());
    let candidates = fill_in_candidates(&fixture.db, EVENT, &track, 2, T4).unwrap();
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].participant_id, "volunteer");
    assert_eq!(candidates[0].tier, FillInTier::Volunteer);
    let refused = assign_fill_in(&fixture.db, EVENT, &track, 2, &extra[0], None, T4 + 10);
    assert!(matches!(refused, Err(EngineError::FillInNotEligible(_))));
}

// scenario: A fill-in has never seen the track
#[test]
fn a_volunteer_never_receives_the_same_track_twice() {
    let fixture = Fixture::started(4, EventSettings::default());
    add_fill_in(&fixture.db, "volunteer");
    let (track, _) = fixture.strand_round_zero(0);
    let outcome =
        assign_fill_in(&fixture.db, EVENT, &track, 2, "volunteer", None, T4 + 10).unwrap();
    fixture.claim_and_submit("volunteer", &outcome.assignment_id, T4 + 20);
    let round_one = offers(&open_round(&fixture.db, EVENT, 1, T4 + 100).unwrap().effects);
    let (user_id, _, _) = round_one
        .iter()
        .find(|(_, _, code)| *code == track)
        .cloned()
        .unwrap();
    skip(&fixture.db, EVENT, &user_id, T4 + 101).unwrap();
    let round_no = 3;
    assert!(
        fill_in_candidates(&fixture.db, EVENT, &track, round_no, T4)
            .unwrap()
            .iter()
            .all(|candidate| candidate.participant_id != "volunteer")
    );
    assert!(matches!(
        assign_fill_in(
            &fixture.db,
            EVENT,
            &track,
            round_no,
            "volunteer",
            None,
            T4 + 110
        ),
        Err(EngineError::FillInNotEligible(_))
    ));
}

#[test]
fn an_extra_turn_does_not_use_the_handoff_cap() {
    let settings = EventSettings {
        rounds: Some(3),
        handoff_policy: Some("Flexible".to_string()),
        ..EventSettings::default()
    };
    let fixture = Fixture::started_with_cap(5, settings, 2);
    let (first_track, round_zero) = fixture.strand_round_zero(0);
    let extra = expected_extra_turns(&fixture, &first_track, &round_zero, 0);
    assert!(!extra.is_empty(), "a capped plan must leave someone out");
    let helper = extra[0].clone();
    let outcome =
        assign_fill_in(&fixture.db, EVENT, &first_track, 2, &helper, None, T4 + 10).unwrap();
    fixture.claim_and_submit(&helper, &outcome.assignment_id, T4 + 20);

    // The helper keeps the planned round 1 turn and finishes it. The helper
    // has now seen 3 tracks with a cap of 2: the extra turn is not counted.
    let round_one = offers(&open_round(&fixture.db, EVENT, 1, T4 + 100).unwrap().effects);
    let owner_of = |code: &str| {
        swap_db::TrackRepo::get(fixture.db.conn(), EVENT, code)
            .unwrap()
            .unwrap()
            .owner_id
    };
    let second_track = round_one
        .iter()
        .map(|(_, _, code)| code.clone())
        .find(|code| {
            *code != first_track && owner_of(code) != helper && !fixture.planned_for(code, &helper)
        })
        .expect("a second unplanned track exists");
    for (user_id, assignment_id, code) in &round_one {
        if *code == second_track {
            skip(&fixture.db, EVENT, user_id, T4 + 101).unwrap();
        } else {
            fixture.claim_and_submit(user_id, assignment_id, T4 + 110);
        }
    }
    assert_eq!(
        SeenRepo::list_for_participant(fixture.db.conn(), EVENT, &helper)
            .unwrap()
            .len(),
        3
    );
    let candidates = fill_in_candidates(&fixture.db, EVENT, &second_track, 3, T4).unwrap();
    assert!(
        candidates
            .iter()
            .any(|candidate| candidate.participant_id == helper),
        "the extra turn must not use the cap: {candidates:?}"
    );
}

// ---- MSW-083: fill-in flows -------------------------------------------------

fn flow(flow: FillInFlow) -> EventSettings {
    EventSettings {
        fill_in_flow: flow,
        ..EventSettings::default()
    }
}

/// The open fill-in offer for one track, as (participant, assignment id).
fn fill_in_offer(db: &Db, track: &str) -> Option<(String, String)> {
    AssignmentRepo::list_active(db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|assignment| {
            assignment.track_code == track && assignment.status == AssignmentStatus::Offered
        })
        .map(|assignment| (assignment.participant_id, assignment.id))
}

fn fill_in_decisions(db: &Db) -> usize {
    HostDecisionRepo::list_open(db.conn(), EVENT)
        .unwrap()
        .iter()
        .filter(|decision| decision.kind == "fill_in")
        .count()
}

fn volunteers(fixture: &Fixture, count: usize) -> Vec<String> {
    let ids: Vec<String> = (0..count)
        .map(|index| format!("volunteer-{index}"))
        .collect();
    for id in &ids {
        add_fill_in(&fixture.db, id);
    }
    ids
}

// D-123: a person who pressed Step in ranks first inside the tier, ahead of
// fewer edits. Pressing again undoes it.
// scenario: A person who steps in ranks higher for fill-ins
#[test]
fn a_person_who_steps_in_ranks_first_in_the_tier() {
    let fixture = Fixture::started(4, EventSettings::default());
    let ids = volunteers(&fixture, 3);
    let (first, _) = fixture.strand_round_zero(1);
    let before = fill_in_candidates(&fixture.db, EVENT, &first, 2, T4).unwrap();
    let last = before.last().unwrap().participant_id.clone();
    assert!(ids.contains(&last));
    assert!(swap_engine::toggle_step_in(&fixture.db, EVENT, &last, T4).unwrap());
    let after = fill_in_candidates(&fixture.db, EVENT, &first, 2, T4).unwrap();
    assert_eq!(after[0].participant_id, last);
    assert!(!swap_engine::toggle_step_in(&fixture.db, EVENT, &last, T4 + 1).unwrap());
    let undone = fill_in_candidates(&fixture.db, EVENT, &first, 2, T4).unwrap();
    assert_eq!(undone, before);
}

#[test]
fn candidates_rank_by_fewest_edits() {
    let fixture = Fixture::started(4, EventSettings::default());
    volunteers(&fixture, 2);
    let (first, round_zero) = fixture.strand_round_zero(1);
    let second = round_zero[1].2.clone();
    let ranked = fill_in_candidates(&fixture.db, EVENT, &first, 2, T4).unwrap();
    let busy = ranked[0].participant_id.clone();
    let outcome = assign_fill_in(&fixture.db, EVENT, &first, 2, &busy, None, T4 + 10).unwrap();
    fixture.claim_and_submit(&busy, &outcome.assignment_id, T4 + 20);
    let ranked = fill_in_candidates(&fixture.db, EVENT, &second, 2, T4).unwrap();
    assert_eq!(ranked.len(), 2);
    assert_eq!(ranked[0].edits, 0);
    assert_eq!(ranked[1].participant_id, busy);
    assert_eq!(ranked[1].edits, 1);
}

// scenario: The host appoints a fill-in by default
#[tokio::test]
async fn a_fill_in_decision_alert_reaches_the_host() {
    let fixture = Fixture::started(10, group_settings());
    let (track, _) = fixture.strand_round_zero(0);
    let candidates = fill_in_candidates(&fixture.db, EVENT, &track, 2, T4).unwrap();
    assert!(!candidates.is_empty());
    let chosen = candidates[0].participant_id.clone();
    let outcome = assign_fill_in(&fixture.db, EVENT, &track, 2, &chosen, None, T4 + 10).unwrap();
    // The appointed person declines before the claim. The stranded fill-in
    // turn opens a host decision.
    skip(&fixture.db, EVENT, &chosen, T4 + 20).unwrap();
    assert_eq!(fill_in_decisions(&fixture.db), 1);
    let audit = AuditRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    assert!(
        audit.iter().any(|entry| {
            entry.action == "Fill-in card opened" && entry.subject.as_deref() == Some(&track)
        }),
        "the audit log keeps the hidden card findable"
    );

    let db = Arc::new(Mutex::new(fixture.db));
    let discord = FakeDiscord::new();
    let worker =
        DeliveryWorker::new(db.clone(), fixture.store.clone()).with_alert_channel("alerts");
    let report = worker.drain(&discord, T4 + 30, 100).await.unwrap();
    assert_eq!(report.failed, 0);
    assert!(
        discord
            .channel_messages()
            .iter()
            .any(|message| message.message.content.contains("needs your decision")),
        "the host must see the fill-in decision"
    );
    let _ = outcome;
}

// scenario: The automatic chain offers the slot to one person at a time
#[test]
fn an_auto_chain_offers_three_people_in_rank_order_then_asks_the_host() {
    let fixture = Fixture::started(4, flow(FillInFlow::AutoChain));
    volunteers(&fixture, 4);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (holder, _, track) = round_zero[0].clone();
    for (user_id, assignment_id, _) in &round_zero[1..] {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 1);
    }
    let ranked: Vec<String> = {
        skip(&fixture.db, EVENT, &holder, T4 + 1).unwrap();
        let (first, _) = fill_in_offer(&fixture.db, &track).expect("the chain offers at once");
        let mut rest: Vec<String> = fill_in_candidates(&fixture.db, EVENT, &track, 2, T4)
            .unwrap()
            .into_iter()
            .map(|candidate| candidate.participant_id)
            .collect();
        rest.insert(0, first);
        rest
    };

    // First person declines before the claim.
    skip(&fixture.db, EVENT, &ranked[0], T4 + 2).unwrap();
    let (second, second_id) = fill_in_offer(&fixture.db, &track).unwrap();
    assert_eq!(second, ranked[1]);
    let offer = AssignmentRepo::get(fixture.db.conn(), &second_id)
        .unwrap()
        .unwrap();
    assert_eq!(
        offer.due_at,
        Some(T4 + 2 + 86_400),
        "each offer gets the fill-in window"
    );

    // Second person lets the offer expire.
    tick_deadlines(&fixture.db, T4 + 2 + 86_400).unwrap();
    let (third, _) = fill_in_offer(&fixture.db, &track).unwrap();
    assert_eq!(third, ranked[2]);
    assert_eq!(fill_in_decisions(&fixture.db), 0);

    // Third person declines: the chain stops after 3 offers.
    skip(&fixture.db, EVENT, &third, T4 + 86_500).unwrap();
    assert!(fill_in_offer(&fixture.db, &track).is_none());
    assert_eq!(fill_in_decisions(&fixture.db), 1);
    let chains = FillInChainRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    assert_eq!(chains.len(), 1);
    assert_eq!(chains[0].status, "exhausted");
    assert_eq!(chains[0].offers, 3);
    assert!(!chains[0].tried.contains(&ranked[3]));
}

#[test]
fn the_first_claim_fills_the_chain() {
    let fixture = Fixture::started(4, flow(FillInFlow::AutoChain));
    volunteers(&fixture, 2);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (holder, _, track) = round_zero[0].clone();
    skip(&fixture.db, EVENT, &holder, T4 + 1).unwrap();
    let (user_id, offer_id) = fill_in_offer(&fixture.db, &track).unwrap();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &offer_id,
        &user_id,
        T4 + 5,
    )
    .unwrap();
    let chains = FillInChainRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    assert_eq!(chains[0].status, "filled");
    assert_eq!(fill_in_decisions(&fixture.db), 0);
}

// scenario: The host orders a fill-in list
#[test]
fn a_host_list_skips_an_ineligible_person_and_works_down_the_list() {
    let fixture = Fixture::started(4, flow(FillInFlow::HostList));
    let people = volunteers(&fixture, 2);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (holder, _, track) = round_zero[0].clone();
    let owner = swap_db::TrackRepo::get(fixture.db.conn(), EVENT, &track)
        .unwrap()
        .unwrap()
        .owner_id;
    skip(&fixture.db, EVENT, &holder, T4 + 1).unwrap();
    assert!(fill_in_offer(&fixture.db, &track).is_none());
    assert_eq!(
        fill_in_decisions(&fixture.db),
        1,
        "the host must order a list"
    );

    let list = vec![owner.clone(), people[1].clone(), people[0].clone()];
    let outcome = start_fill_in_list(&fixture.db, EVENT, &track, 2, &list, T4 + 10).unwrap();
    assert_eq!(outcome.offered_to.as_deref(), Some(people[1].as_str()));
    assert_eq!(fill_in_decisions(&fixture.db), 0);

    skip(&fixture.db, EVENT, &people[1], T4 + 11).unwrap();
    let (next, _) = fill_in_offer(&fixture.db, &track).unwrap();
    assert_eq!(next, people[0]);
    skip(&fixture.db, EVENT, &people[0], T4 + 12).unwrap();
    assert!(fill_in_offer(&fixture.db, &track).is_none());
    assert_eq!(fill_in_decisions(&fixture.db), 1);
    let exhausted = start_fill_in_list(
        &fixture.db,
        EVENT,
        &track,
        2,
        std::slice::from_ref(&owner),
        T4 + 13,
    )
    .unwrap();
    assert_eq!(exhausted.status, "exhausted");
    assert!(
        exhausted.decision_opened,
        "a tracked cell opens a host decision when the list is exhausted"
    );
    assert!(
        AssignmentRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .iter()
            .all(|assignment| assignment.participant_id != owner || assignment.track_code != track)
    );

    assert!(matches!(
        start_fill_in_list(&fixture.db, EVENT, &track, 2, &[], T4 + 13),
        Err(EngineError::FillInListEmpty)
    ));
    let duplicate = vec!["a".to_string(), "a".to_string()];
    assert!(matches!(
        start_fill_in_list(&fixture.db, EVENT, &track, 2, &duplicate, T4 + 13),
        Err(EngineError::FillInListDuplicate)
    ));
}

// scenario: The host appoints a fill-in by default
#[test]
fn a_declined_host_appointment_opens_a_host_decision() {
    let fixture = Fixture::started(4, EventSettings::default());
    let people = volunteers(&fixture, 2);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (holder, _, track) = round_zero[0].clone();
    skip(&fixture.db, EVENT, &holder, T4 + 1).unwrap();
    assert_eq!(
        fill_in_decisions(&fixture.db),
        0,
        "a plain skip keeps today's behaviour"
    );
    assign_fill_in(&fixture.db, EVENT, &track, 2, &people[0], None, T4 + 2).unwrap();
    skip(&fixture.db, EVENT, &people[0], T4 + 3).unwrap();
    assert_eq!(fill_in_decisions(&fixture.db), 1);
    assert!(fill_in_offer(&fixture.db, &track).is_none());
    assign_fill_in(&fixture.db, EVENT, &track, 2, &people[1], None, T4 + 4).unwrap();
    assert_eq!(fill_in_decisions(&fixture.db), 0);
}

// scenario: A fill-in chain never moves a round
#[test]
fn a_chain_offer_does_not_open_the_next_round() {
    let fixture = Fixture::started(4, flow(FillInFlow::AutoChain));
    add_fill_in(&fixture.db, "helper");
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    for (index, (user_id, assignment_id, _)) in round_zero.iter().enumerate() {
        if index == 0 {
            skip(&fixture.db, EVENT, user_id, T4 + 1).unwrap();
        } else {
            fixture.claim_and_submit(user_id, assignment_id, T4 + 1);
        }
    }
    // The chain offers the slot at once.
    let track = &round_zero[0].2;
    let (user_id, _) = fill_in_offer(&fixture.db, track).unwrap();
    assert_eq!(user_id, "helper");
    // The host decides when the next round opens (invariant 5).
    tick_deadlines(&fixture.db, T4 + 8 * 3_600).unwrap();
    assert!(
        swap_db::RoundRepo::get(fixture.db.conn(), EVENT, 3)
            .unwrap()
            .is_none_or(|round| round.status != swap_core::RoundStatus::Open)
    );
}

// scenario: A fill-in chain survives a restart
#[test]
fn a_chain_resumes_after_a_restart() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("restart.db");
    let store = BlobStore::new(directory.path().join("blobs"));
    let (track, first) = {
        let db = Db::open(&path).unwrap();
        seed_event(&db, &store, 4, &flow(FillInFlow::AutoChain), 20);
        lock_roster(&db, EVENT, T1).unwrap();
        generate_schedule(&db, EVENT, T2).unwrap();
        start_event(&db, EVENT, T3).unwrap();
        for index in 0..3 {
            add_fill_in(&db, &format!("volunteer-{index}"));
        }
        let round_zero = offers(&open_round(&db, EVENT, 0, T4).unwrap().effects);
        let (holder, _, track) = round_zero[0].clone();
        skip(&db, EVENT, &holder, T4 + 1).unwrap();
        let (first, _) = fill_in_offer(&db, &track).unwrap();
        (track, first)
    };

    let db = Db::open(&path).unwrap();
    let chain = FillInChainRepo::list_active(db.conn(), EVENT).unwrap();
    assert_eq!(chain.len(), 1);
    assert_eq!(chain[0].tried.last(), Some(&first));
    tick_deadlines(&db, T4 + 1 + 86_400).unwrap();
    let (second, _) = fill_in_offer(&db, &track).unwrap();
    assert_ne!(second, first);
    let chain = FillInChainRepo::list_active(db.conn(), EVENT).unwrap();
    assert_eq!(chain[0].offers, 2);
}

// ---- D-063, D-064, D-069, D-070, and MSW-084 -------------------------------

// scenario: A participant cannot take a second extra turn in the same round
#[test]
fn a_person_cannot_take_two_extra_turns_in_the_same_round() {
    let fixture = Fixture::started(10, group_settings());
    let (first_track, round_zero) = fixture.strand_round_zero(1);
    let second_track = round_zero[1].2.clone();
    let candidates = fill_in_candidates(&fixture.db, EVENT, &first_track, 2, T4).unwrap();
    let helper = candidates[0].participant_id.clone();
    let outcome =
        assign_fill_in(&fixture.db, EVENT, &first_track, 2, &helper, None, T4 + 10).unwrap();
    fixture.claim_and_submit(&helper, &outcome.assignment_id, T4 + 20);

    assert!(
        fill_in_candidates(&fixture.db, EVENT, &second_track, 2, T4)
            .unwrap()
            .iter()
            .all(|candidate| candidate.participant_id != helper),
        "the person already took an extra turn in this round"
    );
    let refused = assign_fill_in(&fixture.db, EVENT, &second_track, 2, &helper, None, T4 + 30);
    assert!(
        matches!(refused, Err(EngineError::FillInNotEligible(_))),
        "got {refused:?}"
    );
}

#[test]
fn an_auto_chain_does_not_offer_a_second_extra_turn() {
    let fixture = Fixture::started(10, group_flow(FillInFlow::AutoChain));
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (holder, _, first_track) = round_zero[0].clone();
    let (second_holder, _, second_track) = round_zero[1].clone();
    for (user_id, assignment_id, code) in &round_zero[1..] {
        if *code != second_track {
            fixture.claim_and_submit(user_id, assignment_id, T4 + 1);
        }
    }
    skip(&fixture.db, EVENT, &holder, T4 + 2).unwrap();
    let (helper, offer_id) = fill_in_offer(&fixture.db, &first_track).unwrap();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &offer_id,
        &helper,
        T4 + 5,
    )
    .unwrap();
    let bytes = seed_bytes(200);
    submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &helper,
            filename: "edit.it",
            bytes: &bytes,
        },
        T4 + 6,
    )
    .unwrap();

    skip(&fixture.db, EVENT, &second_holder, T4 + 7).unwrap();
    let (next, _) = fill_in_offer(&fixture.db, &second_track).unwrap();
    assert_ne!(next, helper);
}

// scenario: The automatic chain moves from tier 1 to tier 2
#[test]
fn an_auto_chain_falls_to_tier_two_after_tier_one_declines() {
    let fixture = Fixture::started(10, group_flow(FillInFlow::AutoChain));
    let people = volunteers(&fixture, 2);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (holder, _, track) = round_zero[0].clone();
    for (user_id, assignment_id, _) in &round_zero[1..] {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 1);
    }
    skip(&fixture.db, EVENT, &holder, T4 + 2).unwrap();
    let (first, _) = fill_in_offer(&fixture.db, &track).unwrap();
    assert_eq!(first, people[0], "tier 1 comes first");
    skip(&fixture.db, EVENT, &first, T4 + 3).unwrap();
    let (second, _) = fill_in_offer(&fixture.db, &track).unwrap();
    assert_eq!(second, people[1], "the second tier-1 person is next");
    skip(&fixture.db, EVENT, &second, T4 + 4).unwrap();

    let (third, _) = fill_in_offer(&fixture.db, &track).unwrap();
    assert!(
        !people.contains(&third),
        "the third offer must be a tier-2 extra turn, got {third}"
    );
    assert_eq!(fill_in_decisions(&fixture.db), 0);

    skip(&fixture.db, EVENT, &third, T4 + 5).unwrap();
    assert!(fill_in_offer(&fixture.db, &track).is_none());
    assert_eq!(
        fill_in_decisions(&fixture.db),
        1,
        "both tiers are exhausted"
    );
}

#[test]
fn a_host_list_accepts_a_long_ordered_list() {
    let fixture = Fixture::started(10, flow(FillInFlow::HostList));
    let people = volunteers(&fixture, 8);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (holder, _, track) = round_zero[0].clone();
    skip(&fixture.db, EVENT, &holder, T4 + 1).unwrap();
    let outcome = start_fill_in_list(&fixture.db, EVENT, &track, 2, &people, T4 + 2).unwrap();
    assert_eq!(outcome.offered_to.as_deref(), Some(people[0].as_str()));
    let (_, offer_id) = fill_in_offer(&fixture.db, &track).unwrap();
    let offer = AssignmentRepo::get(fixture.db.conn(), &offer_id)
        .unwrap()
        .unwrap();
    assert_eq!(offer.claim_deadline_at, Some(T4 + 2 + 6 * 3_600));
    assert_eq!(offer.due_at, Some(T4 + 2 + DAY));
    let chain = FillInChainRepo::list_active(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    assert_eq!(chain.host_list.len(), 8);
}

// scenario: A chain offer has a separate claim and edit window
#[test]
fn a_chain_offer_has_a_claim_window_and_a_separate_edit_due() {
    let fixture = Fixture::started(4, flow(FillInFlow::AutoChain));
    add_fill_in(&fixture.db, "volunteer");
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (holder, _, track) = round_zero[0].clone();
    skip(&fixture.db, EVENT, &holder, T4 + 1).unwrap();
    let (_, offer_id) = fill_in_offer(&fixture.db, &track).unwrap();
    let offer = AssignmentRepo::get(fixture.db.conn(), &offer_id)
        .unwrap()
        .unwrap();
    assert_eq!(offer.offered_at, T4 + 1);
    assert_eq!(offer.claim_deadline_at, Some(T4 + 1 + 6 * 3_600));
    assert_eq!(offer.due_at, Some(T4 + 1 + DAY));

    let claimed = claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &offer_id,
        "volunteer",
        T4 + 1 + 2 * 3_600,
    )
    .unwrap();
    let after = AssignmentRepo::get(fixture.db.conn(), &offer_id)
        .unwrap()
        .unwrap();
    assert_eq!(after.claimed_at, Some(T4 + 1 + 2 * 3_600));
    assert_eq!(
        after.due_at,
        Some(T4 + 1 + 2 * 3_600 + DAY),
        "the edit window starts at the claim"
    );
    assert_eq!(claimed.payload.assignment_id, offer_id);
}

#[test]
fn a_chain_offer_expires_at_the_claim_window() {
    let fixture = Fixture::started(4, flow(FillInFlow::AutoChain));
    volunteers(&fixture, 2);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (holder, _, track) = round_zero[0].clone();
    skip(&fixture.db, EVENT, &holder, T4 + 1).unwrap();
    let (first, offer_id) = fill_in_offer(&fixture.db, &track).unwrap();
    let claim_deadline = T4 + 1 + 6 * 3_600;
    tick_deadlines(&fixture.db, claim_deadline).unwrap();
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &offer_id)
            .unwrap()
            .unwrap()
            .status,
        AssignmentStatus::Expired
    );
    let (second, _) = fill_in_offer(&fixture.db, &track).unwrap();
    assert_ne!(second, first);
}

#[test]
fn a_host_due_time_before_the_round_deadline_is_kept_on_claim() {
    let fixture = Fixture::started(4, EventSettings::default());
    add_fill_in(&fixture.db, "volunteer");
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (holder, _, track) = round_zero[0].clone();
    skip(&fixture.db, EVENT, &holder, T4 + 1).unwrap();
    let round_deadline = swap_db::RoundRepo::get(fixture.db.conn(), EVENT, 2)
        .unwrap()
        .unwrap()
        .deadline_at
        .unwrap();
    let chosen = round_deadline - 3_600;
    let outcome = assign_fill_in(
        &fixture.db,
        EVENT,
        &track,
        2,
        "volunteer",
        Some(chosen),
        T4 + 10,
    )
    .unwrap();
    assert_eq!(outcome.due_at, chosen);
    let offer = AssignmentRepo::get(fixture.db.conn(), &outcome.assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(offer.claim_deadline_at, Some(chosen));
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &outcome.assignment_id,
        "volunteer",
        T4 + 20,
    )
    .unwrap();
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &outcome.assignment_id)
            .unwrap()
            .unwrap()
            .due_at,
        Some(chosen),
        "the claim must not extend a host due time to the round deadline"
    );
}

// scenario: A fill-in is refused for a cell that is not stranded
#[test]
fn a_fill_in_is_refused_for_a_cell_that_is_not_stranded() {
    let fixture = Fixture::started(4, EventSettings::default());
    add_fill_in(&fixture.db, "volunteer");
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (user_id, assignment_id, track) = round_zero[0].clone();
    fixture.claim_and_submit(&user_id, &assignment_id, T4 + 1);
    let refused = assign_fill_in(&fixture.db, EVENT, &track, 2, "volunteer", None, T4 + 10);
    assert!(
        matches!(refused, Err(EngineError::FillInNotEligible(_))),
        "got {refused:?}"
    );
    let list = start_fill_in_list(
        &fixture.db,
        EVENT,
        &track,
        2,
        &["volunteer".to_string()],
        T4 + 11,
    );
    assert!(matches!(list, Err(EngineError::FillInNotEligible(_))));
}

#[test]
fn a_round_deadline_move_does_not_change_a_fill_in_due_time() {
    let fixture = Fixture::started(4, EventSettings::default());
    add_fill_in(&fixture.db, "volunteer");
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (holder, _, track) = round_zero[0].clone();
    skip(&fixture.db, EVENT, &holder, T4 + 1).unwrap();
    let round_deadline = swap_db::RoundRepo::get(fixture.db.conn(), EVENT, 2)
        .unwrap()
        .unwrap()
        .deadline_at
        .unwrap();
    let chosen = round_deadline + 2 * 3_600;
    let outcome = assign_fill_in(
        &fixture.db,
        EVENT,
        &track,
        2,
        "volunteer",
        Some(chosen),
        T4 + 10,
    )
    .unwrap();
    move_round_deadline(
        &fixture.db,
        EVENT,
        2,
        round_deadline + 6 * 3_600,
        "test move",
        T4 + 20,
    )
    .unwrap();
    let moved = AssignmentRepo::get(fixture.db.conn(), &outcome.assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(moved.due_at, Some(chosen));
    assert_eq!(moved.claim_deadline_at, Some(chosen));
}

#[test]
fn a_reoffer_after_a_pre_claim_skip_can_be_claimed() {
    let fixture = Fixture::started(4, EventSettings::default());
    add_fill_in(&fixture.db, "volunteer");
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (holder, _, track) = round_zero[0].clone();
    skip(&fixture.db, EVENT, &holder, T4 + 1).unwrap();
    let first = assign_fill_in(&fixture.db, EVENT, &track, 2, "volunteer", None, T4 + 2).unwrap();
    skip(&fixture.db, EVENT, "volunteer", T4 + 3).unwrap();
    let second = assign_fill_in(&fixture.db, EVENT, &track, 2, "volunteer", None, T4 + 4).unwrap();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &second.assignment_id,
        "volunteer",
        T4 + 5,
    )
    .expect("a pre-claim skip must not block a later claim");
    assert_ne!(first.assignment_id, second.assignment_id);
}

/// Record that `person` let an offer of `track` expire before.
fn expired_pair(fixture: &Fixture, track: &str, person: &str) {
    ExpiredPairRepo::record(
        fixture.db.conn(),
        &ExpiredPairRecord {
            event_id: EVENT.to_string(),
            track_code: track.to_string(),
            participant_id: person.to_string(),
            expiries: 1,
            last_expired_at: T4,
            last_assignment_id: Some("old-fill-in".to_string()),
        },
    )
    .unwrap();
}

fn chain_offer(fixture: &Fixture) -> Option<String> {
    FillInChainRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .next()
        .expect("the auto chain starts")
        .current_assignment_id
        .as_deref()
        .and_then(|id| AssignmentRepo::get(fixture.db.conn(), id).unwrap())
        .map(|assignment| assignment.participant_id)
}

// scenario: A fill-in chain re-offers an expired pair only as a last resort
#[test]
fn an_auto_chain_passes_over_an_expired_pair_when_someone_else_can_take_it() {
    let fixture = Fixture::started(
        4,
        EventSettings {
            fill_in_flow: FillInFlow::AutoChain,
            ..EventSettings::default()
        },
    );
    add_fill_in(&fixture.db, "volunteer");
    add_fill_in(&fixture.db, "other");
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (holder, _, track) = round_zero[0].clone();
    expired_pair(&fixture, &track, "volunteer");
    skip(&fixture.db, EVENT, &holder, T4 + 1).unwrap();
    assert_ne!(chain_offer(&fixture).as_deref(), Some("volunteer"));
}

// scenario: A fill-in chain re-offers an expired pair only as a last resort
#[test]
fn an_auto_chain_uses_an_expired_pair_as_the_last_resort_and_the_host_can_appoint_it() {
    let fixture = Fixture::started(
        4,
        EventSettings {
            fill_in_flow: FillInFlow::AutoChain,
            ..EventSettings::default()
        },
    );
    add_fill_in(&fixture.db, "volunteer");
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (holder, _, track) = round_zero[0].clone();
    expired_pair(&fixture, &track, "volunteer");
    skip(&fixture.db, EVENT, &holder, T4 + 1).unwrap();
    assert_eq!(
        chain_offer(&fixture).as_deref(),
        Some("volunteer"),
        "nobody else can take it, so the pair comes back"
    );

    // No cooldown: a host appointment can use the expired pair at once.
    let fixture = Fixture::started(4, EventSettings::default());
    add_fill_in(&fixture.db, "volunteer");
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (holder, _, track) = round_zero[0].clone();
    skip(&fixture.db, EVENT, &holder, T4 + 1).unwrap();
    let first = assign_fill_in(
        &fixture.db,
        EVENT,
        &track,
        2,
        "volunteer",
        Some(T4 + 100),
        T4 + 2,
    )
    .unwrap();
    tick_deadlines(&fixture.db, T4 + 100).unwrap();
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &first.assignment_id)
            .unwrap()
            .unwrap()
            .status,
        AssignmentStatus::Expired
    );
    let again = assign_fill_in(&fixture.db, EVENT, &track, 2, "volunteer", None, T4 + 101)
        .expect("no cooldown blocks the host");
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &again.assignment_id,
        "volunteer",
        T4 + 102,
    )
    .expect("the person can claim it");
}

#[test]
fn a_host_list_offers_tier_one_before_a_tier_two_entry() {
    let fixture = Fixture::started(10, group_flow(FillInFlow::HostList));
    let people = volunteers(&fixture, 1);
    let (track, round_zero) = fixture.strand_round_zero(0);
    let extra = expected_extra_turns(&fixture, &track, &round_zero, 0);
    let tier_two = extra
        .first()
        .expect("the group plan must leave an extra-turn candidate")
        .clone();
    let list = vec![tier_two.clone(), people[0].clone()];
    let outcome = start_fill_in_list(&fixture.db, EVENT, &track, 2, &list, T4 + 10).unwrap();
    assert_eq!(
        outcome.offered_to.as_deref(),
        Some(people[0].as_str()),
        "the host order cannot put tier 2 before an eligible tier-1 person"
    );
}

#[test]
fn an_auto_chain_with_one_volunteer_falls_to_tier_two() {
    let fixture = Fixture::started(10, group_flow(FillInFlow::AutoChain));
    let people = volunteers(&fixture, 1);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (holder, _, track) = round_zero[0].clone();
    for (user_id, assignment_id, _) in &round_zero[1..] {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 1);
    }
    skip(&fixture.db, EVENT, &holder, T4 + 2).unwrap();
    let (first, _) = fill_in_offer(&fixture.db, &track).unwrap();
    assert_eq!(first, people[0]);
    skip(&fixture.db, EVENT, &first, T4 + 3).unwrap();
    let (second, _) = fill_in_offer(&fixture.db, &track).unwrap();
    assert_ne!(second, people[0]);
    assert!(
        !second.starts_with("volunteer"),
        "the next offer must be a tier-2 extra turn"
    );
    assert_eq!(fill_in_decisions(&fixture.db), 0);
}

#[test]
fn pass_refuses_a_track_with_an_active_holder() {
    let fixture = Fixture::started(4, EventSettings::default());
    let (_, _, track) = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects)[0].clone();
    assert!(
        pass_fill_in_unchanged(&fixture.db, EVENT, &track, 2, T4 + 1).is_err(),
        "an active holder is not a pass-unchanged target"
    );
}

// scenario: The host passes a stranded track unchanged
#[test]
fn the_host_can_pass_a_stranded_track_unchanged() {
    let fixture = Fixture::started(4, flow(FillInFlow::AutoChain));
    volunteers(&fixture, 4);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (holder, _, track) = round_zero[0].clone();
    for (user_id, assignment_id, _) in &round_zero[1..] {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 1);
    }
    skip(&fixture.db, EVENT, &holder, T4 + 1).unwrap();
    assert!(
        FillInChainRepo::active_for_slot(fixture.db.conn(), EVENT, &track, 0)
            .unwrap()
            .is_some(),
        "the automatic chain is active"
    );
    pass_fill_in_unchanged(&fixture.db, EVENT, &track, 2, T4 + 2).unwrap();
    assert!(
        FillInChainRepo::active_for_slot(fixture.db.conn(), EVENT, &track, 0)
            .unwrap()
            .is_none(),
        "passing unchanged stops the chain"
    );
    assert_eq!(fill_in_decisions(&fixture.db), 0);
    let audit = AuditRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    assert!(audit.iter().any(|entry| {
        entry.action == "Fill-in passed unchanged" && entry.subject.as_deref() == Some(&track)
    }));
}

#[test]
fn an_exhausted_auto_chain_hands_over_to_a_host_appointment() {
    let fixture = Fixture::started(4, flow(FillInFlow::AutoChain));
    let people = volunteers(&fixture, 4);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (holder, _, track) = round_zero[0].clone();
    skip(&fixture.db, EVENT, &holder, T4 + 1).unwrap();
    let mut offered_people = Vec::new();
    for index in 0..3 {
        let (offered, _) = fill_in_offer(&fixture.db, &track).unwrap();
        offered_people.push(offered.clone());
        skip(&fixture.db, EVENT, &offered, T4 + 2 + index).unwrap();
    }
    assert_eq!(fill_in_decisions(&fixture.db), 1, "the chain is exhausted");
    let target = people
        .iter()
        .find(|person| !offered_people.contains(person))
        .expect("one volunteer was not tried")
        .clone();
    let outcome = assign_fill_in(&fixture.db, EVENT, &track, 2, &target, None, T4 + 10).unwrap();
    assert_eq!(fill_in_decisions(&fixture.db), 0);
    let (offered, _) = fill_in_offer(&fixture.db, &track).unwrap();
    assert_eq!(offered, target);
    assert_eq!(outcome.due_at, T4 + 10 + 86_400);
}

#[test]
fn a_fill_in_list_exhausts_a_gap_cell_without_a_decision() {
    let fixture = Fixture::started(4, flow(FillInFlow::HostList));
    let planned = fixture
        .plan
        .iter()
        .find(|row| row.round == 0)
        .cloned()
        .unwrap();
    // MSW-080: an upgraded event already has this pair in the seen ledger, so
    // the cell is a gap that no round open can offer and no hole row records.
    SeenRepo::record(
        fixture.db.conn(),
        EVENT,
        &planned.track_code,
        &planned.participant_id,
        "manual-probe",
        "claim",
        T4,
    )
    .unwrap();
    let outcome = open_round(&fixture.db, EVENT, 0, T4 + 1).unwrap();
    assert_eq!(outcome.offers, 3, "the seen cell is a gap");
    let owner = swap_db::TrackRepo::get(fixture.db.conn(), EVENT, &planned.track_code)
        .unwrap()
        .unwrap()
        .owner_id;
    let list =
        start_fill_in_list(&fixture.db, EVENT, &planned.track_code, 2, &[owner], T4 + 2).unwrap();
    assert_eq!(list.status, "exhausted");
    assert!(
        !list.decision_opened,
        "a gap cell with no assignment row has no decision"
    );
}

// scenario: A dedicated fill-in edit counts toward the claim cap
#[test]
fn a_dedicated_fill_in_respects_the_handoff_cap() {
    let fixture = Fixture::started(4, EventSettings::default());
    add_fill_in_with_cap(&fixture.db, "volunteer", 1);
    let (first_track, round_zero) = fixture.strand_round_zero(1);
    let second_track = round_zero[1].2.clone();
    let outcome = assign_fill_in(
        &fixture.db,
        EVENT,
        &first_track,
        2,
        "volunteer",
        None,
        T4 + 10,
    )
    .unwrap();
    fixture.claim_and_submit("volunteer", &outcome.assignment_id, T4 + 20);
    assert!(
        fill_in_candidates(&fixture.db, EVENT, &second_track, 2, T4)
            .unwrap()
            .iter()
            .all(|candidate| candidate.participant_id != "volunteer")
    );
    assert!(matches!(
        assign_fill_in(
            &fixture.db,
            EVENT,
            &second_track,
            2,
            "volunteer",
            None,
            T4 + 30
        ),
        Err(EngineError::FillInNotEligible(_))
    ));
}

// scenario: A final fill-in can name the track
#[test]
fn a_final_fill_in_can_name_the_track() {
    let fixture = Fixture::started(4, EventSettings::default());
    for round in 0..2 {
        let round_offers = offers(
            &open_round(&fixture.db, EVENT, round, T4 + round as i64 * 100)
                .unwrap()
                .effects,
        );
        for (user_id, assignment_id, _) in &round_offers {
            fixture.claim_and_submit(user_id, assignment_id, T4 + round as i64 * 100 + 1);
        }
    }
    let final_offers = offers(&open_round(&fixture.db, EVENT, 2, T5).unwrap().effects);
    let (holder, _, track) = final_offers[0].clone();
    skip(&fixture.db, EVENT, &holder, T5 + 1).unwrap();
    for (user_id, assignment_id, _) in &final_offers[1..] {
        fixture.claim_and_submit(user_id, assignment_id, T5 + 2);
    }
    add_fill_in(&fixture.db, "volunteer");
    let outcome =
        assign_fill_in(&fixture.db, EVENT, &track, 4, "volunteer", None, T5 + 10).unwrap();
    fixture.claim_and_submit("volunteer", &outcome.assignment_id, T5 + 20);
    let title = set_track_title(
        &fixture.db,
        EVENT,
        &track,
        "Final Name",
        "volunteer",
        T5 + 30,
    )
    .expect("the final fill-in must name the track");
    assert_eq!(title.title, "Final Name");
}

// scenario: Flexible participation honors each claim cap
#[test]
fn a_flexible_cap_below_the_length_opens_empty_rounds_and_reveals() {
    let settings = EventSettings {
        rounds: Some(3),
        handoff_policy: Some("Flexible".to_string()),
        group_mode: Some("Single group".to_string()),
        ..EventSettings::default()
    };
    let fixture = Fixture::started_with_cap(4, settings, 1);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    assert_eq!(round_zero.len(), 4);
    for (user_id, assignment_id, _) in &round_zero {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 10);
    }
    // The host cannot reveal until the empty rounds open. The plan still has
    // turns in rounds 1 and 2.
    let early = swap_engine::reveal(&fixture.db, EVENT, T4 + 50);
    assert!(
        matches!(early, Err(EngineError::PlanNotFinished { .. })),
        "the reveal must wait for the empty rounds: {early:?}"
    );
    let round_one = open_round(&fixture.db, EVENT, 1, T4 + 100).unwrap();
    assert_eq!(round_one.offers, 0, "a capped round is empty");
    let round_two = open_round(&fixture.db, EVENT, 2, T4 + 200).unwrap();
    assert_eq!(round_two.offers, 0, "a capped round is empty");
    let revealed = swap_engine::reveal(&fixture.db, EVENT, T4 + 300).unwrap();
    assert_eq!(revealed.tracks.len(), 4);
}

fn set_event_setting<T: serde::Serialize>(db: &Db, key: &str, value: T) {
    let event = swap_db::EventRepo::get(db.conn(), EVENT).unwrap().unwrap();
    let mut settings: serde_json::Value = serde_json::from_str(&event.settings_json).unwrap();
    settings[key] = serde_json::to_value(value).unwrap();
    db.conn()
        .execute(
            "UPDATE events SET settings_json = ?1 WHERE id = ?2",
            rusqlite::params![settings.to_string(), EVENT],
        )
        .unwrap();
}

/// Start a capped flexible event and finish round zero, so round one is empty.
fn capped_event_with_empty_round() -> Fixture {
    let settings = EventSettings {
        rounds: Some(3),
        handoff_policy: Some("Flexible".to_string()),
        group_mode: Some("Single group".to_string()),
        ..EventSettings::default()
    };
    let fixture = Fixture::started_with_cap(4, settings, 1);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    for (user_id, assignment_id, _) in &round_zero {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 10);
    }
    fixture
}

// scenario: Flexible participation honors each claim cap
#[test]
fn a_strict_plan_must_not_open_an_empty_round() {
    let fixture = capped_event_with_empty_round();
    set_event_setting(&fixture.db, "handoff_policy", "Strict");
    let error = open_round(&fixture.db, EVENT, 1, T4 + 100).unwrap_err();
    assert!(
        matches!(error, EngineError::RoundOutOfRange { round: 1, .. }),
        "a strict event must refuse an empty round: {error:?}"
    );
}

// scenario: Flexible participation honors each claim cap
#[test]
fn a_flexible_plan_must_not_open_an_empty_round_with_capacity_left() {
    let fixture = capped_event_with_empty_round();
    let track = TrackRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|track| track.owner_id == user(1))
        .expect("user 1 owns one track")
        .code;
    PlanRepo::insert_assignment(
        fixture.db.conn(),
        &PlanAssignmentRecord {
            event_id: EVENT.to_string(),
            plan_version: fixture.plan[0].plan_version,
            round: 2,
            track_code: track,
            participant_id: user(0),
        },
    )
    .unwrap();
    let error = open_round(&fixture.db, EVENT, 1, T4 + 100).unwrap_err();
    assert!(
        matches!(error, EngineError::RoundOutOfRange { round: 1, .. }),
        "an empty round must need exhausted capacity: {error:?}"
    );
}

// TODO(scenario): A pass after a skip and a missed turn opens the next round (proposal pending approval)
#[test]
fn a_pass_after_a_skip_and_a_missed_turn_opens_the_next_round() {
    let fixture = Fixture::started(6, EventSettings::default());
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    assert_eq!(round_zero.len(), 6);
    let (skipped_user, skipped_id, skipped_track) = round_zero[0].clone();
    let (missed_user, missed_id, missed_track) = round_zero[1].clone();
    for (user_id, assignment_id, _) in &round_zero[2..] {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 1);
    }
    skip(&fixture.db, EVENT, &skipped_user, T4 + 2).unwrap();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &missed_id,
        &missed_user,
        T4 + 1,
    )
    .unwrap();
    let due = AssignmentRepo::get(fixture.db.conn(), &missed_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    tick_deadlines(&fixture.db, due + 1).unwrap();
    swap_engine::decide_deadline(
        &fixture.db,
        &missed_id,
        "missed",
        0,
        "No file after the deadline.",
        due + 2,
    )
    .unwrap();
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &missed_id)
            .unwrap()
            .unwrap()
            .status,
        AssignmentStatus::SkippedAfterClaim
    );
    pass_fill_in_unchanged(&fixture.db, EVENT, &skipped_track, 2, due + 3).unwrap();
    pass_fill_in_unchanged(&fixture.db, EVENT, &missed_track, 2, due + 4).unwrap();
    assert!(
        swap_engine::unresolved_turns(&fixture.db, EVENT, 0)
            .unwrap()
            .is_empty(),
        "both tracks are resolved"
    );
    let opened = open_round(&fixture.db, EVENT, 1, due + 5);
    assert!(opened.is_ok(), "the next round must open: {opened:?}");
    let _ = skipped_id;
}

// TODO(scenario): The host passes a missed turn that has no fill-in candidate (proposal pending approval)
#[test]
fn the_host_can_pass_a_missed_turn_with_no_fill_in_candidate() {
    let fixture = Fixture::started(6, EventSettings::default());
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (skipped_user, _skipped_id, skipped_track) = round_zero[0].clone();
    let (missed_user, missed_id, missed_track) = round_zero[1].clone();
    for (user_id, assignment_id, _) in &round_zero[2..] {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 1);
    }
    skip(&fixture.db, EVENT, &skipped_user, T4 + 2).unwrap();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &missed_id,
        &missed_user,
        T4 + 1,
    )
    .unwrap();
    let due = AssignmentRepo::get(fixture.db.conn(), &missed_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    tick_deadlines(&fixture.db, due + 1).unwrap();
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &missed_id)
            .unwrap()
            .unwrap()
            .status,
        AssignmentStatus::Overdue
    );
    assert!(
        fill_in_candidates(&fixture.db, EVENT, &missed_track, 2, due + 2)
            .unwrap()
            .is_empty(),
        "the strict plan leaves no fill-in candidate"
    );

    pass_fill_in_unchanged(&fixture.db, EVENT, &skipped_track, 2, due + 3).unwrap();
    pass_fill_in_unchanged(&fixture.db, EVENT, &missed_track, 2, due + 4).unwrap();

    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &missed_id)
            .unwrap()
            .unwrap()
            .status,
        AssignmentStatus::SkippedAfterClaim,
        "the pass resolves the missed turn"
    );
    assert!(
        HostDecisionRepo::list_open(fixture.db.conn(), EVENT)
            .unwrap()
            .is_empty(),
        "the pass closes the overdue decision"
    );
    assert!(
        swap_engine::unresolved_turns(&fixture.db, EVENT, 0)
            .unwrap()
            .is_empty()
    );
    open_round(&fixture.db, EVENT, 1, due + 5).expect("the next round opens");
}

// TODO(scenario): The fill-in review offers no pass when the turn cannot be passed (proposal pending approval)
#[test]
fn the_fill_in_review_says_when_the_track_can_be_passed() {
    let fixture = Fixture::started(4, EventSettings::default());
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (holder, assignment_id, track) = round_zero[0].clone();
    let review = fill_in_review(&fixture.db, EVENT, &track, 2, T4 + 1).unwrap();
    assert!(!review.passable, "an offered turn has no pass to make");

    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &holder,
        T4 + 1,
    )
    .unwrap();
    let review = fill_in_review(&fixture.db, EVENT, &track, 2, T4 + 2).unwrap();
    assert!(!review.passable, "a live holder has no pass to make");

    let due = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    tick_deadlines(&fixture.db, due + 1).unwrap();
    let review = fill_in_review(&fixture.db, EVENT, &track, 2, due + 2).unwrap();
    assert!(review.passable, "a missed deadline can be passed unchanged");
}

// TODO(scenario): A planned person who pauses becomes a hole and the round opens (proposal pending approval)
#[test]
fn a_round_opens_with_holes_for_people_who_cannot_take_a_track() {
    let fixture = Fixture::started(5, EventSettings::default());
    let planned: Vec<PlanAssignmentRecord> = fixture
        .plan
        .iter()
        .filter(|row| row.round == 0)
        .cloned()
        .collect();
    assert_eq!(planned.len(), 5);
    let absent: Vec<String> = planned
        .iter()
        .take(2)
        .map(|row| row.participant_id.clone())
        .collect();
    for user_id in &absent {
        fixture.pause(user_id);
    }

    let outcome = open_round(&fixture.db, EVENT, 0, T4).unwrap();

    let round_zero = offers(&outcome.effects);
    assert_eq!(round_zero.len(), 3, "every present person gets an offer");
    for (user_id, _, track_code) in &round_zero {
        assert_eq!(&fixture.holder(0, track_code), user_id);
        assert!(!absent.contains(user_id), "an absent person gets no offer");
    }
    let rows = fixture.round_rows(0);
    assert_eq!(rows.len(), 5, "each planned cell keeps one row");
    let holes: Vec<_> = rows
        .iter()
        .filter(|row| row.status == AssignmentStatus::SkippedBeforeClaim)
        .collect();
    assert_eq!(holes.len(), 2);
    assert!(holes.iter().all(|row| absent.contains(&row.participant_id)));
    assert!(holes.iter().all(|row| row.due_at.is_none()));

    let listed = round_holes(&fixture.db, EVENT, 2).unwrap();
    assert_eq!(listed.len(), 2);
    assert!(listed.iter().all(|hole| hole.reason == HoleReason::Paused));
    assert_eq!(
        listed
            .iter()
            .map(|hole| hole.track_code.clone())
            .collect::<HashSet<_>>(),
        holes
            .iter()
            .map(|row| row.track_code.clone())
            .collect::<HashSet<_>>()
    );

    for hole in &holes {
        assert!(
            !SeenRepo::has(
                fixture.db.conn(),
                EVENT,
                &hole.track_code,
                &hole.participant_id
            )
            .unwrap(),
            "a hole never marks the pair seen"
        );
    }
    let cards = HostDecisionRepo::list_open(fixture.db.conn(), EVENT).unwrap();
    assert_eq!(
        cards.iter().filter(|card| card.kind == "fill_in").count(),
        2,
        "one fill-in card per hole"
    );
    // The absent person's own record does not show a turn they never received.
    for user_id in &absent {
        let view = participant_schedule(&fixture.db, EVENT, user_id, T4).unwrap();
        assert!(
            view.own.iter().all(|turn| turn.round_no != 2),
            "a hole is not a turn for the absent person"
        );
    }
    let audit = AuditRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    for hole in &holes {
        assert!(
            audit.iter().any(|entry| {
                entry.action == "Planned turn skipped"
                    && entry.detail_json.contains("\"paused\"")
                    && entry.detail_json.contains(&hole.track_code)
            }),
            "each hole names its reason"
        );
    }
    let plan = PlanRepo::latest(fixture.db.conn(), EVENT).unwrap().unwrap();
    assert_eq!(
        PlanRepo::list_assignments(fixture.db.conn(), EVENT, plan.version)
            .unwrap()
            .len(),
        fixture.plan.len(),
        "the plan does not change"
    );
}

// TODO(scenario): A hole names a reason for each absent person (proposal pending approval)
#[test]
fn a_hole_names_a_reason_for_a_leaver_and_a_person_at_the_cap() {
    let fixture = Fixture::started(4, EventSettings::default());
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    for (user_id, assignment_id, _) in &round_zero {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 1);
    }
    let leaver = round_zero[0].0.clone();
    leave_event(&fixture.db, EVENT, &leaver, LeaveActor::Participant, T4 + 2).unwrap();
    let capped = round_zero[1].0.clone();
    // The person saw one track in round 0. A cap of one refuses the next turn.
    fixture.set_cap(&capped, 1);

    let round_one = offers(&open_round(&fixture.db, EVENT, 1, T4 + 3).unwrap().effects);
    assert_eq!(round_one.len(), 2, "the two remaining people get offers");

    let holes = round_holes(&fixture.db, EVENT, 3).unwrap();
    assert_eq!(holes.len(), 2);
    let left = holes
        .iter()
        .find(|hole| hole.participant_id == leaver)
        .expect("the leaver's cell is a hole");
    assert_eq!(left.reason, HoleReason::Left);
    let at_cap = holes
        .iter()
        .find(|hole| hole.participant_id == capped)
        .expect("the capped person's cell is a hole");
    assert_eq!(at_cap.reason, HoleReason::CapReached);
}

// TODO(scenario): An all-hole round still opens (proposal pending approval)
#[test]
fn an_all_hole_round_still_opens_and_the_next_round_can_open() {
    let fixture = Fixture::started(3, EventSettings::default());
    for index in 0..3 {
        fixture.pause(&user(index));
    }

    let outcome = open_round(&fixture.db, EVENT, 0, T4).unwrap();

    assert_eq!(outcome.offers, 0, "an all-hole round makes no offer");
    assert_eq!(round_holes(&fixture.db, EVENT, 2).unwrap().len(), 3);
    let round = RoundRepo::get(fixture.db.conn(), EVENT, 2)
        .unwrap()
        .expect("the round row exists");
    assert_eq!(round.status, RoundStatus::Open);

    let second = open_round(&fixture.db, EVENT, 1, T4 + 100).unwrap();
    assert_eq!(second.offers, 0);
    assert_eq!(round_holes(&fixture.db, EVENT, 3).unwrap().len(), 3);
}

// TODO(scenario): A fill-in fills a hole and never repeats a seen track (proposal pending approval)
#[test]
fn a_fill_in_fills_a_hole_and_never_repeats_a_seen_track() {
    let fixture = Fixture::started(4, EventSettings::default());
    let planned = fixture
        .plan
        .iter()
        .find(|row| row.round == 0)
        .cloned()
        .unwrap();
    fixture.pause(&planned.participant_id);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    assert_eq!(round_zero.len(), 3);
    for (user_id, assignment_id, _) in &round_zero {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 1);
    }
    assert!(
        !SeenRepo::has(
            fixture.db.conn(),
            EVENT,
            &planned.track_code,
            &planned.participant_id
        )
        .unwrap(),
        "a hole never marks the pair seen"
    );

    // A dedicated fill-in who already saw the hole track is refused.
    add_fill_in(&fixture.db, "volunteer-seen");
    add_fill_in(&fixture.db, "volunteer-new");
    SeenRepo::record(
        fixture.db.conn(),
        EVENT,
        &planned.track_code,
        "volunteer-seen",
        "manual-probe",
        "claim",
        T4 + 2,
    )
    .unwrap();
    let refused = assign_fill_in(
        &fixture.db,
        EVENT,
        &planned.track_code,
        2,
        "volunteer-seen",
        None,
        T4 + 3,
    );
    assert!(
        matches!(refused, Err(EngineError::FillInNotEligible(_))),
        "a person who saw the track cannot take it: {refused:?}"
    );

    let filler = "volunteer-new".to_string();
    assign_fill_in(
        &fixture.db,
        EVENT,
        &planned.track_code,
        2,
        &filler,
        None,
        T4 + 4,
    )
    .unwrap();
    let offer = fixture
        .round_rows(0)
        .into_iter()
        .find(|row| row.participant_id == filler && row.track_code == planned.track_code)
        .expect("the fill-in offer exists");
    fixture.claim_and_submit(&filler, &offer.id, T4 + 5);
    assert!(
        !SeenRepo::has(
            fixture.db.conn(),
            EVENT,
            &planned.track_code,
            &planned.participant_id
        )
        .unwrap(),
        "the hole still does not mark the absent person seen"
    );

    let package = reveal_package(&fixture.db, EVENT).unwrap();
    let track = package
        .album
        .iter()
        .find(|track| track.track_code == planned.track_code)
        .unwrap();
    let credited = track
        .credits
        .iter()
        .find(|credit| credit.participant_id == filler)
        .expect("the fill-in gets the credit");
    assert_eq!(credited.status, AssignmentStatus::Submitted);
    assert!(
        track
            .credits
            .iter()
            .all(|credit| credit.participant_id != planned.participant_id),
        "the absent person gets no credit for a hole"
    );
}

// scenario: A fill-in wins over a late original holder
#[test]
fn a_late_file_from_the_original_holder_does_not_replace_the_fill_in() {
    let fixture = Fixture::started(4, EventSettings::default());
    add_fill_in(&fixture.db, "volunteer");
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (holder, holder_id, track) = round_zero[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &holder_id,
        &holder,
        T4 + 1,
    )
    .unwrap();
    for (user_id, assignment_id, _) in &round_zero[1..] {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 1);
    }
    let due = AssignmentRepo::get(fixture.db.conn(), &holder_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    tick_deadlines(&fixture.db, due).unwrap();
    swap_engine::decide_deadline(
        &fixture.db,
        &holder_id,
        "missed",
        0,
        "No file came",
        due + 60,
    )
    .unwrap();
    let fill = assign_fill_in(&fixture.db, EVENT, &track, 2, "volunteer", None, due + 120).unwrap();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &fill.assignment_id,
        "volunteer",
        due + 180,
    )
    .unwrap();

    let late = submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &holder,
            filename: "late.it",
            bytes: &seed_bytes(210),
        },
        due + 240,
    );
    assert!(late.is_err(), "the app refuses the late file: {late:?}");
    let holders: Vec<(String, AssignmentStatus)> =
        AssignmentRepo::list_active(fixture.db.conn(), EVENT)
            .unwrap()
            .into_iter()
            .filter(|assignment| assignment.track_code == track)
            .map(|assignment| (assignment.participant_id, assignment.status))
            .collect();
    assert_eq!(
        holders,
        vec![("volunteer".to_string(), AssignmentStatus::Claimed)],
        "the fill-in keeps the track"
    );
    let versions = swap_db::FileRepo::list_for_track(fixture.db.conn(), EVENT, &track).unwrap();
    assert!(
        versions
            .iter()
            .all(|file| file.holder_id != holder || file.version == 1),
        "no version from the late holder"
    );
}
