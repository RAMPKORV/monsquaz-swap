//! Host remove and alt-account link (MSW-116, D-058).
//!
//! Remove uses the leave mechanics without consent, so a held turn is revoked
//! and the slot becomes a hole. A link merges the seen sets and the own-track
//! exclusions of two accounts of one person. The seen ledger is never copied,
//! so an unlink restores the previous state.

use swap_core::{AssignmentStatus, Membership, TrackState};
use swap_db::{
    AssignmentRepo, AuditRepo, Db, DeliveryRepo, FileRepo, MetaRepo, PackRecord, PackRepo,
    ParticipantRepo, PlanAssignmentRecord, SeenRepo, TrackRepo,
};
use swap_engine::{
    EngineError, EventSettings, JoinRequest, PassthroughPreparer, REMOVED_TEXT, RemoveReason,
    SubmitRequest, claim, create_event_with_secret, fill_in_review, generate_schedule,
    join_with_seed, link_accounts, lock_roster, open_round, open_seed_round, remove_event,
    reveal_package, skip, start_event_accepting_gaps, submit, unlink_accounts,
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
    fn seeded(seeded: usize) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let db = Db::open(directory.path().join("swap.db")).unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        create_event_with_secret(
            &db,
            EVENT,
            "Link Swap",
            42,
            &EventSettings::default(),
            Some(SECRET),
            T0,
        )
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

    fn started(seeded: usize) -> Self {
        let mut fixture = Self::seeded(seeded);
        lock_roster(&fixture.db, EVENT, T1).unwrap();
        fixture.plan = generate_schedule(&fixture.db, EVENT, T2)
            .unwrap()
            .assignments;
        start_event_accepting_gaps(&fixture.db, EVENT, None, T3).unwrap();
        fixture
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

    fn seen_count(&self) -> usize {
        SeenRepo::list_for_event(self.db.conn(), EVENT)
            .unwrap()
            .len()
    }

    fn pending_for(&self, user_id: &str) -> Vec<swap_db::DeliveryRecord> {
        DeliveryRepo::pending(self.db.conn(), 1_000)
            .unwrap()
            .into_iter()
            .filter(|row| row.recipient_id.as_deref() == Some(user_id))
            .collect()
    }

    fn actions(&self) -> Vec<(String, String)> {
        AuditRepo::list_for_event(self.db.conn(), EVENT)
            .unwrap()
            .into_iter()
            .map(|entry| (entry.actor, entry.action))
            .collect()
    }

    fn audit_detail(&self, action: &str) -> serde_json::Value {
        let entry = AuditRepo::list_for_event(self.db.conn(), EVENT)
            .unwrap()
            .into_iter()
            .find(|entry| entry.action == action)
            .expect("the audit entry exists");
        serde_json::from_str(&entry.detail_json).unwrap()
    }

    /// The round-1 holder of one track, from the committed plan.
    fn planned_holder(&self, round: u32, track: &str) -> String {
        self.plan
            .iter()
            .find(|row| row.round == round && row.track_code == track)
            .map(|row| row.participant_id.clone())
            .expect("the plan holds the track in that round")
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

/// A person who signed up as a fill-in, so they are in the roster and hold no
/// track.
fn add_fill_in(db: &Db, user_id: &str) {
    ParticipantRepo::upsert(
        db.conn(),
        &swap_db::ParticipantRecord {
            event_id: EVENT.to_string(),
            user_id: user_id.to_string(),
            display_name: "Volunteer".to_string(),
            role: swap_core::Role::FillIn,
            membership: Membership::Active,
            readiness: swap_core::Readiness::Ready,
            timezone: "UTC".to_string(),
            max_handoffs: 20,
            created_at: T0,
            updated_at: T0,
        },
    )
    .unwrap();
}

fn offers(effects: &[swap_engine::Effect]) -> Vec<(String, String, String)> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            swap_engine::Effect::Offer {
                user_id,
                assignment_id,
                track_code,
                ..
            } => Some((user_id.clone(), assignment_id.clone(), track_code.clone())),
            _ => None,
        })
        .collect()
}

