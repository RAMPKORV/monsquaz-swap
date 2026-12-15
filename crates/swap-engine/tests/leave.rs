//! Leave the event with confirmation and host restore (D-051, MSW-109).

use std::sync::{Arc, Mutex};

use swap_core::{AssignmentStatus, Membership, TrackState};
use swap_db::{
    AssignmentRepo, AuditRepo, Db, DeliveryRepo, FileRepo, FillInChainRepo, HostDecisionRepo,
    MetaRepo, PackRecord, PackRepo, ParticipantRepo, PlanAssignmentRecord, PlanRepo, RestoreRepo,
    SeenRepo, TrackRepo,
};
use swap_discord::{
    Action, CustomId, DiscordChannelId, DiscordUserId, DmAttachment, FakeAttachmentFetcher,
    FakeDiscord, InboundEvent, InteractionRef, MessageId, SlashCommand,
};
use swap_engine::blocks::{BlockRequest, block};
use swap_engine::leave::{RESTORED_TEXT, ask_restore, restore_removed};
use swap_engine::{
    Effect, EngineError, EventSettings, FillInFlow, FixedClock, InboundService, JoinRequest,
    LEAVE_CONFIRM_SECS, LeaveActor, PassthroughPreparer, PendingDelivery, RemoveReason,
    SubmitRequest, answer_restore, cancel_restore, claim, create_event_with_secret, fill_in_review,
    generate_schedule, join_with_seed, leave_event, lock_roster, open_round, open_seed_round,
    remove_event, request_restore, reveal_package, signup, start_event, start_event_accepting_gaps,
    submit, tick_deadlines,
};
use swap_files::BlobStore;

const EVENT: &str = "evt-1";
const SECRET: &str = "0000000000000000000000000000002a";
const T0: i64 = 1_000;
const T1: i64 = 2_000;
const T2: i64 = 2_100;
const T3: i64 = 2_200;
const T4: i64 = 2_300;

struct Fixture {
    db: Db,
    store: BlobStore,
    plan: Vec<PlanAssignmentRecord>,
    _directory: tempfile::TempDir,
}

