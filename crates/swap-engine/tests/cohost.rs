//! MSW-117: co-host commands. A co-host is a named Discord user. Every
//! decision records the actor, and the permission matrix refuses everything
//! else.

use swap_core::{EventState, Role};
use swap_db::{AuditRepo, Db, DeliveryRepo, EventRepo, PackRecord, PackRepo, ParticipantRepo};
use swap_engine::cohost::{
    Actor, CoHostDecision, CoHostError, accept_cohost_invite, execute_decision, invite_cohost,
    revoke_cohost,
};
use swap_engine::{
    EventSettings, JoinRequest, PassthroughPreparer, claim, create_event_with_secret,
    generate_schedule, join_with_seed, lock_roster, open_round, open_seed_round, start_event,
};
use swap_files::BlobStore;

const EVENT: &str = "evt-1";
const SECRET: &str = "0000000000000000000000000000002a";
const T0: i64 = 1_000;
const T1: i64 = 2_000;
const T2: i64 = 2_100;
const T3: i64 = 2_200;
const T4: i64 = 2_300;
const DAY: i64 = 86_400;

struct Fixture {
    db: Db,
    store: BlobStore,
    _directory: tempfile::TempDir,
}

impl Fixture {
    fn new(seeded: usize) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let db = Db::open_in_memory().unwrap();
        create_event_with_secret(
            &db,
            EVENT,
            "Test Swap",
            42,
            &EventSettings::default(),
            Some(SECRET),
            T0,
        )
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

    fn started(&self) {
        lock_roster(&self.db, EVENT, T1).unwrap();
        generate_schedule(&self.db, EVENT, T2).unwrap();
        start_event(&self.db, EVENT, T3).unwrap();
    }

    fn active_cohost(&self, user_id: &str, now: i64) {
        invite_cohost(&self.db, EVENT, user_id, now).unwrap();
        accept_cohost_invite(&self.db, EVENT, user_id, now).unwrap();
    }