// ---- Remove -------------------------------------------------------------

// TODO(scenario): The host removes a participant who holds an offered track (MSW-116, proposal pending approval)
#[test]
fn removing_an_offered_holder_writes_no_seen_row_and_the_round_still_opens() {
    let fixture = Fixture::started(4);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (removed, assignment_id, track) = round_zero[0].clone();
    for (user_id, assignment_id, _) in round_zero.iter().skip(1) {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 1);
    }

    let outcome =
        remove_event(&fixture.db, EVENT, &removed, RemoveReason::Inactive, T4 + 2).unwrap();

    let revoked = outcome.revoked.expect("the held turn is revoked");
    assert_eq!(revoked.status, AssignmentStatus::Revoked);
    assert_eq!(revoked.track_code, track);
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &assignment_id)
            .unwrap()
            .unwrap()
            .status,
        AssignmentStatus::Revoked
    );
    assert!(
        !SeenRepo::has(fixture.db.conn(), EVENT, &track, &removed).unwrap(),
        "a revocation is not a receipt"
    );
    assert_eq!(
        TrackRepo::get(fixture.db.conn(), EVENT, &track)
            .unwrap()
            .unwrap()
            .state,
        TrackState::AwaitingHandoff,
        "the track returns unchanged"
    );
    assert_eq!(fixture.membership(&removed), Membership::Removed);

    let round_one = offers(&open_round(&fixture.db, EVENT, 1, T4 + 100).unwrap().effects);
    assert_eq!(round_one.len(), 3, "the round opens for everyone else");
    assert!(round_one.iter().all(|(user_id, _, _)| *user_id != removed));
    assert!(
        fixture
            .actions()
            .iter()
            .any(|(_, action)| action == "Planned turn skipped"),
        "the planned turn of a removed person is a gap"
    );
}

// TODO(scenario): A seed stays when the host removes the owner before the roster lock (MSW-116, proposal pending approval)
#[test]
fn a_seed_from_a_removed_pre_lock_seeder_keeps_circulating() {
    let mut fixture = Fixture::seeded(5);
    let removed = user(4);
    let orphan = TrackRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|track| track.owner_id == removed)
        .unwrap()
        .code;
    remove_event(
        &fixture.db,
        EVENT,
        &removed,
        RemoveReason::Inactive,
        T0 + 10,
    )
    .unwrap();

    lock_roster(&fixture.db, EVENT, T1).unwrap();
    fixture.plan = generate_schedule(&fixture.db, EVENT, T2)
        .unwrap()
        .assignments;
    start_event_accepting_gaps(&fixture.db, EVENT, None, T3).unwrap();

    assert!(
        fixture.plan.iter().any(|row| row.track_code == orphan),
        "the seed stays in the plan"
    );
    assert!(fixture.plan.iter().all(|row| row.participant_id != removed));
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    assert_eq!(round_zero.len(), 4);
}

// TODO(scenario): The host removes a seeder (MSW-116, proposal pending approval)
#[test]
fn removing_a_seeder_keeps_the_credit_in_the_reveal() {
    let fixture = Fixture::started(4);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    for (user_id, assignment_id, _) in &round_zero {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 1);
    }
    let removed = user(1);
    let own_track = TrackRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|track| track.owner_id == removed)
        .expect("the participant seeded one track");

    remove_event(
        &fixture.db,
        EVENT,
        &removed,
        RemoveReason::AskedToStop,
        T4 + 2,
    )
    .unwrap();

    let package = reveal_package(&fixture.db, EVENT).unwrap();
    let track = package
        .album
        .iter()
        .find(|track| track.track_code == own_track.code)
        .expect("the seed stays in the album");
    assert_eq!(track.seed_owner_id, removed);
    assert_eq!(track.seed_owner_name, "User 1");
    assert!(
        track.versions.iter().all(|version| version.playable
            || version.role == swap_engine::RevealVersionRole::Edit),
        "the seed version stays"
    );
    assert!(
        FileRepo::list_for_track(fixture.db.conn(), EVENT, &own_track.code)
            .unwrap()
            .iter()
            .any(|file| file.holder_id == removed),
        "the removed seeder keeps the seed version"
    );
}