impl Fixture {
    fn seeded(seeded: usize, settings: EventSettings) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let db = Db::open(directory.path().join("swap.db")).unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        create_event_with_secret(&db, EVENT, "Leave Swap", 42, &settings, Some(SECRET), T0)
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
        for index in 0..seeded {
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
                    timezone: "UTC",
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
            plan: Vec::new(),
            _directory: directory,
        }
    }

    fn started(seeded: usize, settings: EventSettings) -> Self {
        let mut fixture = Self::seeded(seeded, settings);
        fixture.lock_and_start();
        fixture
    }

    fn lock_and_start(&mut self) {
        lock_roster(&self.db, EVENT, T1).unwrap();
        self.plan = generate_schedule(&self.db, EVENT, T2).unwrap().assignments;
        // A leaver can leave empty cells. The host confirms them (MSW-217).
        start_event_accepting_gaps(&self.db, EVENT, None, T3).unwrap();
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

    fn membership(&self, user_id: &str) -> Membership {
        ParticipantRepo::get(self.db.conn(), EVENT, user_id)
            .unwrap()
            .unwrap()
            .membership
    }

    fn pending_for(&self, user_id: &str) -> Vec<swap_db::DeliveryRecord> {
        DeliveryRepo::pending(self.db.conn(), 1_000)
            .unwrap()
            .into_iter()
            .filter(|row| row.recipient_id.as_deref() == Some(user_id))
            .collect()
    }

    fn audit_actions(&self) -> Vec<(String, String)> {
        AuditRepo::list_for_event(self.db.conn(), EVENT)
            .unwrap()
            .into_iter()
            .map(|entry| (entry.actor, entry.action))
            .collect()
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

// scenario: A participant leaves while holding a track
#[test]
fn a_leave_skips_a_claimed_track_as_seen_and_returns_it_unchanged() {
    let fixture = Fixture::started(4, EventSettings::default());
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (leaver, assignment_id, track) = round_zero[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &leaver,
        T4 + 1,
    )
    .unwrap();
    let versions_before = FileRepo::list_for_track(fixture.db.conn(), EVENT, &track)
        .unwrap()
        .len();

    let outcome =
        leave_event(&fixture.db, EVENT, &leaver, LeaveActor::Participant, T4 + 2).unwrap();

    let skipped = outcome.skipped.expect("the held track is skipped");
    assert_eq!(skipped.status, AssignmentStatus::SkippedAfterClaim);
    let assignment = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(assignment.status, AssignmentStatus::SkippedAfterClaim);
    assert!(SeenRepo::has(fixture.db.conn(), EVENT, &track, &leaver).unwrap());
    let seen_assignment: Option<String> = fixture
        .db
        .conn()
        .query_row(
            "SELECT assignment_id FROM seen_pairs
             WHERE event_id = ?1 AND track_code = ?2 AND participant_id = ?3",
            [EVENT, track.as_str(), leaver.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(seen_assignment.as_deref(), Some(assignment_id.as_str()));
    assert_eq!(
        TrackRepo::get(fixture.db.conn(), EVENT, &track)
            .unwrap()
            .unwrap()
            .state,
        TrackState::AwaitingHandoff
    );
    assert_eq!(
        FileRepo::list_for_track(fixture.db.conn(), EVENT, &track)
            .unwrap()
            .len(),
        versions_before,
        "the track returns unchanged"
    );
    assert_eq!(fixture.membership(&leaver), Membership::Left);
}

// scenario: A leave before a claim does not count as seen
#[test]
fn a_leave_before_a_claim_is_not_seen() {
    let fixture = Fixture::started(4, EventSettings::default());
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (leaver, assignment_id, track) = round_zero[0].clone();

    leave_event(&fixture.db, EVENT, &leaver, LeaveActor::Participant, T4 + 2).unwrap();

    let assignment = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(assignment.status, AssignmentStatus::SkippedBeforeClaim);
    assert!(!SeenRepo::has(fixture.db.conn(), EVENT, &track, &leaver).unwrap());
}

// scenario: A leaver asks the host to restore them
#[test]
fn a_leaver_can_ask_the_host_to_restore_them_one_time() {
    let fixture = Fixture::started(4, EventSettings::default());
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let leaver = round_zero[0].0.clone();
    leave_event(&fixture.db, EVENT, &leaver, LeaveActor::Participant, T4 + 2).unwrap();

    assert!(
        swap_engine::leave::ask_restore(&fixture.db, EVENT, &leaver, T4 + 3).unwrap(),
        "the first ask raises one decision"
    );
    assert!(
        !swap_engine::leave::ask_restore(&fixture.db, EVENT, &leaver, T4 + 4).unwrap(),
        "a second ask changes nothing"
    );
    let actions = fixture.audit_actions();
    assert_eq!(
        actions
            .iter()
            .filter(|(actor, action)| actor == "Participant" && action == "Restore asked")
            .count(),
        1
    );
    let decision = swap_db::HostDecisionRepo::get(fixture.db.conn(), &format!("restore:{leaver}"))
        .unwrap()
        .expect("the host sees one decision");
    assert_eq!(decision.kind, "restore");
    assert_eq!(decision.status, "open");
    let alerts = DeliveryRepo::pending(fixture.db.conn(), 100).unwrap();
    assert!(
        alerts.iter().any(|row| {
            matches!(
                PendingDelivery::decode(&row.payload),
                Ok(PendingDelivery::HostAlert { content, .. }) if content.contains("asked to return")
            )
        }),
        "the host gets one alert"
    );
}

// scenario: A removed person cannot ask for a restore
#[test]
fn a_removed_person_cannot_ask_for_a_restore() {
    let fixture = Fixture::started(4, EventSettings::default());
    let person = user(0);
    remove_event(&fixture.db, EVENT, &person, RemoveReason::Other, T4 + 2).unwrap();
    assert!(matches!(
        swap_engine::leave::ask_restore(&fixture.db, EVENT, &person, T4 + 3),
        Err(EngineError::ParticipantRemoved)
    ));
    assert!(
        swap_db::HostDecisionRepo::get(fixture.db.conn(), &format!("restore:{person}"))
            .unwrap()
            .is_none(),
        "a removed person raises no restore card"
    );
}

// A host restores a person who asked to come back.
#[test]
fn the_host_restore_button_works_after_the_person_asked() {
    let fixture = Fixture::started(4, EventSettings::default());
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let leaver = round_zero[0].0.clone();
    leave_event(&fixture.db, EVENT, &leaver, LeaveActor::Participant, T4 + 2).unwrap();
    assert!(swap_engine::leave::ask_restore(&fixture.db, EVENT, &leaver, T4 + 3).unwrap());

    // The host presses Restore on the ask card.
    let answer = answer_restore(&fixture.db, EVENT, &leaver, true, T4 + 4).unwrap();
    assert_eq!(answer, swap_engine::leave::RestoreAnswer::Restored);
    assert_eq!(fixture.membership(&leaver), Membership::Active);
    let decision = swap_db::HostDecisionRepo::get(fixture.db.conn(), &format!("restore:{leaver}"))
        .unwrap()
        .expect("the ask card stays in the tracker");
    assert_eq!(decision.status, "accepted");
}

// The host withdraws a restore invite.
// scenario: The host withdraws an unsent restore invitation
#[test]
fn the_host_can_cancel_a_restore_invite() {
    let fixture = Fixture::started(4, EventSettings::default());
    let leaver = user(0);
    leave_event(&fixture.db, EVENT, &leaver, LeaveActor::Participant, T4).unwrap();
    request_restore(&fixture.db, EVENT, &leaver, T4 + 1).unwrap();
    assert!(
        fixture
            .pending_for(&leaver)
            .iter()
            .any(|row| row.kind == "restore"),
        "the invite waits in the outbox"
    );

    cancel_restore(&fixture.db, EVENT, &leaver, T4 + 2).unwrap();
    assert_eq!(fixture.membership(&leaver), Membership::Left);
    assert!(
        !fixture
            .pending_for(&leaver)
            .iter()
            .any(|row| row.kind == "restore"),
        "the withdrawn invite is cancelled"
    );
    assert!(matches!(
        answer_restore(&fixture.db, EVENT, &leaver, true, T4 + 3),
        Err(EngineError::NoPendingRestore)
    ));
    assert!(
        fixture
            .audit_actions()
            .contains(&("Host".to_string(), "Restore cancelled".to_string()))
    );

    // A new invite works after the cancel.
    request_restore(&fixture.db, EVENT, &leaver, T4 + 4).unwrap();
    answer_restore(&fixture.db, EVENT, &leaver, true, T4 + 5).unwrap();
    assert_eq!(fixture.membership(&leaver), Membership::Active);
}

// scenario: A leaver gets no more event DMs
#[test]
fn a_leave_cancels_every_queued_dm_and_writes_an_audit_entry() {
    let fixture = Fixture::started(4, EventSettings::default());
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let leaver = round_zero[0].0.clone();
    assert!(
        !fixture.pending_for(&leaver).is_empty(),
        "the offer is queued"
    );

    let outcome =
        leave_event(&fixture.db, EVENT, &leaver, LeaveActor::Participant, T4 + 2).unwrap();

    assert!(outcome.cancelled_deliveries >= 1);
    // D-127: the leave receipt commits with the leave. It is the only unsent
    // row that remains.
    let pending = fixture.pending_for(&leaver);
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].kind, "left");
    let actions = fixture.audit_actions();
    assert!(actions.contains(&("Participant".to_string(), "Participant left".to_string())));
    assert!(actions.contains(&(
        "Participant".to_string(),
        "Deliveries cancelled".to_string()
    )));
}

#[test]
fn no_dm_is_queued_for_a_leaver_after_the_leave() {
    let fixture = Fixture::started(4, EventSettings::default());
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let leaver = round_zero[0].0.clone();
    leave_event(&fixture.db, EVENT, &leaver, LeaveActor::Participant, T4 + 2).unwrap();
    for (user_id, assignment_id, _) in round_zero.iter().skip(1) {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 3);
    }
    tick_deadlines(&fixture.db, T4 + 1_000_000).unwrap();
    open_round(&fixture.db, EVENT, 1, T4 + 1_000_001).unwrap();
    tick_deadlines(&fixture.db, T4 + 2_000_000).unwrap();

    // The one leave receipt stays; no later event DM is queued.
    let pending = fixture.pending_for(&leaver);
    assert!(pending.iter().all(|row| row.kind == "left"), "{pending:?}");
}

// scenario: A leave starts the fill-in flow
#[test]
fn a_leave_starts_the_fill_in_flow_and_alerts_the_host() {
    let settings = EventSettings {
        fill_in_flow: FillInFlow::AutoChain,
        ..EventSettings::default()
    };
    let fixture = Fixture::started(5, settings);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (leaver, _, track) = round_zero[0].clone();
    for (user_id, assignment_id, _) in round_zero.iter().skip(1) {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 1);
    }

    leave_event(
        &fixture.db,
        EVENT,
        &leaver,
        LeaveActor::Participant,
        T4 + 10,
    )
    .unwrap();

    let chains = FillInChainRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    assert!(
        chains.iter().any(|chain| chain.track_code == track),
        "the fill-in flow starts for the stranded slot"
    );
    let alerts: Vec<_> = DeliveryRepo::pending(fixture.db.conn(), 1_000)
        .unwrap()
        .into_iter()
        .filter(|row| row.kind == "host_alert")
        .collect();
    assert!(!alerts.is_empty(), "the host gets an alert");
}