    fn audit(&self) -> Vec<swap_db::AuditRecord> {
        AuditRepo::list_for_event(self.db.conn(), EVENT).unwrap()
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

fn offers(effects: &[swap_engine::Effect]) -> Vec<(String, String, String)> {
    effects
        .iter()
        .map(|effect| match effect {
            swap_engine::Effect::Offer {
                user_id,
                assignment_id,
                track_code,
                ..
            } => (user_id.clone(), assignment_id.clone(), track_code.clone()),
            other => panic!("expected an offer, got {other:?}"),
        })
        .collect()
}

#[test]
fn a_cohost_can_open_a_round_and_the_audit_names_the_actor_and_role() {
    let fixture = Fixture::new(2);
    fixture.started();
    fixture.active_cohost("co-1", T4);

    execute_decision(
        &fixture.db,
        EVENT,
        &Actor::CoHost("co-1".to_string()),
        CoHostDecision::OpenRound { round: 0 },
        T4,
    )
    .unwrap();

    let round = fixture
        .audit()
        .into_iter()
        .find(|entry| entry.action == "Round opened")
        .expect("Round opened is audited");
    assert_eq!(round.actor, "Co-host co-1");
    let detail: serde_json::Value = serde_json::from_str(&round.detail_json).unwrap();
    assert_eq!(detail["actorRole"], "co_host");
    assert_eq!(detail["actorUserId"], "co-1");
    // The row alone answers "who opened Round 3": actor, role, and round.
    assert_eq!(detail["round"], 2);
    assert_eq!(round.subject.as_deref(), Some("R2"));
}

#[test]
fn a_cohost_cannot_reveal_or_delete_and_the_refusal_names_the_limit() {
    let fixture = Fixture::new(2);
    fixture.started();
    fixture.active_cohost("co-1", T4);
    let cohost = Actor::CoHost("co-1".to_string());

    let reveal =
        execute_decision(&fixture.db, EVENT, &cohost, CoHostDecision::Reveal, T4).unwrap_err();
    let CoHostError::Refused(reason) = reveal else {
        panic!("expected a named refusal, got {reveal:?}");
    };
    assert!(reason.contains("reveal"), "{reason}");
    assert!(reason.contains("Only the host"), "{reason}");

    let delete =
        execute_decision(&fixture.db, EVENT, &cohost, CoHostDecision::DeleteEvent, T4).unwrap_err();
    let CoHostError::Refused(reason) = delete else {
        panic!("expected a named refusal, got {delete:?}");
    };
    assert!(reason.contains("delete"), "{reason}");
    assert!(reason.contains("Only the host"), "{reason}");

    // Nothing changed: the event is not revealed.
    assert_eq!(
        EventRepo::get(fixture.db.conn(), EVENT)
            .unwrap()
            .unwrap()
            .state,
        EventState::Active
    );
}

#[test]
fn a_revoked_cohost_cannot_run_a_decision_that_was_already_on_screen() {
    let fixture = Fixture::new(2);
    fixture.started();
    fixture.active_cohost("co-1", T4);

    // The decision was prepared while the co-host was active.
    let on_screen = CoHostDecision::OpenRound { round: 0 };
    revoke_cohost(&fixture.db, EVENT, "co-1", T4 + 1).unwrap();

    let error = execute_decision(
        &fixture.db,
        EVENT,
        &Actor::CoHost("co-1".to_string()),
        on_screen,
        T4 + 2,
    )
    .unwrap_err();
    let CoHostError::Refused(reason) = error else {
        panic!("expected a named refusal, got {error:?}");
    };
    assert!(reason.contains("no longer a co-host"), "{reason}");
    assert!(
        !fixture
            .audit()
            .iter()
            .any(|entry| entry.action == "Round opened"),
        "the revoked command must not run"
    );
}

#[test]
fn an_expired_invite_cannot_be_accepted() {
    let fixture = Fixture::new(2);
    invite_cohost(&fixture.db, EVENT, "co-1", T4).unwrap();

    let error = accept_cohost_invite(&fixture.db, EVENT, "co-1", T4 + 7 * DAY + 1).unwrap_err();
    assert!(matches!(error, CoHostError::InviteExpired), "got {error:?}");
    let accepted = execute_decision(
        &fixture.db,
        EVENT,
        &Actor::CoHost("co-1".to_string()),
        CoHostDecision::OpenRound { round: 0 },
        T4 + 7 * DAY + 2,
    )
    .unwrap_err();
    assert!(
        matches!(accepted, CoHostError::NotCoHost),
        "got {accepted:?}"
    );
}

#[test]
fn the_invite_is_one_dm_with_accept_and_decline_and_expires_in_seven_days() {
    let fixture = Fixture::new(2);
    let invite = invite_cohost(&fixture.db, EVENT, "co-1", T4).unwrap();
    assert_eq!(invite.expires_at, T4 + 7 * DAY);

    let pending = DeliveryRepo::pending(fixture.db.conn(), 10).unwrap();
    let row = pending
        .iter()
        .find(|row| row.kind == "cohost_invite")
        .expect("the invite is queued as one DM");
    let delivery = swap_engine::PendingDelivery::decode(&row.payload).unwrap();
    let swap_engine::PendingDelivery::CoHostInvite {
        user_id,
        event_id,
        expires_at,
    } = delivery
    else {
        panic!("expected a cohost invite, got {delivery:?}");
    };
    assert_eq!(user_id, "co-1");
    assert_eq!(event_id, EVENT);
    assert_eq!(expires_at, T4 + 7 * DAY);

    let effects = invite.effects;
    assert_eq!(effects.len(), 1);
    let swap_engine::Effect::CoHostInvite {
        user_id,
        expires_at,
        ..
    } = &effects[0]
    else {
        panic!("expected a cohost invite effect, got {:?}", effects[0]);
    };
    assert_eq!(user_id, "co-1");
    assert_eq!(*expires_at, T4 + 7 * DAY);
    let buttons = swap_engine::invite_buttons(EVENT);
    assert_eq!(buttons.len(), 2);
    assert_eq!(buttons[0].label, "Accept");
    assert_eq!(buttons[1].label, "Decline");
    assert!(buttons[0].custom_id.contains("cohost_ok"));
    assert!(buttons[1].custom_id.contains("cohost_no"));
}

#[test]
fn a_cohost_extend_never_names_the_decider_to_the_participant() {
    let fixture = Fixture::new(2);
    fixture.started();
    let outcome = open_round(&fixture.db, EVENT, 0, T4).unwrap();
    let (holder, assignment_id, _) = offers(&outcome.effects).remove(0);
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &holder,
        T4 + 1,
    )
    .unwrap();
    fixture.active_cohost("co-1", T4 + 2);

    execute_decision(
        &fixture.db,
        EVENT,
        &Actor::CoHost("co-1".to_string()),
        CoHostDecision::ExtendTurn {
            assignment_id: &assignment_id,
            hours: 1,
            reason: "the co-host gave more time",
        },
        T4 + 3,
    )
    .unwrap();

    let pending = DeliveryRepo::pending(fixture.db.conn(), 20).unwrap();
    let dm = pending
        .iter()
        .filter_map(|row| swap_engine::PendingDelivery::decode(&row.payload).ok())
        .find_map(|delivery| match delivery {
            swap_engine::PendingDelivery::Dm { user_id, content }
                if user_id == holder && content.contains("more hour") =>
            {
                Some(content)
            }
            _ => None,
        })
        .expect("the holder gets the extension DM");
    let lower = dm.to_lowercase();
    assert!(!lower.contains("co-1"), "{dm}");
    assert!(!lower.contains("co-host"), "{dm}");
    assert!(!lower.contains("cohost"), "{dm}");
    assert!(
        !lower.contains("host"),
        "the decider must stay unnamed: {dm}"
    );
    assert!(dm.contains("1 more hour"), "{dm}");
}

#[test]
fn the_permission_matrix_refuses_management_and_settings_by_name() {
    let fixture = Fixture::new(2);
    fixture.started();
    fixture.active_cohost("co-1", T4);
    let cohost = Actor::CoHost("co-1".to_string());
    for (decision, word) in [
        (CoHostDecision::ManageCoHost, "invite or revoke"),
        (CoHostDecision::ChangeSettings, "settings"),
        (CoHostDecision::RestoreBackup, "restore"),
    ] {
        let error = execute_decision(&fixture.db, EVENT, &cohost, decision, T4).unwrap_err();
        let CoHostError::Refused(reason) = error else {
            panic!("expected a named refusal, got {error:?}");
        };
        assert!(reason.contains(word), "{reason}");
        assert!(reason.contains("Only the host"), "{reason}");
    }
}

#[test]
fn a_cohost_can_add_a_person_and_the_audit_names_the_actor() {
    let fixture = Fixture::new(2);
    fixture.started();
    fixture.active_cohost("co-1", T4);
    execute_decision(
        &fixture.db,
        EVENT,
        &Actor::CoHost("co-1".to_string()),
        CoHostDecision::AddPerson {
            user_id: "new-1",
            display_name: "New Person",
        },
        T4,
    )
    .unwrap();
    let person = ParticipantRepo::get(fixture.db.conn(), EVENT, "new-1")
        .unwrap()
        .expect("the person is in the roster");
    assert_eq!(person.role, Role::FillIn);
    let entry = fixture
        .audit()
        .into_iter()
        .find(|entry| entry.action == "Participant added")
        .expect("the add is audited");
    assert_eq!(entry.actor, "Co-host co-1");
    let detail: serde_json::Value = serde_json::from_str(&entry.detail_json).unwrap();
    assert_eq!(detail["actorRole"], "co_host");
}

#[test]
fn a_cohost_can_nudge_one_holder_and_the_audit_names_the_actor() {
    let fixture = Fixture::new(2);
    fixture.started();
    let outcome = open_round(&fixture.db, EVENT, 0, T4).unwrap();
    let (holder, assignment_id, _) = offers(&outcome.effects).remove(0);
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &holder,
        T4 + 1,
    )
    .unwrap();
    fixture.active_cohost("co-1", T4 + 2);
    execute_decision(
        &fixture.db,
        EVENT,
        &Actor::CoHost("co-1".to_string()),
        CoHostDecision::Nudge { user_id: &holder },
        T4 + 3,
    )
    .unwrap();
    let entry = fixture
        .audit()
        .into_iter()
        .find(|entry| entry.action == "Nudge sent")
        .expect("the nudge is audited");
    assert_eq!(entry.actor, "Co-host co-1");
    let detail: serde_json::Value = serde_json::from_str(&entry.detail_json).unwrap();
    assert_eq!(detail["actorRole"], "co_host");
}