// TODO(scenario): A removal of a claimed turn writes no skip row (MSW-116, proposal pending approval)
#[test]
fn removing_a_claimed_holder_keeps_only_the_claim_row() {
    let fixture = Fixture::started(4);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (removed, assignment_id, track) = round_zero[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &removed,
        T4 + 1,
    )
    .unwrap();
    assert!(SeenRepo::has(fixture.db.conn(), EVENT, &track, &removed).unwrap());

    remove_event(&fixture.db, EVENT, &removed, RemoveReason::Other, T4 + 2).unwrap();

    let rows = SeenRepo::list_for_participant(fixture.db.conn(), EVENT, &removed).unwrap();
    assert_eq!(rows.len(), 1, "the receipt of the claim stays");
    assert_eq!(rows[0].reason, "claim", "the removal writes no skip row");
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &assignment_id)
            .unwrap()
            .unwrap()
            .status,
        AssignmentStatus::Revoked
    );
    assert_eq!(
        TrackRepo::get(fixture.db.conn(), EVENT, &track)
            .unwrap()
            .unwrap()
            .state,
        TrackState::AwaitingHandoff
    );
}

// TODO(scenario): A removed person gets one plain message (MSW-116, proposal pending approval)
#[test]
fn a_removed_person_gets_one_plain_message_and_no_more_dms() {
    let fixture = Fixture::started(4);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let removed = round_zero[0].0.clone();
    for (user_id, assignment_id, _) in round_zero.iter().skip(1) {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 1);
    }

    remove_event(&fixture.db, EVENT, &removed, RemoveReason::Conduct, T4 + 2).unwrap();

    let pending = fixture.pending_for(&removed);
    assert_eq!(pending.len(), 1, "the person is told once");
    assert_eq!(pending[0].kind, "removed");
    for blame in ["ban", "broke", "rule", "fault", "conduct"] {
        assert!(
            !REMOVED_TEXT.to_lowercase().contains(blame),
            "the message carries no blame: {blame}"
        );
    }
    assert!(!REMOVED_TEXT.contains("You left the swap"));

    swap_engine::tick_deadlines(&fixture.db, T4 + 1_000_000).unwrap();
    let _ = open_round(&fixture.db, EVENT, 1, T4 + 1_000_001);
    swap_engine::tick_deadlines(&fixture.db, T4 + 2_000_000).unwrap();
    assert!(
        fixture.pending_for(&removed).len() <= 1,
        "no new DM reaches a removed person"
    );
}

// TODO(scenario): A removal is audited with its reason (MSW-116, proposal pending approval)
#[test]
fn a_removal_is_audited_with_a_reason_from_the_short_list() {
    let fixture = Fixture::started(4);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let removed = round_zero[0].0.clone();

    remove_event(&fixture.db, EVENT, &removed, RemoveReason::Conduct, T4 + 2).unwrap();

    assert!(
        fixture
            .actions()
            .contains(&("Host".to_string(), "Participant removed".to_string()))
    );
    let detail = fixture.audit_detail("Participant removed");
    assert_eq!(detail["participantId"], removed);
    assert_eq!(detail["reason"], "conduct");
    for reason in RemoveReason::ALL {
        assert_eq!(RemoveReason::from_code(reason.code()), Some(reason));
    }
}

#[test]
fn a_second_removal_is_refused_and_names_the_fix() {
    let fixture = Fixture::started(3);
    remove_event(&fixture.db, EVENT, &user(0), RemoveReason::Other, T4).unwrap();

    let error =
        remove_event(&fixture.db, EVENT, &user(0), RemoveReason::Other, T4 + 1).unwrap_err();
    let text = error.to_string();
    assert!(matches!(error, EngineError::ParticipantNotInEvent(_)));
    assert!(
        text.contains("pick a participant"),
        "the fix is named: {text}"
    );
}