// MSW-259: the hole of a leaver has no assignment row, so the mission must read
// it from the plan and the membership. A hole with a row is not one of these.
#[test]
fn a_leaver_hole_has_no_assignment_row_and_is_listed() {
    let fixture = Fixture::started(4, EventSettings::default());
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    for (user_id, assignment_id, _) in &round_zero {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 1);
    }
    let leaver = round_zero[0].0.clone();
    leave_event(&fixture.db, EVENT, &leaver, LeaveActor::Host, T4 + 5).unwrap();
    open_round(&fixture.db, EVENT, 1, T4 + 10).unwrap();

    // Round 3 is exchange round index 1: the round the leaver never reaches.
    let holes = swap_engine::left_holes(&fixture.db, EVENT, 3).unwrap();
    assert_eq!(holes.len(), 1, "one hole carries the leaver: {holes:?}");
    assert_eq!(holes[0].participant_id, leaver);
    assert_eq!(holes[0].round_no, 3);
    // The other holders have rows, so they are never in this list.
    let plan = PlanRepo::latest(fixture.db.conn(), EVENT)
        .unwrap()
        .expect("the plan is current");
    let planned = PlanRepo::list_assignments(fixture.db.conn(), EVENT, plan.version).unwrap();
    let holders: Vec<String> = planned
        .iter()
        .filter(|row| row.round == 1 && row.participant_id != leaver)
        .map(|row| row.track_code.clone())
        .collect();
    assert!(
        holes.iter().all(|hole| !holders.contains(&hole.track_code)),
        "a hole with an assignment row is not a left hole"
    );
}

// scenario: Future planned turns of a leaver become gaps
#[test]
fn a_round_open_skips_the_planned_turn_of_a_leaver_as_a_gap() {
    let fixture = Fixture::started(4, EventSettings::default());
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    for (user_id, assignment_id, _) in &round_zero {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 1);
    }
    let leaver = round_zero[0].0.clone();
    leave_event(&fixture.db, EVENT, &leaver, LeaveActor::Host, T4 + 5).unwrap();

    let round_one = offers(&open_round(&fixture.db, EVENT, 1, T4 + 10).unwrap().effects);

    assert_eq!(round_one.len(), 3);
    assert!(round_one.iter().all(|(user_id, _, _)| *user_id != leaver));
    let actions = fixture.audit_actions();
    assert!(actions.contains(&("Host".to_string(), "Participant left".to_string())));
    assert!(
        actions
            .iter()
            .any(|(_, action)| action == "Planned turn skipped")
    );
}

#[test]
fn a_second_leave_is_refused() {
    let fixture = Fixture::started(3, EventSettings::default());
    leave_event(&fixture.db, EVENT, &user(0), LeaveActor::Participant, T4).unwrap();
    assert!(matches!(
        leave_event(
            &fixture.db,
            EVENT,
            &user(0),
            LeaveActor::Participant,
            T4 + 1
        ),
        Err(EngineError::ParticipantLeft)
    ));
}

/// D-051 rule 4: a seed from a person who left before the roster lock keeps
/// circulating. The plan has one track more than people.
// scenario: A seed stays when the owner leaves before the roster lock
#[test]
fn a_seed_from_a_pre_lock_leaver_keeps_circulating() {
    let mut fixture = Fixture::seeded(5, EventSettings::default());
    let leaver = user(4);
    let orphan = TrackRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|track| track.owner_id == leaver)
        .unwrap()
        .code;
    leave_event(
        &fixture.db,
        EVENT,
        &leaver,
        LeaveActor::Participant,
        T0 + 10,
    )
    .unwrap();
    assert_eq!(fixture.membership(&leaver), Membership::Left);

    fixture.lock_and_start();

    assert!(
        fixture.plan.iter().any(|row| row.track_code == orphan),
        "the seed stays in the plan"
    );
    assert!(fixture.plan.iter().all(|row| row.participant_id != leaver));
    for round in 0..3 {
        let rows: Vec<_> = fixture
            .plan
            .iter()
            .filter(|row| row.round == round)
            .collect();
        assert_eq!(rows.len(), 4, "every person works in round {round}");
    }
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    assert_eq!(round_zero.len(), 4);
}

// scenario: A declined restore keeps the participant out
// scenario: The host restore needs the consent of the person
#[test]
fn a_restore_needs_the_persons_consent() {
    let fixture = Fixture::started(4, EventSettings::default());
    let leaver = user(0);
    leave_event(&fixture.db, EVENT, &leaver, LeaveActor::Participant, T4).unwrap();

    request_restore(&fixture.db, EVENT, &leaver, T4 + 1).unwrap();
    assert_eq!(fixture.membership(&leaver), Membership::Left);
    let pending: Vec<_> = fixture
        .pending_for(&leaver)
        .into_iter()
        .filter(|row| row.kind == "restore")
        .collect();
    assert_eq!(pending.len(), 1, "the bot sends one restore DM");
    assert_eq!(pending[0].kind, "restore");
    assert!(matches!(
        request_restore(&fixture.db, EVENT, &leaver, T4 + 2),
        Err(EngineError::RestorePending)
    ));

    answer_restore(&fixture.db, EVENT, &leaver, false, T4 + 3).unwrap();
    assert_eq!(fixture.membership(&leaver), Membership::Left);
    // D-127: the decline reaches the person. It goes through the outbox even
    // though the person is still Left, and the invitation row is cancelled.
    let answers: Vec<_> = fixture
        .pending_for(&leaver)
        .into_iter()
        .filter(|row| row.kind == "restore_answer")
        .collect();
    assert_eq!(answers.len(), 1, "one decline answer");
    assert!(matches!(
        PendingDelivery::decode(&answers[0].payload).unwrap(),
        PendingDelivery::RestoreAnswer { content, .. } if content.contains("You stay out of the event")
    ));
    assert!(matches!(
        answer_restore(&fixture.db, EVENT, &leaver, true, T4 + 4),
        Err(EngineError::NoPendingRestore)
    ));

    request_restore(&fixture.db, EVENT, &leaver, T4 + 5).unwrap();
    answer_restore(&fixture.db, EVENT, &leaver, true, T4 + 6).unwrap();
    assert_eq!(fixture.membership(&leaver), Membership::Active);
    let welcome: Vec<String> = fixture
        .pending_for(&leaver)
        .into_iter()
        .filter(|row| row.kind == "restore_answer")
        .filter_map(|row| match PendingDelivery::decode(&row.payload).ok()? {
            PendingDelivery::RestoreAnswer { content, .. } => Some(content),
            _ => None,
        })
        .collect();
    assert_eq!(welcome.len(), 1);
    assert!(welcome[0].contains("Welcome back."), "{}", welcome[0]);
    let actions = fixture.audit_actions();
    assert!(actions.contains(&("Host".to_string(), "Restore requested".to_string())));
    assert!(actions.contains(&("Participant".to_string(), "Restore declined".to_string())));
    assert!(actions.contains(&(
        "Participant".to_string(),
        "Participant restored".to_string()
    )));
}

