//! MSW-266: the co-host decision cards. A co-host gets one DM per decision,
//! with numbered buttons that call the audited executor. The card closes when
//! the decision closes, and a revoked co-host cannot use a stale card.

use std::sync::{Arc, Mutex};

use swap_core::AssignmentStatus;
use swap_db::{
    AuditRepo, CoHostCardRepo, Db, DeliveryRepo, EventRepo, HostDecisionRecord, HostDecisionRepo,
    PackRecord, PackRepo,
};
use swap_discord::{
    CustomId, DiscordUserId, FakeAttachmentFetcher, FakeDiscord, InboundEvent, InteractionRef,
};
use swap_engine::claim;
use swap_engine::cohost::{accept_cohost_invite, invite_cohost, revoke_cohost};
use swap_engine::cohost_card::{CardDecision, PressAnswer, open_cards, press, summary};
use swap_engine::{
    DeliveryWorker, EventSettings, FixedClock, InboundService, JoinRequest, PassthroughPreparer,
    create_event_with_secret, dispatch_pending, generate_schedule, join_with_seed, lock_roster,
    open_round, start_event,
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
        swap_engine::open_seed_round(&db, EVENT, T0 + 1_000_000, None, T0).unwrap();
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

    fn cohost(&self, user_id: &str, now: i64) {
        invite_cohost(&self.db, EVENT, user_id, now).unwrap();
        accept_cohost_invite(&self.db, EVENT, user_id, now).unwrap();
    }

    /// Open Round 1 and claim the first offer. Returns the assignment id, the
    /// track code, and the holder.
    fn claimed_turn(&self) -> (String, String, String) {
        let outcome = open_round(&self.db, EVENT, 0, T4).unwrap();
        let swap_engine::Effect::Offer {
            user_id,
            assignment_id,
            track_code,
            ..
        } = &outcome.effects[0]
        else {
            panic!("expected an offer");
        };
        claim(&self.db, &self.store, EVENT, assignment_id, user_id, T4 + 1).unwrap();
        (assignment_id.clone(), track_code.clone(), user_id.clone())
    }

    fn extension_decision(&self, assignment_id: &str, now: i64) -> (String, CardDecision) {
        let id = format!("{assignment_id}:extension:{now}");
        // A test decision may point at no real assignment; the foreign key
        // still needs a row when one exists.
        let row_assignment = swap_db::AssignmentRepo::get(self.db.conn(), assignment_id)
            .unwrap()
            .map(|assignment| assignment.id);
        HostDecisionRepo::insert(
            self.db.conn(),
            &HostDecisionRecord {
                id: id.clone(),
                event_id: EVENT.to_string(),
                assignment_id: row_assignment.clone(),
                kind: "extension".to_string(),
                status: "open".to_string(),
                requested_hours: Some(6),
                created_at: now,
                decided_at: None,
                reason: None,
            },
        )
        .unwrap();
        let track_code = row_assignment
            .and_then(|_| {
                swap_db::AssignmentRepo::get(self.db.conn(), assignment_id)
                    .unwrap()
                    .map(|assignment| assignment.track_code)
            })
            .unwrap_or_else(|| "SAAAA".to_string());
        (
            id.clone(),
            CardDecision::Extension {
                decision_id: id,
                assignment_id: assignment_id.to_string(),
                track_code,
                hours: 6,
            },
        )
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

fn card_id(fixture: &Fixture, decision_id: &str, user_id: &str) -> String {
    CoHostCardRepo::get(fixture.db.conn(), EVENT, decision_id, user_id)
        .unwrap()
        .expect("a card row")
        .card_id
}

// MSW-281: the host deadline card in the private alert thread.
fn host_thread(fixture: &Fixture) {
    swap_db::MetaRepo::set(fixture.db.conn(), "host_alert_thread:alerts", "host-thread").unwrap();
}

/// Claim the first turn and pass its deadline, so the host card has a target.
fn overdue_turn(fixture: &Fixture) -> (String, i64) {
    let (assignment_id, _, _) = fixture.claimed_turn();
    let due_at = swap_db::AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    swap_engine::tick_deadlines(&fixture.db, due_at + 1).unwrap();
    (assignment_id, due_at)
}

#[test]
fn a_host_card_press_outside_the_alert_thread_changes_nothing() {
    let fixture = Fixture::new(2);
    fixture.started();
    let (assignment_id, due_at) = overdue_turn(&fixture);
    host_thread(&fixture);
    let token = format!("{assignment_id}-1");
    for (alert, channel) in [
        (Some("alerts"), Some("somewhere-else")),
        (Some("alerts"), None),
        (None, Some("host-thread")),
    ] {
        assert!(
            swap_engine::delivery::press_host_card(
                &fixture.db,
                EVENT,
                alert,
                channel,
                &token,
                T4 + 10
            )
            .is_err(),
            "{alert:?} {channel:?}"
        );
    }
    assert_eq!(
        swap_db::AssignmentRepo::get(fixture.db.conn(), &assignment_id)
            .unwrap()
            .unwrap()
            .due_at,
        Some(due_at)
    );
}

#[test]
fn a_host_card_press_in_the_alert_thread_extends_the_turn() {
    let fixture = Fixture::new(2);
    fixture.started();
    let (assignment_id, due_at) = overdue_turn(&fixture);
    host_thread(&fixture);
    let answer = swap_engine::delivery::press_host_card(
        &fixture.db,
        EVENT,
        Some("alerts"),
        Some("host-thread"),
        &format!("{assignment_id}-1"),
        T4 + 10,
    )
    .unwrap();
    assert_eq!(answer, "Done. The deadline moved.");
    let after = swap_db::AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    assert!(after > due_at, "{after} must be after {due_at}");
}

#[test]
fn a_host_card_reassign_waits_for_a_new_editor() {
    let fixture = Fixture::new(2);
    fixture.started();
    let (assignment_id, _) = overdue_turn(&fixture);
    host_thread(&fixture);
    let answer = swap_engine::delivery::press_host_card(
        &fixture.db,
        EVENT,
        Some("alerts"),
        Some("host-thread"),
        &format!("{assignment_id}-4"),
        T4 + 10,
    )
    .unwrap();
    assert_eq!(answer, "Done. The track waits for a new editor.");
    let assignment = swap_db::AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(assignment.status, AssignmentStatus::SkippedAfterClaim);
    assert!(
        HostDecisionRepo::open_for_assignment(fixture.db.conn(), &assignment_id, "fill_in")
            .unwrap()
            .is_some(),
        "the host picks the new editor in the app"
    );
}

#[tokio::test]
async fn a_card_is_sent_once_per_decision_per_cohost() {
    let fixture = Fixture::new(2);
    fixture.started();
    fixture.cohost("co-1", T4);
    fixture.cohost("co-2", T4);
    let (decision_id, card) = fixture.extension_decision("assignment-1", T4);

    let sent = open_cards(fixture.db.conn(), EVENT, &decision_id, &card, T4).unwrap();
    assert_eq!(sent, 2, "one card per active co-host");
    // A second open of the same decision changes nothing.
    let again = open_cards(fixture.db.conn(), EVENT, &decision_id, &card, T4).unwrap();
    assert_eq!(again, 0);

    let rows = DeliveryRepo::pending_of_kind(fixture.db.conn(), "cohost_card", 10).unwrap();
    assert_eq!(rows.len(), 2, "one queued DM per co-host, no duplicate");
    for user_id in ["co-1", "co-2"] {
        let row = CoHostCardRepo::get(fixture.db.conn(), EVENT, &decision_id, user_id)
            .unwrap()
            .expect("a card row");
        assert_eq!(row.status, "open");
        assert!(row.card_id.len() <= 16, "the custom id stays short");
    }

    // The worker sends one DM to each co-host and nothing twice.
    let discord = FakeDiscord::new();
    dispatch_pending(&fixture.db, &fixture.store, &discord, T4 + 1, 20)
        .await
        .unwrap();
    let cards = |discord: &FakeDiscord| -> Vec<swap_discord::SentDm> {
        discord
            .sent_dms()
            .into_iter()
            .filter(|sent| sent.message.content.contains("Co-host decision"))
            .collect()
    };
    let sent = cards(&discord);
    assert_eq!(sent.len(), 2, "one card to each co-host");
    let recipients: Vec<String> = sent.iter().map(|sent| sent.user_id.0.clone()).collect();
    assert!(recipients.contains(&"co-1".to_string()), "{recipients:?}");
    assert!(recipients.contains(&"co-2".to_string()), "{recipients:?}");
    for sent in &sent {
        assert_eq!(sent.message.buttons.len(), 2, "Approve and Refuse");
        assert!(sent.message.content.contains("1. Approve"), "{sent:?}");
    }
    dispatch_pending(&fixture.db, &fixture.store, &discord, T4 + 2, 20)
        .await
        .unwrap();
    assert_eq!(cards(&discord).len(), 2, "no second card");
}

#[test]
fn a_cohost_button_executes_and_is_audited_as_a_cohost() {
    let fixture = Fixture::new(2);
    fixture.started();
    fixture.cohost("co-1", T4);
    let (assignment_id, track_code, holder) = fixture.claimed_turn();
    let (decision_id, card) = fixture.extension_decision(&assignment_id, T4 + 2);
    open_cards(fixture.db.conn(), EVENT, &decision_id, &card, T4 + 2).unwrap();
    let token = format!("{}-1", card_id(&fixture, &decision_id, "co-1"));

    let answer = press(&fixture.db, EVENT, "co-1", &token, T4 + 3).unwrap();
    assert!(matches!(answer, PressAnswer::Done { .. }), "{answer:?}");
    assert_eq!(
        answer.content(),
        "Done. The deadline moved.",
        "one line for the interaction"
    );

    let decision = HostDecisionRepo::get(fixture.db.conn(), &decision_id)
        .unwrap()
        .unwrap();
    assert_eq!(decision.status, "approved");
    let entry = fixture
        .audit()
        .into_iter()
        .find(|entry| entry.action == "Extension approved")
        .expect("the decision is audited");
    assert_eq!(entry.actor, "Co-host co-1");
    let detail: serde_json::Value = serde_json::from_str(&entry.detail_json).unwrap();
    assert_eq!(detail["actorRole"], "co_host");
    // The participant gets their own DM, and it never names the decider.
    let dm = DeliveryRepo::pending(fixture.db.conn(), 20)
        .unwrap()
        .into_iter()
        .filter_map(|row| swap_engine::PendingDelivery::decode(&row.payload).ok())
        .find_map(|delivery| match delivery {
            swap_engine::PendingDelivery::Dm {
                user_id, content, ..
            } if user_id == holder && content.contains("more hours") => Some(content),
            _ => None,
        })
        .expect("the holder gets the extension DM");
    assert!(!dm.to_lowercase().contains("co-host"), "{dm}");
    assert!(!dm.contains("co-1"), "{dm}");
    assert!(!dm.contains(&track_code), "{dm}");
    assert!(dm.contains("your Round"), "{dm}");
    // The card is spent.
    let row = CoHostCardRepo::get(fixture.db.conn(), EVENT, &decision_id, "co-1")
        .unwrap()
        .unwrap();
    assert_eq!(row.status, "decided");
    // A second press on the same card changes nothing.
    let again = press(&fixture.db, EVENT, "co-1", &token, T4 + 4).unwrap();
    assert!(matches!(again, PressAnswer::Closed(_)), "{again:?}");
}

#[tokio::test]
async fn a_revoked_cohost_press_is_refused_and_the_card_is_edited() {
    let fixture = Fixture::new(2);
    fixture.started();
    fixture.cohost("co-1", T4);
    let (decision_id, card) = fixture.extension_decision("assignment-1", T4);
    open_cards(fixture.db.conn(), EVENT, &decision_id, &card, T4).unwrap();
    let token = format!("{}-1", card_id(&fixture, &decision_id, "co-1"));
    revoke_cohost(&fixture.db, EVENT, "co-1", T4 + 1).unwrap();

    let discord = Arc::new(FakeDiscord::new());
    let db = Arc::new(Mutex::new(fixture.db));
    let shared = db.clone();
    let service = InboundService::new(
        db,
        fixture.store,
        Arc::new(PassthroughPreparer),
        discord.clone(),
        Arc::new(FakeAttachmentFetcher::new()),
        Arc::new(FixedClock(T4 + 2)),
    );
    service
        .process(InboundEvent::Button {
            interaction: InteractionRef::new("i-1", "token"),
            user_id: DiscordUserId::new("co-1"),
            guild_id: None,
            custom_id: CustomId::parse(&format!("swap:{EVENT}:cohost_go:{token}")).unwrap(),
        })
        .await
        .unwrap();
    drop(service);

    let updates = discord.updates();
    assert_eq!(updates.len(), 1, "the card is edited in place");
    let text = &updates[0].message.content;
    assert!(text.contains("no longer a co-host"), "{text}");
    assert!(
        updates[0].message.buttons.is_empty(),
        "the card loses its buttons"
    );
    let db = shared.lock().unwrap();
    assert!(
        !AuditRepo::list_for_event(db.conn(), EVENT)
            .unwrap()
            .iter()
            .any(|entry| entry.action == "Extension approved"),
        "the revoked press must not execute"
    );
    let row = CoHostCardRepo::get(db.conn(), EVENT, &decision_id, "co-1")
        .unwrap()
        .unwrap();
    assert_eq!(row.status, "refused");
}

#[tokio::test]
async fn a_host_decision_closes_the_card() {
    let fixture = Fixture::new(2);
    fixture.started();
    fixture.cohost("co-1", T4);
    let (decision_id, card) = fixture.extension_decision("assignment-1", T4);
    open_cards(fixture.db.conn(), EVENT, &decision_id, &card, T4).unwrap();
    let token = format!("{}-1", card_id(&fixture, &decision_id, "co-1"));
    HostDecisionRepo::close(
        fixture.db.conn(),
        &decision_id,
        "approved",
        T4 + 1,
        "the host approved it",
    )
    .unwrap();

    let answer = press(&fixture.db, EVENT, "co-1", &token, T4 + 2).unwrap();
    let PressAnswer::Closed(text) = answer else {
        panic!("an already decided card answers closed, got {answer:?}");
    };
    assert!(text.contains("already"), "{text}");
    let row = CoHostCardRepo::get(fixture.db.conn(), EVENT, &decision_id, "co-1")
        .unwrap()
        .unwrap();
    assert_eq!(row.status, "closed");
    // A queued card that has not been sent yet is dropped, not sent.
    let discord = FakeDiscord::new();
    dispatch_pending(&fixture.db, &fixture.store, &discord, T4 + 3, 10)
        .await
        .unwrap();
    assert!(
        !discord
            .sent_dms()
            .iter()
            .any(|sent| sent.message.content.contains("Co-host decision")),
        "no live card for a closed decision"
    );
}

#[test]
fn the_summary_lists_only_open_decisions() {
    let fixture = Fixture::new(2);
    fixture.started();
    fixture.cohost("co-1", T4);
    let (open_id, open_card) = fixture.extension_decision("assignment-1", T4);
    open_cards(fixture.db.conn(), EVENT, &open_id, &open_card, T4).unwrap();
    let (closed_id, closed_card) = fixture.extension_decision("assignment-2", T4);
    open_cards(fixture.db.conn(), EVENT, &closed_id, &closed_card, T4).unwrap();
    HostDecisionRepo::close(
        fixture.db.conn(),
        &closed_id,
        "approved",
        T4 + 1,
        "the host approved it",
    )
    .unwrap();

    let needs = summary(&fixture.db, EVENT, "co-1", T4 + 2)
        .unwrap()
        .unwrap();
    assert_eq!(
        needs.content.matches("A person asked for").count(),
        1,
        "the closed decision is gone: {}",
        needs.content
    );
    assert_eq!(needs.buttons.len(), 2, "the open card's two options");
    // A participant who is not a co-host gets no summary.
    assert!(
        summary(&fixture.db, EVENT, "user-00", T4 + 2)
            .unwrap()
            .is_none()
    );
    // The closed card is closed in the record too, so it never reappears.
    let row = CoHostCardRepo::get(fixture.db.conn(), EVENT, &closed_id, "co-1")
        .unwrap()
        .unwrap();
    assert_eq!(row.status, "closed");
}

#[test]
fn an_extension_request_opens_one_card_for_each_cohost() {
    let fixture = Fixture::new(2);
    fixture.started();
    fixture.cohost("co-1", T4);
    let (_assignment_id, _track_code, holder) = fixture.claimed_turn();
    // 12 hours skips the automatic first extension, so the host decides.
    swap_engine::request_extension(&fixture.db, EVENT, &holder, 12, T4 + 2, false).unwrap();

    let rows = DeliveryRepo::pending_of_kind(fixture.db.conn(), "cohost_card", 20).unwrap();
    let decoded: Vec<swap_engine::PendingDelivery> = rows
        .iter()
        .filter_map(|row| swap_engine::PendingDelivery::decode(&row.payload).ok())
        .collect();
    assert!(
        decoded.iter().any(|delivery| matches!(
            delivery,
            swap_engine::PendingDelivery::CoHostCard { user_id, .. } if user_id == "co-1"
        )),
        "the co-host gets a card for the request: {decoded:?}"
    );
    let card = CoHostCardRepo::list_open_for(fixture.db.conn(), EVENT, "co-1").unwrap();
    let extension = card
        .iter()
        .find(|card| card.kind == "extension")
        .expect("one extension card");
    let decision: CardDecision = serde_json::from_str(&extension.payload_json).unwrap();
    assert!(
        decision.text().contains("A person asked for"),
        "{}",
        decision.text()
    );
    assert!(
        decision.text().contains("asked for 12 more hours"),
        "{}",
        decision.text()
    );
    // The round start also reached the co-host.
    assert!(card.iter().any(|card| card.kind == "round_open"));
}

#[tokio::test]
async fn a_cohost_can_ask_for_the_list_and_gets_one_dm() {
    let fixture = Fixture::new(2);
    fixture.started();
    fixture.cohost("co-1", T4);
    let (decision_id, card) = fixture.extension_decision("assignment-1", T4);
    open_cards(fixture.db.conn(), EVENT, &decision_id, &card, T4).unwrap();

    let discord = Arc::new(FakeDiscord::new());
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db,
        fixture.store,
        Arc::new(PassthroughPreparer),
        discord.clone(),
        Arc::new(FakeAttachmentFetcher::new()),
        Arc::new(FixedClock(T4 + 2)),
    );
    let needs = || InboundEvent::SlashCommand {
        interaction: InteractionRef::new("i-needs", "token"),
        user_id: DiscordUserId::new("co-1"),
        guild_id: None,
        author_name: None,
        command: swap_discord::SlashCommand::Needs,
        options: Default::default(),
    };
    service.process(needs()).await.unwrap();
    service.process(needs()).await.unwrap();
    service.process(needs()).await.unwrap();

    let summaries: Vec<_> = discord
        .sent_dms()
        .into_iter()
        .filter(|sent| sent.message.content.contains("co-host decisions"))
        .collect();
    assert_eq!(summaries.len(), 1, "one DM; later asks edit it");
    assert_eq!(summaries[0].user_id.0, "co-1");
    assert_eq!(summaries[0].message.buttons.len(), 2);
    assert_eq!(discord.edits().len(), 2, "each later ask edits the DM");
}

#[tokio::test]
async fn a_closed_dm_sends_the_card_to_the_cohost_thread() {
    let fixture = Fixture::new(2);
    fixture.started();
    fixture.cohost("co-1", T4);
    let (decision_id, card) = fixture.extension_decision("assignment-1", T4);
    // Drop the join DMs that the fixture queued; this test counts one card.
    for row in DeliveryRepo::pending(fixture.db.conn(), 1_000).unwrap() {
        DeliveryRepo::cancel(fixture.db.conn(), &row.id, T4, "test setup").unwrap();
    }
    assert_eq!(
        open_cards(fixture.db.conn(), EVENT, &decision_id, &card, T4).unwrap(),
        1
    );

    let discord = FakeDiscord::new();
    discord.close_dms(DiscordUserId::new("co-1"));
    let db = Arc::new(Mutex::new(fixture.db));
    let worker = DeliveryWorker::new(db, fixture.store).with_fallback_channel("fallback");
    let report = worker.drain(&discord, T4 + 1, 10).await.unwrap();

    assert_eq!(report.sent, 1);
    assert_eq!(discord.created_threads().len(), 1);
    assert!(
        discord
            .channel_messages()
            .iter()
            .any(|message| message.message.content.contains("Co-host decision")),
        "the card reaches the private thread"
    );
}

#[test]
fn a_late_seed_card_is_open_until_it_is_decided() {
    let fixture = Fixture::new(2);
    fixture.started();
    fixture.cohost("co-1", T4);
    let card = CardDecision::LateSeed {
        late_seed_id: "l1".to_string(),
        track_code: "SAAAA".to_string(),
    };
    assert!(card.text().contains("Co-host decision"), "{}", card.text());
    assert!(card.text().contains("Take the seed"), "{}", card.text());
    // No late seed row exists, so the decision is not open.
    assert!(!card.is_open(fixture.db.conn(), EVENT).unwrap());
    let _ = EventRepo::get(fixture.db.conn(), EVENT).unwrap().unwrap();
}