// ---- Alt-account link ----------------------------------------------------

// TODO(scenario): A linked account blocks a seen pair for both accounts (MSW-116, proposal pending approval)
#[test]
fn linking_blocks_an_offer_that_the_other_account_has_seen() {
    let fixture = Fixture::started(4);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (watcher, _, track) = round_zero[0].clone();
    for (user_id, assignment_id, _) in &round_zero {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 1);
    }
    let planned = fixture.planned_holder(1, &track);
    assert_ne!(planned, watcher);

    link_accounts(&fixture.db, EVENT, &planned, &watcher, T4 + 2).unwrap();

    let round_one = offers(&open_round(&fixture.db, EVENT, 1, T4 + 100).unwrap().effects);
    assert!(
        round_one
            .iter()
            .all(|(user_id, _, _)| *user_id != planned && *user_id != watcher),
        "the group has seen both tracks of the swap"
    );
    assert_eq!(round_one.len(), 2, "the other two people get their turn");
    let detail = fixture.audit_detail("Planned turn skipped");
    assert!(
        detail["reason"]
            .as_str()
            .is_some_and(|reason| reason.contains("seen")),
        "the audit names the reason: {detail}"
    );
}

// TODO(scenario): A linked account blocks an own-track offer (MSW-116, proposal pending approval)
#[test]
fn linking_blocks_an_offer_for_a_track_the_other_account_seeded() {
    let fixture = Fixture::started(4);
    add_fill_in(&fixture.db, "volunteer");
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (stranded, _, track) = round_zero[0].clone();
    skip(&fixture.db, EVENT, &stranded, T4 + 1).unwrap();
    let owner = TrackRepo::get(fixture.db.conn(), EVENT, &track)
        .unwrap()
        .unwrap()
        .owner_id;

    let before = fill_in_review(&fixture.db, EVENT, &track, 2, T4 + 2).unwrap();
    assert!(
        before
            .candidates
            .iter()
            .any(|candidate| candidate.participant_id == "volunteer"),
        "the person could take the slot before the link"
    );

    link_accounts(&fixture.db, EVENT, &owner, "volunteer", T4 + 3).unwrap();

    let after = fill_in_review(&fixture.db, EVENT, &track, 2, T4 + 4).unwrap();
    assert!(
        after
            .candidates
            .iter()
            .all(|candidate| candidate.participant_id != "volunteer"),
        "the linked account owns the track"
    );
    let ineligible = after
        .ineligible
        .iter()
        .find(|row| row.participant_id == "volunteer")
        .expect("the review names the person");
    assert_eq!(ineligible.reason, "the person owns the track");
}

// TODO(scenario): Linking an alt account keeps the open round (MSW-116, proposal pending approval)
#[test]
fn linking_keeps_the_open_round_and_creates_no_duplicate() {
    let fixture = Fixture::started(4);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (first, first_assignment, first_track) = round_zero[0].clone();
    let (second, second_assignment, second_track) = round_zero[1].clone();
    let before = AssignmentRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .len();

    link_accounts(&fixture.db, EVENT, &first, &second, T4 + 1).unwrap();

    let rows = AssignmentRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    assert_eq!(rows.len(), before, "no assignment is added or merged away");
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &first_assignment)
            .unwrap()
            .unwrap()
            .status,
        AssignmentStatus::Offered
    );
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &second_assignment)
            .unwrap()
            .unwrap()
            .status,
        AssignmentStatus::Offered
    );
    assert_ne!(first_track, second_track);
    let mut tracks: Vec<String> = rows
        .iter()
        .filter(|row| {
            matches!(
                row.status,
                AssignmentStatus::Offered | AssignmentStatus::Claimed | AssignmentStatus::Overdue
            )
        })
        .map(|row| row.track_code.clone())
        .collect();
    tracks.sort();
    let unique = {
        let mut sorted = tracks.clone();
        sorted.dedup();
        sorted
    };
    assert_eq!(tracks, unique, "one holder per track");
}