// D-127: a second ask after a decline or a cancel opens the host card again.
// scenario: A declined restore keeps the participant out
#[test]
fn a_second_restore_ask_after_a_decline_or_cancel_opens_the_card() {
    let fixture = Fixture::started(3, EventSettings::default());
    let leaver = user(0);
    leave_event(&fixture.db, EVENT, &leaver, LeaveActor::Participant, T4).unwrap();
    let key = format!("restore:{leaver}");

    assert!(ask_restore(&fixture.db, EVENT, &leaver, T4 + 1).unwrap());
    answer_restore(&fixture.db, EVENT, &leaver, false, T4 + 2).unwrap();
    assert!(
        HostDecisionRepo::open_for_key(fixture.db.conn(), EVENT, &key)
            .unwrap()
            .is_none()
    );

    assert!(ask_restore(&fixture.db, EVENT, &leaver, T4 + 3).unwrap());
    assert!(
        HostDecisionRepo::open_for_key(fixture.db.conn(), EVENT, &key)
            .unwrap()
            .is_some(),
        "the second ask must have a host card"
    );
    cancel_restore(&fixture.db, EVENT, &leaver, T4 + 4).unwrap();
    assert!(
        HostDecisionRepo::open_for_key(fixture.db.conn(), EVENT, &key)
            .unwrap()
            .is_none()
    );

    assert!(ask_restore(&fixture.db, EVENT, &leaver, T4 + 5).unwrap());
    assert_eq!(
        answer_restore(&fixture.db, EVENT, &leaver, true, T4 + 6).unwrap(),
        swap_engine::RestoreAnswer::Restored
    );
    assert_eq!(fixture.membership(&leaver), Membership::Active);
}

// D-127: an expired ask closes its host card, so the next ask works.
#[test]
fn an_expired_restore_ask_closes_the_host_card() {
    let fixture = Fixture::started(3, EventSettings::default());
    let leaver = user(0);
    leave_event(&fixture.db, EVENT, &leaver, LeaveActor::Participant, T4).unwrap();
    assert!(ask_restore(&fixture.db, EVENT, &leaver, T4 + 1).unwrap());
    assert!(
        HostDecisionRepo::open_for_key(fixture.db.conn(), EVENT, &format!("restore:{leaver}"))
            .unwrap()
            .is_some()
    );

    assert!(matches!(
        answer_restore(
            &fixture.db,
            EVENT,
            &leaver,
            true,
            T4 + 2 + swap_engine::RESTORE_REQUEST_SECS,
        ),
        Err(EngineError::NoPendingRestore)
    ));

    assert!(
        HostDecisionRepo::open_for_key(fixture.db.conn(), EVENT, &format!("restore:{leaver}"))
            .unwrap()
            .is_none()
    );
    assert!(
        RestoreRepo::pending(fixture.db.conn(), EVENT, &leaver)
            .unwrap()
            .is_none()
    );
    assert!(ask_restore(&fixture.db, EVENT, &leaver, T4 + 3).unwrap());
}

// D-110/D-127: a this-event block beats a pending restore.
#[test]
fn a_block_ends_a_pending_restore_and_keeps_the_person_out() {
    let fixture = Fixture::started(3, EventSettings::default());
    let leaver = user(0);
    leave_event(&fixture.db, EVENT, &leaver, LeaveActor::Participant, T4).unwrap();
    request_restore(&fixture.db, EVENT, &leaver, T4 + 1).unwrap();
    assert_eq!(
        fixture
            .pending_for(&leaver)
            .into_iter()
            .filter(|row| row.kind == "restore")
            .count(),
        1
    );

    block(
        &fixture.db,
        &BlockRequest::in_event(EVENT, &leaver, "User 0", false, ""),
        T4 + 2,
    )
    .unwrap();

    assert_eq!(fixture.membership(&leaver), Membership::Left);
    assert!(
        RestoreRepo::pending(fixture.db.conn(), EVENT, &leaver)
            .unwrap()
            .is_none()
    );
    assert!(
        HostDecisionRepo::open_for_key(fixture.db.conn(), EVENT, &format!("restore:{leaver}"))
            .unwrap()
            .is_none()
    );
    assert!(
        fixture.pending_for(&leaver).is_empty(),
        "the old restore DM is cancelled"
    );
    // A blocked person cannot start a new restore invite either.
    assert!(matches!(
        request_restore(&fixture.db, EVENT, &leaver, T4 + 3),
        Err(EngineError::Blocked)
    ));
    assert!(matches!(
        answer_restore(&fixture.db, EVENT, &leaver, true, T4 + 4),
        Err(EngineError::NoPendingRestore)
    ));
}

// D-117/D-127: a restore before the roster lock goes through the signup path.
// scenario: A pre-lock restore of a no-seed person keeps the seed ask
#[test]
fn a_pre_lock_restore_of_a_no_seed_signup_is_dropped_at_the_lock() {
    let mut fixture = Fixture::seeded(3, EventSettings::default());
    let signup_user = "user-signup";
    signup(&fixture.db, EVENT, signup_user, "Signup", "UTC", 20, T0).unwrap();
    leave_event(
        &fixture.db,
        EVENT,
        signup_user,
        LeaveActor::Participant,
        T0 + 10,
    )
    .unwrap();
    request_restore(&fixture.db, EVENT, signup_user, T0 + 11).unwrap();
    answer_restore(&fixture.db, EVENT, signup_user, true, T0 + 12).unwrap();
    let participant = ParticipantRepo::get(fixture.db.conn(), EVENT, signup_user)
        .unwrap()
        .unwrap();
    assert_eq!(participant.membership, Membership::SignedUp);
    // R9-6: the restore carries the normal seed ask and its deadline, so the
    // person can still send a seed before the lock.
    let answer = fixture
        .pending_for(signup_user)
        .into_iter()
        .filter_map(|row| PendingDelivery::decode(&row.payload).ok())
        .find_map(|delivery| match delivery {
            PendingDelivery::RestoreAnswer { content, .. } => Some(content),
            _ => None,
        })
        .expect("the restore answer");
    assert!(
        answer.contains("Make one track and send it here before"),
        "{answer}"
    );
    assert!(answer.contains("<t:"), "{answer}");
    assert!(answer.contains("not in this swap"), "{answer}");

    fixture.lock_and_start();

    assert!(
        ParticipantRepo::get(fixture.db.conn(), EVENT, signup_user)
            .unwrap()
            .is_none(),
        "D-117 drops a signup with no Round 1 track"
    );
}

#[test]
fn a_pre_lock_restore_of_a_seeded_person_keeps_the_seed() {
    let fixture = Fixture::seeded(3, EventSettings::default());
    let leaver = user(1);
    leave_event(
        &fixture.db,
        EVENT,
        &leaver,
        LeaveActor::Participant,
        T0 + 10,
    )
    .unwrap();
    request_restore(&fixture.db, EVENT, &leaver, T0 + 11).unwrap();
    answer_restore(&fixture.db, EVENT, &leaver, true, T0 + 12).unwrap();

    let participant = ParticipantRepo::get(fixture.db.conn(), EVENT, &leaver)
        .unwrap()
        .unwrap();
    assert_eq!(participant.membership, Membership::Seeded);
}

#[test]
fn a_second_restore_message_reaches_the_person() {
    let fixture = Fixture::started(3, EventSettings::default());
    let person = user(0);
    let restored = |fixture: &Fixture| {
        fixture
            .pending_for(&person)
            .into_iter()
            .filter(|row| {
                row.kind == "dm"
                    && matches!(
                        PendingDelivery::decode(&row.payload),
                        Ok(PendingDelivery::Dm { content, .. }) if content == RESTORED_TEXT
                    )
            })
            .collect::<Vec<_>>()
    };

    remove_event(&fixture.db, EVENT, &person, RemoveReason::Inactive, T4 + 1).unwrap();
    restore_removed(&fixture.db, EVENT, &person, T4 + 2).unwrap();
    let first = restored(&fixture);
    assert_eq!(first.len(), 1);
    DeliveryRepo::mark_sent(fixture.db.conn(), &first[0].id, T4 + 3).unwrap();

    remove_event(&fixture.db, EVENT, &person, RemoveReason::Inactive, T4 + 4).unwrap();
    restore_removed(&fixture.db, EVENT, &person, T4 + 5).unwrap();
    let second = restored(&fixture);
    assert_eq!(second.len(), 1, "the second restore says so again");
    assert_ne!(first[0].id, second[0].id);
}

#[test]
fn a_restore_is_only_for_a_person_who_left() {
    let fixture = Fixture::started(3, EventSettings::default());
    assert!(matches!(
        request_restore(&fixture.db, EVENT, &user(0), T4),
        Err(EngineError::ParticipantNotLeft)
    ));
}

// scenario: The host removes a participant (kick)
// scenario: A mistaken removal can be undone
#[test]
fn a_restored_person_keeps_history_and_never_sees_a_track_twice() {
    let fixture = Fixture::started(4, EventSettings::default());
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (person, assignment_id, seen_track) = round_zero[0].clone();
    fixture.claim_and_submit(&person, &assignment_id, T4 + 1);
    let codes = |rows: Vec<swap_db::SeenPairRecord>| {
        rows.into_iter()
            .map(|row| row.track_code)
            .collect::<Vec<_>>()
    };
    let seen_before =
        codes(SeenRepo::list_for_participant(fixture.db.conn(), EVENT, &person).unwrap());
    assert!(seen_before.contains(&seen_track));

    remove_event(&fixture.db, EVENT, &person, RemoveReason::Inactive, T4 + 3).unwrap();
    assert_eq!(fixture.membership(&person), Membership::Removed);
    let seen_after_removal =
        codes(SeenRepo::list_for_participant(fixture.db.conn(), EVENT, &person).unwrap());
    assert_eq!(
        seen_after_removal, seen_before,
        "a removal never deletes a seen row"
    );

    restore_removed(&fixture.db, EVENT, &person, T4 + 4).unwrap();
    assert_eq!(fixture.membership(&person), Membership::Active);
    let seen_after_restore =
        codes(SeenRepo::list_for_participant(fixture.db.conn(), EVENT, &person).unwrap());
    assert_eq!(
        seen_after_restore, seen_before,
        "the restore keeps every seen row"
    );
    assert!(
        fixture
            .audit_actions()
            .contains(&("Host".to_string(), "Participant restored".to_string())),
        "the restore is audited"
    );
    // The person is told once: one plain restore message is queued.
    let told = fixture.pending_for(&person).into_iter().filter(|row| {
        matches!(
            PendingDelivery::decode(&row.payload),
            Ok(PendingDelivery::Dm { content, .. }) if content == RESTORED_TEXT
        )
    });
    assert_eq!(told.count(), 1, "the restored person gets one message");

    // The seen track is never offered to this person again: the fill-in
    // review names the seen rule, not a temporary state.
    let review = fill_in_review(&fixture.db, EVENT, &seen_track, 2, T4 + 5).unwrap();
    let ineligible = review
        .ineligible
        .iter()
        .find(|row| row.participant_id == person)
        .expect("the review names the restored person");
    assert_eq!(ineligible.reason, "the person has seen the track");

    // History stays: the reveal keeps the submitted credit.
    let package = reveal_package(&fixture.db, EVENT).unwrap();
    let track = package
        .album
        .iter()
        .find(|track| track.track_code == seen_track)
        .expect("the track is in the album");
    assert!(
        track
            .credits
            .iter()
            .any(|credit| credit.participant_id == person
                && credit.status == AssignmentStatus::Submitted),
        "the restored person keeps the credit"
    );
    assert!(matches!(
        restore_removed(&fixture.db, EVENT, &person, T4 + 6),
        Err(EngineError::ParticipantNotRemoved)
    ));
}

// scenario: A confirmed restore starts at the next round
#[test]
fn a_restored_person_gets_planned_turns_from_the_next_round() {
    let fixture = Fixture::started(4, EventSettings::default());
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (leaver, assignment_id, _) = round_zero[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &leaver,
        T4 + 1,
    )
    .unwrap();
    leave_event(&fixture.db, EVENT, &leaver, LeaveActor::Participant, T4 + 2).unwrap();
    for (user_id, assignment_id, _) in round_zero.iter().skip(1) {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 3);
    }
    request_restore(&fixture.db, EVENT, &leaver, T4 + 5).unwrap();
    answer_restore(&fixture.db, EVENT, &leaver, true, T4 + 6).unwrap();

    let round_one = offers(&open_round(&fixture.db, EVENT, 1, T4 + 10).unwrap().effects);

    assert!(round_one.iter().any(|(user_id, _, _)| *user_id == leaver));
    let skipped = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(
        skipped.status,
        AssignmentStatus::SkippedAfterClaim,
        "an auto-skipped turn stays a skip"
    );
}

fn service(
    db: Db,
    store: BlobStore,
    discord: Arc<FakeDiscord>,
    now: i64,
) -> (InboundService, Arc<Mutex<Db>>) {
    let db = Arc::new(Mutex::new(db));
    let service = InboundService::new(
        db.clone(),
        store,
        Arc::new(PassthroughPreparer),
        discord,
        Arc::new(FakeAttachmentFetcher::new()),
        Arc::new(FixedClock(now)),
    );
    (service, db)
}

fn leave_command(user_id: &str) -> InboundEvent {
    InboundEvent::SlashCommand {
        interaction: InteractionRef::new("i-1", "token"),
        user_id: DiscordUserId::new(user_id),
        guild_id: None,
        author_name: None,
        command: SlashCommand::Leave,
        options: Default::default(),
    }
}

fn button(user_id: &str, custom_id: &str) -> InboundEvent {
    InboundEvent::Button {
        interaction: InteractionRef::new("i-2", "token"),
        user_id: DiscordUserId::new(user_id),
        guild_id: None,
        custom_id: CustomId::parse(custom_id).unwrap(),
    }
}