// TODO(scenario): The host unlinks an alt account (MSW-116, proposal pending approval)
#[test]
fn unlinking_restores_the_previous_state() {
    let fixture = Fixture::started(4);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (watcher, _, track) = round_zero[0].clone();
    for (user_id, assignment_id, _) in &round_zero {
        fixture.claim_and_submit(user_id, assignment_id, T4 + 1);
    }
    let planned = fixture.planned_holder(1, &track);
    let seen_before = fixture.seen_count();

    link_accounts(&fixture.db, EVENT, &planned, &watcher, T4 + 2).unwrap();
    assert_eq!(fixture.seen_count(), seen_before, "no seen row is copied");
    unlink_accounts(&fixture.db, EVENT, &planned, T4 + 3).unwrap();
    assert_eq!(fixture.seen_count(), seen_before);

    let round_one = offers(&open_round(&fixture.db, EVENT, 1, T4 + 100).unwrap().effects);
    assert_eq!(round_one.len(), 4, "the cell is a live offer again");
    assert!(round_one.iter().any(|(user_id, _, _)| *user_id == planned));
    let actions = fixture.actions();
    assert!(actions.contains(&("Host".to_string(), "Alt account linked".to_string())));
    assert!(actions.contains(&("Host".to_string(), "Alt account unlinked".to_string())));
}

#[test]
fn a_link_never_reaches_participant_text() {
    let fixture = Fixture::started(4);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let before: usize = round_zero
        .iter()
        .map(|(user_id, _, _)| fixture.pending_for(user_id).len())
        .sum();

    link_accounts(
        &fixture.db,
        EVENT,
        &round_zero[0].0,
        &round_zero[1].0,
        T4 + 1,
    )
    .unwrap();

    let after: usize = round_zero
        .iter()
        .map(|(user_id, _, _)| fixture.pending_for(user_id).len())
        .sum();
    assert_eq!(after, before, "a link sends no participant message");
}

#[test]
fn linking_the_same_account_twice_is_refused_and_names_the_fix() {
    let fixture = Fixture::started(3);
    let error = link_accounts(&fixture.db, EVENT, &user(0), &user(0), T4 + 1).unwrap_err();
    assert!(matches!(error, EngineError::LinkSameAccount));
    assert!(error.to_string().contains("pick another account"));

    link_accounts(&fixture.db, EVENT, &user(0), &user(1), T4 + 2).unwrap();
    let error = link_accounts(&fixture.db, EVENT, &user(0), &user(2), T4 + 3).unwrap_err();
    assert!(matches!(error, EngineError::LinkAlreadyLinked(_)));
    assert!(error.to_string().contains("unlink"));
    let error = link_accounts(&fixture.db, EVENT, &user(2), &user(1), T4 + 4).unwrap_err();
    assert!(matches!(error, EngineError::LinkAccountBusy(_)));
    assert!(error.to_string().contains("unlink"));
}

#[test]
fn a_link_does_not_move_a_track_between_accounts() {
    let fixture = Fixture::started(4);
    let round_zero = offers(&open_round(&fixture.db, EVENT, 0, T4).unwrap().effects);
    let (first, _, _) = round_zero[0].clone();
    let (second, _, _) = round_zero[1].clone();
    let first_files = FileRepo::list_for_holder(fixture.db.conn(), EVENT, &first)
        .unwrap()
        .len();

    link_accounts(&fixture.db, EVENT, &second, &first, T4 + 1).unwrap();

    assert_eq!(
        FileRepo::list_for_holder(fixture.db.conn(), EVENT, &first)
            .unwrap()
            .len(),
        first_files,
        "no seed changes hands"
    );
}