// scenario: The leave command shows a warning first
#[tokio::test]
async fn the_leave_command_shows_a_warning_and_changes_nothing() {
    let fixture = Fixture::started(3, EventSettings::default());
    let discord = Arc::new(FakeDiscord::new());
    let (service, db) = service(fixture.db, fixture.store, discord.clone(), T4);

    service.process(leave_command(&user(0))).await.unwrap();

    let replies = discord.ephemeral_replies();
    assert_eq!(replies.len(), 1);
    let reply = &replies[0].reply;
    assert!(reply.content.contains("Work you have not sent is lost."));
    assert!(
        reply
            .content
            .contains("You get the reveal message at the end.")
    );
    let confirm = CustomId::parse(&reply.buttons[0].custom_id).unwrap();
    assert_eq!(confirm.action(), Action::ConfirmLeave);
    assert_eq!(confirm.event_id(), EVENT);
    assert!(discord.sent_dms().is_empty(), "the warning is not a DM");
    let db = db.lock().unwrap();
    assert_eq!(
        ParticipantRepo::get(db.conn(), EVENT, &user(0))
            .unwrap()
            .unwrap()
            .membership,
        Membership::Active
    );
}

// scenario: The Leave button shows the same warning
#[tokio::test]
async fn the_leave_button_on_a_dm_shows_the_same_warning() {
    let fixture = Fixture::started(3, EventSettings::default());
    let discord = Arc::new(FakeDiscord::new());
    let (service, _db) = service(fixture.db, fixture.store, discord.clone(), T4);

    service
        .process(button(&user(1), "swap:evt-1:leave:"))
        .await
        .unwrap();

    let replies = discord.ephemeral_replies();
    assert_eq!(replies.len(), 1);
    assert!(
        replies[0]
            .reply
            .content
            .contains("Your seed and past credits stay")
    );
    assert!(discord.sent_dms().is_empty());
}

// scenario: A confirmed leave ends with one leave DM
#[tokio::test]
async fn a_confirm_within_15_minutes_leaves_with_one_leave_dm() {
    let fixture = Fixture::started(3, EventSettings::default());
    let discord = Arc::new(FakeDiscord::new());
    let issued = T4;
    let (service, db) = service(
        fixture.db,
        fixture.store,
        discord.clone(),
        issued + LEAVE_CONFIRM_SECS - 1,
    );

    service
        .process(button(&user(0), &format!("swap:evt-1:leave_ok:{issued}")))
        .await
        .unwrap();
    service.drain_pending().await.unwrap();

    {
        let db = db.lock().unwrap();
        assert_eq!(
            ParticipantRepo::get(db.conn(), EVENT, &user(0))
                .unwrap()
                .unwrap()
                .membership,
            Membership::Left
        );
    }
    assert!(
        discord.ephemeral_replies().len() == 1 || !discord.updates().is_empty(),
        "the leave button answers once"
    );
    // D-090: the leave message is a DM, so a restore check can read it. It
    // is the only DM to the leaver.
    let to_leaver: Vec<String> = discord
        .sent_dms()
        .iter()
        .filter(|dm| dm.user_id == DiscordUserId::new(user(0)))
        .map(|dm| dm.message.content.clone())
        .collect();
    assert_eq!(to_leaver.len(), 1, "{to_leaver:?}");
    assert!(
        to_leaver[0].contains("You get the reveal message at the end."),
        "{}",
        to_leaver[0]
    );
    // D-107: the receipt offers the one press that asks the host.
    let receipt = discord
        .sent_dms()
        .into_iter()
        .find(|dm| dm.user_id == DiscordUserId::new(user(0)))
        .expect("the leaver gets the receipt");
    assert_eq!(receipt.message.buttons.len(), 1);
    let ask = CustomId::parse(&receipt.message.buttons[0].custom_id).unwrap();
    assert_eq!(ask.action(), Action::AskRestore);
    assert_eq!(
        receipt.message.buttons[0].label,
        "Ask the host to restore me"
    );
    assert!(discord.sent_files().is_empty());
}

// scenario: An expired confirmation does nothing
#[tokio::test]
async fn an_expired_confirmation_does_nothing_and_says_so() {
    let fixture = Fixture::started(3, EventSettings::default());
    let discord = Arc::new(FakeDiscord::new());
    let issued = T4;
    let (service, db) = service(
        fixture.db,
        fixture.store,
        discord.clone(),
        issued + LEAVE_CONFIRM_SECS + 1,
    );

    service
        .process(button(&user(0), &format!("swap:evt-1:leave_ok:{issued}")))
        .await
        .unwrap();

    let db = db.lock().unwrap();
    assert_eq!(
        ParticipantRepo::get(db.conn(), EVENT, &user(0))
            .unwrap()
            .unwrap()
            .membership,
        Membership::Active
    );
    let replies = discord.ephemeral_replies();
    assert_eq!(replies.len(), 1);
    assert!(replies[0].reply.content.contains("expired"));
}

// scenario: A leaver gets an ephemeral answer to a command
#[tokio::test]
async fn a_leaver_gets_an_ephemeral_answer_and_no_dm_for_other_commands() {
    let fixture = Fixture::started(3, EventSettings::default());
    leave_event(&fixture.db, EVENT, &user(0), LeaveActor::Participant, T4).unwrap();
    let discord = Arc::new(FakeDiscord::new());
    let (service, _db) = service(fixture.db, fixture.store, discord.clone(), T4 + 5);

    service
        .process(InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i-3", "token"),
            user_id: DiscordUserId::new(user(0)),
            guild_id: None,
            author_name: None,
            command: SlashCommand::Claim,
            options: Default::default(),
        })
        .await
        .unwrap();

    assert!(discord.sent_dms().is_empty());
    let replies = discord.ephemeral_replies();
    assert_eq!(replies.len(), 1);
    assert!(replies[0].reply.content.contains("left"));
}

// scenario: A DM with a file or a prompt carries a Leave button
// scenario: An offer DM carries buttons for that offer
#[tokio::test]
async fn an_offer_dm_and_a_track_file_carry_a_leave_button() {
    let fixture = Fixture::started(3, EventSettings::default());
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (holder, assignment_id, _) = round_zero[0].clone();
    let discord = Arc::new(FakeDiscord::new());
    let store = fixture.store.clone();
    let (service, db) = service(fixture.db, fixture.store, discord.clone(), T4 + 1);
    service.drain_pending().await.unwrap();
    {
        let db = db.lock().unwrap();
        claim(&db, &store, EVENT, &assignment_id, &holder, T4 + 1).unwrap();
    }
    service.drain_pending().await.unwrap();

    let offer = discord
        .sent_dms()
        .into_iter()
        .find(|dm| {
            dm.user_id == DiscordUserId::new(holder.clone())
                && dm.message.content.contains("A track for you.")
        })
        .unwrap();
    let actions: Vec<Action> = offer
        .message
        .buttons
        .iter()
        .map(|button| CustomId::parse(&button.custom_id).unwrap().action())
        .collect();
    assert_eq!(
        actions,
        vec![
            Action::Claim,
            Action::Skip,
            Action::OfferHelp,
            Action::Leave
        ]
    );
    let claim_button = CustomId::parse(&offer.message.buttons[0].custom_id).unwrap();
    assert_eq!(claim_button.token(), Some(assignment_id.as_str()));
    let leave = CustomId::parse(&offer.message.buttons[3].custom_id).unwrap();
    assert_eq!(leave.event_id(), EVENT);
    // A skip before a claim writes no seen row, so the answer says the
    // track can come back.
    assert!(
        swap_engine::delivery::OFFER_EXPLANATION.contains("it may come to you again later"),
        "{}",
        swap_engine::delivery::OFFER_EXPLANATION
    );
    let file = discord.sent_files().pop().unwrap();
    assert_eq!(
        CustomId::parse(&file.file.buttons[0].custom_id)
            .unwrap()
            .action(),
        Action::Leave
    );
}

// scenario: A return after a leave stays a return after a restore
#[tokio::test]
async fn the_restore_dm_asks_for_consent_and_confirm_restores() {
    let fixture = Fixture::started(3, EventSettings::default());
    leave_event(&fixture.db, EVENT, &user(0), LeaveActor::Participant, T4).unwrap();
    request_restore(&fixture.db, EVENT, &user(0), T4 + 1).unwrap();
    let discord = Arc::new(FakeDiscord::new());
    let (service, db) = service(fixture.db, fixture.store, discord.clone(), T4 + 2);
    service.drain_pending().await.unwrap();

    let dms: Vec<_> = discord
        .sent_dms()
        .into_iter()
        .filter(|dm| dm.user_id == DiscordUserId::new(user(0)))
        .collect();
    assert_eq!(
        dms.len(),
        2,
        "the leaver gets the leave receipt and the restore DM"
    );
    let restore = dms
        .iter()
        .find(|dm| {
            dm.message
                .content
                .contains("The host asks you to return to the event")
        })
        .expect("the restore DM");
    let actions: Vec<Action> = restore
        .message
        .buttons
        .iter()
        .map(|button| CustomId::parse(&button.custom_id).unwrap().action())
        .collect();
    assert_eq!(
        actions,
        vec![Action::ConfirmRestore, Action::DeclineRestore]
    );

    service
        .process(button(&user(0), &restore.message.buttons[0].custom_id))
        .await
        .unwrap();
    service.drain_pending().await.unwrap();
    {
        let db = db.lock().unwrap();
        assert_eq!(
            ParticipantRepo::get(db.conn(), EVENT, &user(0))
                .unwrap()
                .unwrap()
                .membership,
            Membership::Active
        );
    }
    assert!(
        discord.ephemeral_replies().len() == 1 || !discord.updates().is_empty(),
        "the restore button answers once"
    );
    // D-090: the return is a DM, so a restore check can read it. D-124:
    // one mode-aware welcome, not a pair of them.
    let welcomes: Vec<_> = discord
        .sent_dms()
        .into_iter()
        .filter(|dm| {
            dm.user_id == DiscordUserId::new(user(0))
                && dm.message.content.contains("Welcome back.")
        })
        .collect();
    assert_eq!(welcomes.len(), 1, "one welcome: {welcomes:?}");
    assert_eq!(
        welcomes[0].message.content,
        "Leave Swap: Welcome back. You get your planned turns again from the next round that opens."
    );
}

#[test]
fn a_restore_keeps_a_paused_person_paused() {
    use swap_core::Readiness;

    let fixture = Fixture::started(3, EventSettings::default());
    {
        let mut participant = ParticipantRepo::get(fixture.db.conn(), EVENT, &user(0))
            .unwrap()
            .unwrap();
        participant.readiness = Readiness::Paused;
        ParticipantRepo::upsert(fixture.db.conn(), &participant).unwrap();
    }
    leave_event(&fixture.db, EVENT, &user(0), LeaveActor::Host, T4).unwrap();
    request_restore(&fixture.db, EVENT, &user(0), T4 + 1).unwrap();
    assert_eq!(
        answer_restore(&fixture.db, EVENT, &user(0), true, T4 + 2).unwrap(),
        swap_engine::RestoreAnswer::Restored
    );
    let participant = ParticipantRepo::get(fixture.db.conn(), EVENT, &user(0))
        .unwrap()
        .unwrap();
    assert_eq!(participant.membership, Membership::Active);
    assert_eq!(
        participant.readiness,
        Readiness::Paused,
        "a restore must not silently unpause the person"
    );
}

// scenario: A restore in schedule review voids the draft plan
#[test]
fn a_restore_in_schedule_review_invalidates_the_draft_plan() {
    let mut fixture = Fixture::seeded(4, EventSettings::default());
    lock_roster(&fixture.db, EVENT, T1).unwrap();
    fixture.plan = generate_schedule(&fixture.db, EVENT, T2)
        .unwrap()
        .assignments;
    leave_event(&fixture.db, EVENT, &user(0), LeaveActor::Host, T2 + 1).unwrap();
    request_restore(&fixture.db, EVENT, &user(0), T2 + 2).unwrap();
    answer_restore(&fixture.db, EVENT, &user(0), true, T2 + 3).unwrap();

    assert!(
        PlanRepo::latest(fixture.db.conn(), EVENT)
            .unwrap()
            .is_none(),
        "the draft plan must be void"
    );
    assert!(
        fixture
            .audit_actions()
            .iter()
            .any(|(_, action)| { action == "Draft schedule invalidated" })
    );
    let pending = DeliveryRepo::pending(fixture.db.conn(), 100).unwrap();
    assert!(pending.iter().any(|row| {
        String::from_utf8_lossy(&row.payload).contains("Generate the schedule again")
    }));
    assert!(matches!(
        start_event(&fixture.db, EVENT, T3),
        Err(EngineError::NoPlan)
    ));
    let regenerated = generate_schedule(&fixture.db, EVENT, T3).unwrap();
    assert_eq!(
        regenerated.version, 2,
        "a new plan after a void must not reuse version 1"
    );
}

// scenario: A restore invitation expires after 7 days
#[test]
fn a_restore_invitation_expires_after_seven_days() {
    let fixture = Fixture::started(3, EventSettings::default());
    leave_event(&fixture.db, EVENT, &user(0), LeaveActor::Host, T4).unwrap();
    request_restore(&fixture.db, EVENT, &user(0), T4 + 1).unwrap();
    let expired = answer_restore(
        &fixture.db,
        EVENT,
        &user(0),
        true,
        T4 + 1 + swap_engine::RESTORE_REQUEST_SECS + 1,
    );
    assert!(matches!(expired, Err(EngineError::NoPendingRestore)));
    assert_eq!(fixture.membership(&user(0)), Membership::Left);
    assert!(
        fixture
            .audit_actions()
            .iter()
            .any(|(_, action)| action == "Restore expired")
    );
    request_restore(&fixture.db, EVENT, &user(0), T4 + 1 + 8 * 86_400).unwrap();
    answer_restore(&fixture.db, EVENT, &user(0), true, T4 + 1 + 8 * 86_400).unwrap();
    assert_eq!(fixture.membership(&user(0)), Membership::Active);
}

#[test]
fn a_new_restore_request_replaces_an_expired_pending_invitation() {
    let fixture = Fixture::started(3, EventSettings::default());
    leave_event(&fixture.db, EVENT, &user(0), LeaveActor::Host, T4).unwrap();
    request_restore(&fixture.db, EVENT, &user(0), T4 + 1).unwrap();
    let fresh = T4 + 1 + swap_engine::RESTORE_REQUEST_SECS + 1;
    request_restore(&fixture.db, EVENT, &user(0), fresh)
        .expect("an expired pending invitation must not block a new one");
    let pending = swap_db::RestoreRepo::pending(fixture.db.conn(), EVENT, &user(0))
        .unwrap()
        .unwrap();
    assert_eq!(pending.requested_at, fresh);
    // D-127: the expired invite is cancelled, so only the fresh one waits.
    let restores: Vec<_> = fixture
        .pending_for(&user(0))
        .into_iter()
        .filter(|row| row.kind == "restore")
        .collect();
    assert_eq!(restores.len(), 1, "the expired invite is cancelled");
    match PendingDelivery::decode(&restores[0].payload).unwrap() {
        PendingDelivery::Restore { issued_at, .. } => assert_eq!(issued_at, fresh),
        other => panic!("expected a restore invite, got {other:?}"),
    }
    assert!(
        fixture
            .audit_actions()
            .iter()
            .any(|(_, action)| action == "Restore expired")
    );
}

// scenario: The host marks a participant as left
#[test]
fn the_host_marks_a_participant_as_left() {
    let fixture = Fixture::started(3, EventSettings::default());
    leave_event(&fixture.db, EVENT, &user(0), LeaveActor::Host, T4).unwrap();
    assert_eq!(fixture.membership(&user(0)), Membership::Left);
    assert!(
        fixture
            .audit_actions()
            .contains(&("Host".to_string(), "Participant left".to_string()))
    );
    // D-127: the host path sends the same leave receipt as the person path.
    let pending: Vec<_> = fixture
        .pending_for(&user(0))
        .into_iter()
        .filter(|row| row.kind == "left")
        .collect();
    assert_eq!(pending.len(), 1);
}

// scenario: A leaver keeps past credits
#[test]
fn a_leaver_keeps_past_credits() {
    let fixture = Fixture::started(4, EventSettings::default());
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (leaver, assignment_id, track) = round_zero[0].clone();
    for (user_id, assignment_id, _) in &round_zero {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 1);
    }
    assert_eq!(assignment_id, round_zero[0].1);
    leave_event(&fixture.db, EVENT, &leaver, LeaveActor::Host, T4 + 2).unwrap();
    let package = reveal_package(&fixture.db, EVENT).unwrap();
    let credits = &package
        .album
        .iter()
        .find(|entry| entry.track_code == track)
        .unwrap()
        .credits;
    assert!(credits.iter().any(|credit| credit.participant_id == leaver));
}

// scenario: A leaver who sends a file gets one direct answer
#[tokio::test]
async fn a_leaver_who_sends_a_file_gets_one_direct_answer() {
    let fixture = Fixture::started(3, EventSettings::default());
    leave_event(&fixture.db, EVENT, &user(0), LeaveActor::Participant, T4).unwrap();
    let discord = Arc::new(FakeDiscord::new());
    let (service, _db) = service(fixture.db, fixture.store, discord.clone(), T4 + 1);
    service
        .process(InboundEvent::DmAttachment {
            user_id: DiscordUserId::new(user(0)),
            channel_id: DiscordChannelId::new("dm-1"),
            message_id: MessageId::new("m-leaver"),
            author_name: None,
            author_handle: None,
            attachment: DmAttachment {
                id: "a-leaver".to_string(),
                filename: "late.it".to_string(),
                size: 8,
                url: "https://cdn.discordapp.com/attachments/1/2/late.it".to_string(),
            },
        })
        .await
        .unwrap();
    service.drain_pending().await.unwrap();
    let dms: Vec<_> = discord
        .sent_dms()
        .into_iter()
        .filter(|dm| dm.user_id == DiscordUserId::new(user(0)))
        .collect();
    assert_eq!(dms.len(), 2, "the leave receipt and the file answer");
    assert!(
        dms.iter()
            .any(|dm| dm.message.content.contains("did not keep this file"))
    );
    assert!(dms.iter().any(|dm| {
        dm.message
            .content
            .contains("You are marked as left in the swap.")
    }));
    assert!(discord.sent_files().is_empty());
}

// TODO(scenario): A person who left can ask the host to restore them (participant review, proposal pending approval)
#[tokio::test]
async fn a_person_who_left_can_ask_the_host_to_restore_them() {
    let fixture = Fixture::started(3, EventSettings::default());
    let person = user(0);
    leave_event(&fixture.db, EVENT, &person, LeaveActor::Participant, T4 + 3).unwrap();
    let discord = Arc::new(FakeDiscord::new());
    let (service, _db) = service(fixture.db, fixture.store, discord.clone(), T4 + 10);
    let custom_id = CustomId::new(EVENT, Action::AskRestore, None)
        .unwrap()
        .to_string();
    service.process(button(&person, &custom_id)).await.unwrap();
    let asked = discord.ephemeral_replies().iter().any(|reply| {
        reply
            .reply
            .content
            .contains("asked the host to restore you")
    }) || discord.updates().iter().any(|update| {
        update
            .message
            .content
            .contains("asked the host to restore you")
    });
    assert!(asked, "the ask answers once");
    let left = discord
        .ephemeral_replies()
        .iter()
        .any(|reply| reply.reply.content.contains("You left this swap."))
        || discord
            .updates()
            .iter()
            .any(|update| update.message.content.contains("You left this swap."));
    assert!(!left);
}

// R7 participant S8 / D-107: a left person who runs join or status reads the
// route back and gets the restore button, even without the leave receipt.
// scenario: A left person who asks again reads the restore route
#[tokio::test]
async fn a_left_person_who_asks_again_reads_the_restore_route() {
    let fixture = Fixture::started(3, EventSettings::default());
    let person = user(0);
    leave_event(&fixture.db, EVENT, &person, LeaveActor::Participant, T4 + 3).unwrap();
    let discord = Arc::new(FakeDiscord::new());
    let (service, _db) = service(fixture.db, fixture.store, discord.clone(), T4 + 10);
    for command in [SlashCommand::Join, SlashCommand::Status] {
        service
            .process(InboundEvent::SlashCommand {
                interaction: InteractionRef::new("i-left", "token"),
                user_id: DiscordUserId::new(&person),
                guild_id: None,
                author_name: None,
                command,
                options: Default::default(),
            })
            .await
            .unwrap();
        let reply = discord
            .ephemeral_replies()
            .last()
            .map(|reply| reply.reply.clone())
            .expect("the answer is private");
        assert!(
            reply.content.contains("Ask the host to restore you"),
            "{}",
            reply.content
        );
        assert!(
            reply
                .buttons
                .iter()
                .any(|button| button.label == "Ask the host to restore me"),
            "{:?}",
            reply.buttons
        );
    }
}
