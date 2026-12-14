//! Inbound recovery: reconnect backfill, message-time lateness, terminal late
//! files, the startup order, and the outage deadline shift.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use swap_core::AssignmentStatus;
use swap_db::{
    AssignmentRepo, AuditRepo, Db, DmCursorRepo, FileRepo, HostDecisionRepo, OutageHoldRepo,
    PackRecord, PackRepo,
};
use swap_discord::{
    BackoffPolicy, DiscordChannelId, DiscordUserId, DmAttachment, FakeAttachmentFetcher,
    FakeDiscord, GatewayConnector, GatewayError, GatewaySession, InboundDm, InboundEvent,
    MessageId, Supervisor,
};
use swap_engine::{
    Effect, EventSettings, FixedClock, InboundService, JoinRequest, PassthroughPreparer, claim,
    create_event_with_secret, extend_after_outage, generate_schedule, join_with_seed, lock_roster,
    open_round, open_seed_round, record_online, send_outage_note, start_event,
};
use swap_files::BlobStore;

const EVENT: &str = "evt-1";
const T0: i64 = 1_000;
const DEADLINE: i64 = 1_700_000_000;
const DISCORD_EPOCH_MS: i64 = 1_420_070_400_000;

fn snowflake(seconds: i64) -> String {
    ((((seconds * 1000) - DISCORD_EPOCH_MS) as u64) << 22).to_string()
}

fn seed_bytes(tag: u8) -> Vec<u8> {
    let mut bytes = b"IMPM".to_vec();
    bytes.push(tag);
    bytes.resize(64, tag);
    bytes
}

struct Setup {
    db: Db,
    store: BlobStore,
    offers: Vec<(String, String, String)>,
    _directory: tempfile::TempDir,
}

/// A started classic event with three participants and open Round 2 offers.
fn started_event() -> Setup {
    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    create_event_with_secret(
        &db,
        EVENT,
        "Test Swap",
        42,
        &EventSettings::default(),
        Some("0000000000000000000000000000002a"),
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
    for index in 0..3 {
        let bytes = seed_bytes(index as u8);
        join_with_seed(
            &db,
            &store,
            &PassthroughPreparer,
            &JoinRequest {
                event_id: EVENT,
                user_id: &format!("user-{index:02}"),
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
    lock_roster(&db, EVENT, 2_000).unwrap();
    generate_schedule(&db, EVENT, 2_100).unwrap();
    start_event(&db, EVENT, 2_200).unwrap();
    let offers = open_round(&db, EVENT, 0, 2_300)
        .unwrap()
        .effects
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
        .collect();
    Setup {
        db,
        store,
        offers,
        _directory: directory,
    }
}

/// Claim the first offer and put its edit deadline at `DEADLINE`.
fn claimed_with_deadline(setup: &Setup) -> (String, String) {
    let (user_id, assignment_id, track_code) = setup.offers[0].clone();
    claim(
        &setup.db,
        &setup.store,
        EVENT,
        &assignment_id,
        &user_id,
        2_300,
    )
    .unwrap();
    setup
        .db
        .conn()
        .execute(
            "UPDATE assignments SET claimed_at = ?1, due_at = ?2 WHERE id = ?3",
            (DEADLINE - 3_600, DEADLINE, &assignment_id),
        )
        .unwrap();
    DmCursorRepo::upsert(setup.db.conn(), &user_id, "dm-1", None, 2_300).unwrap();
    (user_id, track_code)
}

fn push_file(discord: &FakeDiscord, fetcher: &FakeAttachmentFetcher, user_id: &str, id: &str) {
    push_file_with(discord, fetcher, user_id, id, 90);
}

fn push_file_with(
    discord: &FakeDiscord,
    fetcher: &FakeAttachmentFetcher,
    user_id: &str,
    id: &str,
    tag: u8,
) {
    let url = format!("https://cdn.discordapp.com/attachments/1/2/{id}.it");
    fetcher.add(&url, &seed_bytes(tag));
    discord.push_inbound(
        DiscordUserId::new(user_id),
        InboundDm {
            author_id: None,
            message_id: MessageId::new(id),
            content: String::new(),
            attachments: vec![DmAttachment {
                id: format!("a-{id}"),
                filename: "edit.it".to_string(),
                size: seed_bytes(tag).len() as u64,
                url,
            }],
        },
    );
}

fn service(
    db: Arc<Mutex<Db>>,
    store: BlobStore,
    discord: Arc<FakeDiscord>,
    fetcher: Arc<FakeAttachmentFetcher>,
    now: i64,
) -> InboundService {
    InboundService::new(
        db,
        store,
        Arc::new(PassthroughPreparer),
        discord,
        fetcher,
        Arc::new(FixedClock(now)),
    )
    .with_alert_channel(Some("alerts".to_string()))
}

fn versions(db: &Arc<Mutex<Db>>, track_code: &str) -> usize {
    FileRepo::list_for_track(db.lock().unwrap().conn(), EVENT, track_code)
        .unwrap()
        .len()
}

fn dms_containing(discord: &FakeDiscord, user_id: &str, text: &str) -> usize {
    discord
        .sent_dms()
        .iter()
        .filter(|sent| sent.user_id.0 == user_id && sent.message.content.contains(text))
        .count()
}

fn audit_count(db: &Arc<Mutex<Db>>, action: &str) -> usize {
    AuditRepo::list_for_event(db.lock().unwrap().conn(), EVENT)
        .unwrap()
        .iter()
        .filter(|entry| entry.action == action)
        .count()
}

// scenario: A file sent before the deadline counts as on time
#[tokio::test]
async fn an_on_time_file_processed_after_the_deadline_is_accepted() {
    let setup = started_event();
    let (user_id, track_code) = claimed_with_deadline(&setup);
    let discord = Arc::new(FakeDiscord::new());
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    push_file(&discord, &fetcher, &user_id, &snowflake(DEADLINE - 60));
    let store = setup.store.clone();
    let db = Arc::new(Mutex::new(setup.db));
    let service = service(db.clone(), store, discord, fetcher, DEADLINE + 600);

    let report = service.backfill().await.unwrap();
    service.tick_deadlines().unwrap();

    assert_eq!(report.failed, 0);
    assert_eq!(versions(&db, &track_code), 2);
    assert_eq!(open_decisions(&db, "overdue"), 0);
}
// scenario: A late file before the deadline check counts
#[tokio::test]
async fn a_late_file_before_the_deadline_check_is_stored() {
    let setup = started_event();
    let (user_id, track_code) = claimed_with_deadline(&setup);
    let discord = Arc::new(FakeDiscord::new());
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    push_file(&discord, &fetcher, &user_id, &snowflake(DEADLINE + 60));
    let store = setup.store.clone();
    let db = Arc::new(Mutex::new(setup.db));
    let service = service(db.clone(), store, discord.clone(), fetcher, DEADLINE + 120);

    let report = service.backfill().await.unwrap();

    assert_eq!(report.failed, 0);
    assert_eq!(versions(&db, &track_code), 2);
}

// scenario: A replacement file after the deadline is refused one time
#[tokio::test]
async fn a_late_file_is_terminal_and_notified_once() {
    let setup = started_event();
    let (user_id, track_code) = claimed_with_deadline(&setup);
    let discord = Arc::new(FakeDiscord::new());
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    push_file(&discord, &fetcher, &user_id, &snowflake(DEADLINE - 60));
    push_file_with(&discord, &fetcher, &user_id, &snowflake(DEADLINE + 660), 91);
    let store = setup.store.clone();
    let db = Arc::new(Mutex::new(setup.db));
    let service = service(
        db.clone(),
        store,
        discord.clone(),
        fetcher,
        DEADLINE + 1_200,
    );

    service.mark_backfill_pending();
    let mut failed = Vec::new();
    for _ in 0..3 {
        failed.push(service.retry_backfill().await.unwrap().failed);
    }
    service.drain_pending().await.unwrap();

    assert_eq!(failed, vec![0, 0, 0]);
    assert_eq!(
        versions(&db, &track_code),
        2,
        "only the on-time file is stored"
    );
    assert_eq!(dms_containing(&discord, &user_id, "not stored"), 1);
}

/// A deadline is soft: an overdue track with an open host decision, or one
/// where the host chose to keep waiting, still accepts a late file.
async fn late_file_after_overdue(keep_waiting: bool) {
    let setup = started_event();
    let (user_id, track_code) = claimed_with_deadline(&setup);
    let assignment_id = setup.offers[0].1.clone();
    swap_engine::tick_deadlines(&setup.db, DEADLINE + 10).unwrap();
    assert_eq!(
        AssignmentRepo::get(setup.db.conn(), &assignment_id)
            .unwrap()
            .unwrap()
            .status,
        AssignmentStatus::Overdue
    );
    if keep_waiting {
        swap_engine::decide_deadline(
            &setup.db,
            &assignment_id,
            "wait",
            0,
            "Host decision",
            DEADLINE + 20,
        )
        .unwrap();
    }
    let discord = Arc::new(FakeDiscord::new());
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    push_file(&discord, &fetcher, &user_id, &snowflake(DEADLINE + 60));
    let store = setup.store.clone();
    let db = Arc::new(Mutex::new(setup.db));
    let service = service(db.clone(), store, discord.clone(), fetcher, DEADLINE + 600);

    service.backfill().await.unwrap();

    assert_eq!(versions(&db, &track_code), 2);
    assert_eq!(dms_containing(&discord, &user_id, "not stored"), 0);
}

// scenario: A late file counts while the host decides
#[tokio::test]
async fn a_late_file_is_accepted_while_the_overdue_decision_is_open() {
    late_file_after_overdue(false).await;
}

// scenario: A late file counts while the host decides
#[tokio::test]
async fn a_late_file_is_accepted_after_the_host_keeps_waiting() {
    late_file_after_overdue(true).await;
}

// scenario: A message outside an active event gets one answer
#[tokio::test]
async fn a_no_event_message_is_processed_once() {
    let setup = started_event();
    let outsider = "user-99";
    DmCursorRepo::upsert(setup.db.conn(), outsider, "dm-9", None, 2_300).unwrap();
    let discord = Arc::new(FakeDiscord::new());
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    push_file(&discord, &fetcher, outsider, "m-out");
    let store = setup.store.clone();
    let db = Arc::new(Mutex::new(setup.db));
    let service = service(db, store, discord.clone(), fetcher, 2_400);

    service
        .process(InboundEvent::DmAttachment {
            user_id: DiscordUserId::new(outsider),
            channel_id: DiscordChannelId::new("dm-9"),
            message_id: MessageId::new("m-out"),
            author_name: None,
            author_handle: None,
            attachment: DmAttachment {
                id: "a-m-out".to_string(),
                filename: "edit.it".to_string(),
                size: seed_bytes(90).len() as u64,
                url: "https://cdn.discordapp.com/attachments/1/2/m-out.it".to_string(),
            },
        })
        .await
        .unwrap();
    service.backfill().await.unwrap();
    service.drain_pending().await.unwrap();

    assert_eq!(
        dms_containing(&discord, outsider, "no active swap event"),
        1
    );
}

// scenario: A file sent on time during an outage opens no deadline decision
#[tokio::test]
async fn startup_backfill_runs_before_the_deadline_check() {
    let setup = started_event();
    let (user_id, track_code) = claimed_with_deadline(&setup);
    record_online(&setup.db, DEADLINE - 300).unwrap();
    let discord = Arc::new(FakeDiscord::new());
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    push_file(&discord, &fetcher, &user_id, &snowflake(DEADLINE - 60));
    let store = setup.store.clone();
    let db = Arc::new(Mutex::new(setup.db));
    let service = service(db.clone(), store, discord, fetcher, DEADLINE + 600);

    service.mark_backfill_pending();
    service.startup_recovery().await;

    assert_eq!(versions(&db, &track_code), 2);
    assert_eq!(audit_count(&db, "Deadline passed"), 0);
    assert_eq!(open_decisions(&db, "overdue"), 0);
}

// scenario: The host can move the open deadlines after an outage
#[tokio::test]
async fn an_outage_holds_deadlines_until_the_host_extends_them() {
    let setup = started_event();
    // The offers left the bot before the outage, so they are held.
    setup
        .db
        .conn()
        .execute("DELETE FROM deliveries WHERE kind = 'offer'", [])
        .unwrap();
    let (claimer, assignment_id, _) = setup.offers[0].clone();
    claim(
        &setup.db,
        &setup.store,
        EVENT,
        &assignment_id,
        &claimer,
        2_300,
    )
    .unwrap();
    let due = AssignmentRepo::get(setup.db.conn(), &assignment_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    let offline_from = due - 100;
    let back_at = due + 500;
    record_online(&setup.db, offline_from).unwrap();
    let discord = Arc::new(FakeDiscord::new());
    let store = setup.store.clone();
    let db = Arc::new(Mutex::new(setup.db));
    let service = service(
        db.clone(),
        store,
        discord.clone(),
        Arc::new(FakeAttachmentFetcher::new()),
        back_at,
    );

    service.startup_recovery().await;
    service.startup_recovery().await;
    service.tick_deadlines().unwrap();
    service.drain_pending().await.unwrap();

    // Held: no expiry, no overdue mark, no participant DM, no deadline change.
    for (user_id, assignment_id, _) in &setup.offers {
        let assignment = AssignmentRepo::get(db.lock().unwrap().conn(), assignment_id)
            .unwrap()
            .unwrap();
        assert_eq!(assignment.due_at, Some(due));
        let expected = if user_id == &claimer {
            AssignmentStatus::Claimed
        } else {
            AssignmentStatus::Offered
        };
        assert_eq!(assignment.status, expected);
        assert_eq!(dms_containing(&discord, user_id, "offline"), 0);
    }
    assert_eq!(audit_count(&db, "Offer expired"), 0);
    assert_eq!(audit_count(&db, "Deadline passed"), 0);
    let alerts = discord
        .channel_messages()
        .into_iter()
        .filter(|sent| sent.message.content.contains("offline"))
        .collect::<Vec<_>>();
    assert_eq!(alerts.len(), 1);
    let alert = &alerts[0].message.content;
    assert!(alert.contains("10 minutes"), "{alert}");
    assert!(alert.contains("/swap join"), "{alert}");
    // D-113: the host alert names each held track by its seed owner.
    for (_, _, track_code) in &setup.offers {
        assert!(!alert.contains(track_code), "{alert}");
    }
    assert!(alert.contains("'s track"), "{alert}");
    let card = HostDecisionRepo::list_open(db.lock().unwrap().conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|decision| decision.kind == "outage")
        .expect("one welcome-back card");
    // The outage window lives in its own columns, not in the free-text reason.
    assert_eq!(card.reason, None);
    let hold = OutageHoldRepo::get(db.lock().unwrap().conn(), &card.id)
        .unwrap()
        .expect("the outage window is stored");
    assert_eq!(
        (hold.offline_from, hold.offline_to),
        (offline_from, back_at)
    );

    extend_after_outage(&db.lock().unwrap(), &card.id, back_at + 5).unwrap();
    service.drain_pending().await.unwrap();

    let moved = due + (back_at - offline_from);
    for (user_id, assignment_id, track_code) in &setup.offers {
        let assignment = AssignmentRepo::get(db.lock().unwrap().conn(), assignment_id)
            .unwrap()
            .unwrap();
        assert_eq!(assignment.due_at, Some(moved));
        if user_id != &claimer {
            assert_eq!(assignment.claim_deadline_at, Some(moved));
        }
        let messages = discord
            .sent_dms()
            .iter()
            .filter(|sent| sent.user_id.0 == *user_id && sent.message.content.contains("offline"))
            .map(|sent| sent.message.content.clone())
            .collect::<Vec<_>>();
        assert_eq!(messages.len(), 1, "one outage DM for {user_id}");
        assert!(!messages[0].contains(track_code.as_str()));
        assert!(messages[0].contains(&format!("<t:{moved}:f>")));
        assert!(swap_e2e_free_copy(&messages[0]));
    }
    assert_eq!(audit_count(&db, "Deadlines extended after an outage"), 1);
    assert_eq!(open_decisions(&db, "outage"), 0);
    assert!(extend_after_outage(&db.lock().unwrap(), &card.id, back_at + 6).is_err());
}

// scenario: The outage note about /swap join is only for an open joining step
#[tokio::test]
async fn the_host_posts_one_rejoin_note_for_an_outage() {
    let setup = started_event();
    let (claimer, assignment_id, _) = setup.offers[0].clone();
    claim(
        &setup.db,
        &setup.store,
        EVENT,
        &assignment_id,
        &claimer,
        2_300,
    )
    .unwrap();
    let due = AssignmentRepo::get(setup.db.conn(), &assignment_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    let offline_from = due - 100;
    let back_at = due + 500;
    record_online(&setup.db, offline_from).unwrap();
    let discord = Arc::new(FakeDiscord::new());
    let store = setup.store.clone();
    let db = Arc::new(Mutex::new(setup.db));
    let service = service(
        db.clone(),
        store,
        discord.clone(),
        Arc::new(FakeAttachmentFetcher::new()),
        back_at,
    );
    service.startup_recovery().await;
    let card = HostDecisionRepo::list_open(db.lock().unwrap().conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|decision| decision.kind == "outage")
        .expect("one welcome-back card");

    // R3 host #4: the event runs, so joining is closed and the note would
    // send people to a command that refuses them.
    assert!(matches!(
        send_outage_note(&db.lock().unwrap(), &card.id, "announce", back_at + 1),
        Err(swap_engine::EngineError::JoiningClosed)
    ));
    service.drain_pending().await.unwrap();
    assert!(
        discord
            .channel_messages()
            .iter()
            .all(|sent| !sent.message.content.contains("Run /swap join again")),
        "no note while joining is closed"
    );
    // While joining is open, the host posts the note.
    db.lock()
        .unwrap()
        .conn()
        .execute("UPDATE events SET state = 'signup' WHERE id = ?1", [EVENT])
        .unwrap();
    assert!(send_outage_note(&db.lock().unwrap(), &card.id, "announce", back_at + 1).unwrap());
    service.drain_pending().await.unwrap();
    let notes = discord
        .channel_messages()
        .into_iter()
        .filter(|sent| sent.message.content.contains("Run /swap join again now."))
        .collect::<Vec<_>>();
    assert_eq!(notes.len(), 1);
    let note = &notes[0].message.content;
    assert!(note.contains(&format!("<t:{offline_from}:f>")), "{note}");
    assert!(note.contains(&format!("<t:{back_at}:f>")), "{note}");
    assert!(
        note.contains("Your tracks and deadlines are safe."),
        "{note}"
    );
    assert_eq!(audit_count(&db, "Re-join note sent after an outage"), 1);
    // No channel means no note.
    assert!(!send_outage_note(&db.lock().unwrap(), &card.id, " ", back_at + 2).unwrap());
}

#[tokio::test]
async fn an_outage_under_a_minute_sends_no_alert() {
    let setup = started_event();
    record_online(&setup.db, 10_000).unwrap();
    let discord = Arc::new(FakeDiscord::new());
    let store = setup.store.clone();
    let db = Arc::new(Mutex::new(setup.db));
    let service = service(
        db.clone(),
        store,
        discord.clone(),
        Arc::new(FakeAttachmentFetcher::new()),
        10_060,
    );

    service.startup_recovery().await;
    service.drain_pending().await.unwrap();

    assert!(discord.channel_messages().is_empty());
    assert_eq!(open_decisions(&db, "outage"), 0);
}

fn open_decisions(db: &Arc<Mutex<Db>>, kind: &str) -> usize {
    HostDecisionRepo::list_open(db.lock().unwrap().conn(), EVENT)
        .unwrap()
        .iter()
        .filter(|decision| decision.kind == kind)
        .count()
}

/// Participant copy uses Discord timestamps, never a raw epoch number.
fn swap_e2e_free_copy(text: &str) -> bool {
    let mut plain = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("<t:") {
        plain.push_str(&rest[..start]);
        rest = rest[start..]
            .split_once('>')
            .map(|(_, tail)| tail)
            .unwrap_or("");
    }
    plain.push_str(rest);
    !plain
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|token| token.len() >= 9 && token.chars().all(|c| c.is_ascii_digit()))
}

struct ScriptedSession {
    events: VecDeque<Option<InboundEvent>>,
}

#[async_trait]
impl GatewaySession for ScriptedSession {
    async fn next_event(&mut self) -> Result<Option<InboundEvent>, GatewayError> {
        match self.events.pop_front() {
            Some(event) => Ok(event),
            None => std::future::pending().await,
        }
    }

    async fn close(&mut self) -> Result<(), GatewayError> {
        Ok(())
    }
}

struct ScriptedConnector {
    sessions: Mutex<VecDeque<ScriptedSession>>,
}

#[async_trait]
impl GatewayConnector for ScriptedConnector {
    async fn connect(&self) -> Result<Box<dyn GatewaySession>, GatewayError> {
        self.sessions
            .lock()
            .unwrap()
            .pop_front()
            .map(|session| Box::new(session) as Box<dyn GatewaySession>)
            .ok_or_else(|| GatewayError::Transport("no session".to_string()))
    }

    async fn register_commands(&self) -> Result<usize, GatewayError> {
        Ok(1)
    }
}

// scenario: A DM sent during an outage is recovered
#[tokio::test]
async fn a_reconnect_backfills_dms_sent_during_the_gap() {
    let setup = started_event();
    let (user_id, assignment_id, track_code) = setup.offers[0].clone();
    claim(
        &setup.db,
        &setup.store,
        EVENT,
        &assignment_id,
        &user_id,
        2_300,
    )
    .unwrap();
    DmCursorRepo::upsert(setup.db.conn(), &user_id, "dm-1", None, 2_300).unwrap();
    let discord = Arc::new(FakeDiscord::new());
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    let store = setup.store.clone();
    let db = Arc::new(Mutex::new(setup.db));
    let service = Arc::new(service(
        db.clone(),
        store,
        discord.clone(),
        fetcher.clone(),
        2_400,
    ));
    // The first session closes at once. The file arrives in the gap, so no
    // live event carries it.
    push_file(&discord, &fetcher, &user_id, "m-gap");
    let connector = Arc::new(ScriptedConnector {
        sessions: Mutex::new(VecDeque::from(vec![
            ScriptedSession {
                events: VecDeque::from(vec![None]),
            },
            ScriptedSession {
                events: VecDeque::new(),
            },
        ])),
    });
    let supervisor = Supervisor::new(connector, service.clone()).with_policy(BackoffPolicy {
        initial: Duration::from_millis(1),
        maximum: Duration::from_millis(1),
        multiplier: 1,
    });
    let (stop, stop_rx) = tokio::sync::watch::channel(false);
    let wake = service.wake_notifier();
    let task = tokio::spawn(async move { supervisor.run(stop_rx).await });
    tokio::time::timeout(Duration::from_secs(2), wake.notified())
        .await
        .expect("the reconnect wakes the dispatcher");
    // The dispatcher runs the pending backfill on wake.
    let report = service.retry_backfill().await.unwrap();
    stop.send(true).unwrap();
    task.await.unwrap().unwrap();

    assert_eq!(report.handled, 1);
    assert_eq!(versions(&db, &track_code), 2);
    let again = service.retry_backfill().await.unwrap();
    assert_eq!(again.handled, 0);
    assert_eq!(versions(&db, &track_code), 2);
    service.drain_pending().await.unwrap();
    assert_eq!(
        dms_containing(&discord, &user_id, "Got your file for your"),
        1
    );
}

// scenario: A file sent on time during an outage opens no deadline decision
#[tokio::test]
async fn a_gateway_gap_holds_the_deadline_tick_until_the_backfill_ends() {
    use swap_discord::InboundHandler;

    let setup = started_event();
    let (user_id, _) = claimed_with_deadline(&setup);
    let discord = Arc::new(FakeDiscord::new());
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    push_file(&discord, &fetcher, &user_id, &snowflake(DEADLINE - 60));
    let store = setup.store.clone();
    let db = Arc::new(Mutex::new(setup.db));
    let service = service(db.clone(), store, discord, fetcher, DEADLINE + 600);

    service.disconnected().await;
    let held = service.tick_deadlines().unwrap();
    assert_eq!(held.overdue, 0);
    assert_eq!(audit_count(&db, "Deadline passed"), 0);

    service.reconnected().await;
    service.retry_backfill().await.unwrap();
    service.tick_deadlines().unwrap();
    assert_eq!(audit_count(&db, "Deadline passed"), 0);
    let status = AssignmentRepo::latest_for_participant(db.lock().unwrap().conn(), EVENT, &user_id)
        .unwrap()
        .unwrap()
        .status;
    assert_eq!(status, AssignmentStatus::Submitted);
    assert_eq!(open_decisions(&db, "overdue"), 0);
}

// scenario: A press during the restore check gets one answer
#[tokio::test]
async fn a_button_during_the_restore_check_gets_one_answer_and_does_not_run_later() {
    let setup = started_event();
    let (user_id, assignment_id, _) = setup.offers[0].clone();
    swap_db::restore_recovery::set(
        setup.db.conn(),
        &swap_db::restore_recovery::PendingRecovery {
            events: vec![EVENT.to_string()],
            backup_at: 2_250,
            restored_at: 2_400,
            ..Default::default()
        },
    )
    .unwrap();
    assert!(DmCursorRepo::list(setup.db.conn()).unwrap().is_empty());
    let store = setup.store.clone();
    let db = Arc::new(Mutex::new(setup.db));
    let discord = Arc::new(FakeDiscord::new());
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    let service = service(db.clone(), store, discord.clone(), fetcher, 2_500);
    service.mark_backfill_pending();

    discord.fail_next_fetch(swap_discord::DiscordError::Transport("offline".to_string()));
    service.startup_recovery().await;
    swap_discord::InboundHandler::handle(
        &service,
        InboundEvent::Button {
            interaction: swap_discord::InteractionRef::new("i-1", "token"),
            user_id: DiscordUserId::new(user_id.clone()),
            guild_id: None,
            custom_id: swap_discord::CustomId::new(
                EVENT,
                swap_discord::Action::Claim,
                Some(assignment_id.clone()),
            )
            .unwrap(),
        },
    )
    .await
    .unwrap();
    let replies = discord.ephemeral_replies();
    assert_eq!(replies.len(), 1);
    assert_eq!(
        replies[0].reply.content,
        "The bot is checking its messages. Try again in a few minutes."
    );
    let status = |db: &Arc<Mutex<Db>>| {
        AssignmentRepo::get(db.lock().unwrap().conn(), &assignment_id)
            .unwrap()
            .unwrap()
            .status
    };
    // The check ends on the next try. The press does not run later.
    service.retry_backfill().await.unwrap();
    assert!(!swap_db::restore_recovery::is_pending(db.lock().unwrap().conn()).unwrap());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(status(&db), AssignmentStatus::Offered);
    assert_eq!(discord.ephemeral_replies().len(), 1);
    service.stop_queues().await;
}

fn join_command(user_id: &str) -> InboundEvent {
    InboundEvent::SlashCommand {
        interaction: swap_discord::InteractionRef::new("i-join", "token"),
        user_id: DiscordUserId::new(user_id),
        guild_id: None,
        command: swap_discord::SlashCommand::Join,
        options: Default::default(),
        author_name: None,
    }
}

// scenario: A join after a restore reads the DMs first
#[tokio::test]
async fn a_join_after_a_restore_reads_the_dms_before_it_is_accepted() {
    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    create_event_with_secret(
        &db,
        EVENT,
        "Test Swap",
        42,
        &EventSettings::default(),
        Some("0000000000000000000000000000002a"),
        T0,
    )
    .unwrap();
    swap_db::MetaRepo::set(db.conn(), "host.current_event", EVENT).unwrap();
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
    join_with_seed(
        &db,
        &store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: "user-00",
            display_name: "User 0",
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &seed_bytes(0),
        },
        T0,
    )
    .unwrap();
    let code = swap_db::TrackRepo::list_for_event(db.conn(), EVENT).unwrap()[0]
        .code
        .clone();
    // A restore check for this event ended; the person was not in the roster.
    swap_db::restore_recovery::finish(
        db.conn(),
        &swap_db::restore_recovery::FinishedRecovery {
            reconciliation: Vec::new(),
            baseline: Vec::new(),
            resurrected: Vec::new(),
            events: vec![EVENT.to_string()],
            backup_at: T0,
            summary: Default::default(),
            checked: true,
            threads: Vec::new(),
        },
    )
    .unwrap();
    let db = Arc::new(Mutex::new(db));
    let discord = Arc::new(FakeDiscord::new());
    // D-113: the file message carries the sealed token, not the code.
    let secret = swap_db::EventRepo::secret_hex(db.lock().unwrap().conn(), EVENT)
        .unwrap()
        .unwrap();
    let token = swap_engine::restore_recovery::seal_evidence(
        &secret,
        "late-1",
        swap_engine::restore_recovery::Evidence::Claimed,
        &code,
    );
    swap_discord::DiscordPort::send_dm(
        discord.as_ref(),
        &DiscordUserId::new("late-1"),
        swap_discord::OutboundMessage {
            content: swap_engine::delivery::track_file_caption(
                swap_engine::copy::TurnName::Round(2),
                T0,
                false,
            ),
            buttons: vec![swap_discord::Button {
                custom_id: format!("swap:{EVENT}:leave:{token}"),
                label: "Leave event".to_string(),
                style: swap_discord::ButtonStyle::Secondary,
            }],
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    let service = service(db.clone(), store, discord.clone(), fetcher, T0 + 20);
    let participant = |db: &Arc<Mutex<Db>>| {
        swap_db::ParticipantRepo::get(db.lock().unwrap().conn(), EVENT, "late-1").unwrap()
    };

    // The DMs cannot be read: the join waits, and the person is told.
    discord.fail_next_fetch(swap_discord::DiscordError::Transport("offline".to_string()));
    service.process(join_command("late-1")).await.unwrap();
    service.drain_pending().await.unwrap();
    assert!(participant(&db).is_none());
    assert_eq!(
        dms_containing(&discord, "late-1", "The bot is checking its messages"),
        1
    );

    // The next join reads the DMs first, then marks the track as seen.
    service.process(join_command("late-1")).await.unwrap();
    assert!(participant(&db).is_some());
    assert!(swap_db::SeenRepo::has(db.lock().unwrap().conn(), EVENT, &code, "late-1").unwrap());
}

/// A clock that the test can move, so one service sees a gateway window.
struct MovingClock(Arc<std::sync::atomic::AtomicI64>);

impl swap_engine::Clock for MovingClock {
    fn now(&self) -> i64 {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
}

/// A gateway window is an outage (MSW-270): a deadline that fell inside the
/// window is held, and a queued offer that no person received is re-offered.
#[tokio::test]
async fn a_long_gateway_window_reoffers_the_queued_offers_and_opens_one_card() {
    use std::sync::atomic::{AtomicI64, Ordering};

    let setup = started_event();
    let (first_user, first_assignment, first_track) = setup.offers[0].clone();
    let (second_user, second_assignment, second_track) = setup.offers[1].clone();
    let offline_from = 100_000;
    let closed_at = offline_from + 600;
    let back_at = offline_from + 1_200;
    // Both offers wait in the outbox, and their claim window closes inside
    // the outage: nothing can be delivered in the window.
    for assignment in [&first_assignment, &second_assignment] {
        setup
            .db
            .conn()
            .execute(
                "UPDATE assignments SET due_at = ?1, claim_deadline_at = ?1 WHERE id = ?2",
                (closed_at, assignment),
            )
            .unwrap();
    }
    let clock = Arc::new(AtomicI64::new(offline_from));
    let discord = Arc::new(FakeDiscord::new());
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    let store = setup.store.clone();
    let db = Arc::new(Mutex::new(setup.db));
    let service = InboundService::new(
        db.clone(),
        store,
        Arc::new(PassthroughPreparer),
        discord.clone(),
        fetcher,
        Arc::new(MovingClock(clock.clone())),
    )
    .with_alert_channel(Some("alerts".to_string()));

    swap_discord::InboundHandler::disconnected(&service).await;
    clock.store(back_at, Ordering::SeqCst);
    swap_discord::InboundHandler::reconnected(&service).await;
    service.tick_deadlines().unwrap();
    service.drain_pending().await.unwrap();

    let shifted = closed_at + (back_at - offline_from);
    for (user_id, assignment_id, track_code) in [
        (&first_user, &first_assignment, &first_track),
        (&second_user, &second_assignment, &second_track),
    ] {
        let assignment = AssignmentRepo::get(db.lock().unwrap().conn(), assignment_id)
            .unwrap()
            .unwrap();
        assert_eq!(assignment.status, AssignmentStatus::Offered);
        assert_eq!(
            assignment.claim_deadline_at,
            Some(shifted),
            "the shift equals the window"
        );
        let offers = discord
            .sent_dms()
            .into_iter()
            .filter(|sent| sent.user_id.0 == *user_id)
            .filter(|sent| sent.message.content.contains(&format!("<t:{shifted}:F>")))
            .count();
        assert_eq!(offers, 1, "the offer for {track_code} is sent again");
    }
    // One recovery card, and it names the messages that never left the bot.
    let cards = discord
        .channel_messages()
        .into_iter()
        .filter(|sent| sent.message.content.contains("The bot was offline for"))
        .collect::<Vec<_>>();
    assert_eq!(cards.len(), 1);
    let card = &cards[0].message.content;
    assert!(card.contains("did not leave the bot"), "{card}");
    assert!(card.contains("User 0"), "{card}");
    // D-113: the host card names no track code.
    assert!(!card.contains(&first_track), "{card}");
    assert!(!card.contains(&second_track), "{card}");
    assert_eq!(open_decisions(&db, "outage"), 1);
    assert_eq!(audit_count(&db, "Offer expired"), 0);
    assert_eq!(audit_count(&db, "Deadline passed"), 0);
}

/// A short blip is not a card, but it must not expire an offer either.
#[tokio::test]
async fn a_short_gateway_blip_moves_the_offer_and_opens_no_card() {
    use std::sync::atomic::{AtomicI64, Ordering};

    let setup = started_event();
    let (user_id, assignment_id, track_code) = setup.offers[0].clone();
    let offline_from = 200_000;
    let closed_at = offline_from + 5;
    setup
        .db
        .conn()
        .execute(
            "UPDATE assignments SET due_at = ?1, claim_deadline_at = ?1 WHERE id = ?2",
            (closed_at, &assignment_id),
        )
        .unwrap();
    let clock = Arc::new(AtomicI64::new(offline_from));
    let discord = Arc::new(FakeDiscord::new());
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    let store = setup.store.clone();
    let db = Arc::new(Mutex::new(setup.db));
    let service = InboundService::new(
        db.clone(),
        store,
        Arc::new(PassthroughPreparer),
        discord.clone(),
        fetcher,
        Arc::new(MovingClock(clock.clone())),
    )
    .with_alert_channel(Some("alerts".to_string()));

    swap_discord::InboundHandler::disconnected(&service).await;
    clock.store(offline_from + 10, Ordering::SeqCst);
    swap_discord::InboundHandler::reconnected(&service).await;
    service.tick_deadlines().unwrap();
    service.drain_pending().await.unwrap();

    let assignment = AssignmentRepo::get(db.lock().unwrap().conn(), &assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(assignment.status, AssignmentStatus::Offered);
    assert_eq!(assignment.claim_deadline_at, Some(closed_at + 10));
    assert_eq!(open_decisions(&db, "outage"), 0);
    assert!(discord.channel_messages().is_empty());
    assert_eq!(audit_count(&db, "Offer expired"), 0);
    assert_eq!(
        audit_count(&db, "Deadlines shifted after a short outage"),
        1
    );
    let sent = discord
        .sent_dms()
        .into_iter()
        .filter(|sent| sent.user_id.0 == user_id)
        .filter(|sent| {
            sent.message
                .content
                .contains(&format!("<t:{}:F>", closed_at + 10))
        })
        .count();
    assert_eq!(
        sent, 1,
        "the offer for {track_code} carries the new deadline"
    );
}

/// An unmapped alert channel leaves the alert in the app (MSW-270).
#[tokio::test]
async fn a_host_alert_without_a_channel_lands_in_the_app() {
    let setup = started_event();
    let (user_id, assignment_id, _) = setup.offers[0].clone();
    claim(
        &setup.db,
        &setup.store,
        EVENT,
        &assignment_id,
        &user_id,
        2_300,
    )
    .unwrap();
    setup
        .db
        .conn()
        .execute(
            "UPDATE assignments SET claimed_at = 2300, due_at = 2400 WHERE id = ?1",
            (&assignment_id,),
        )
        .unwrap();
    let discord = Arc::new(FakeDiscord::new());
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    let store = setup.store.clone();
    let db = Arc::new(Mutex::new(setup.db));
    let service = InboundService::new(
        db.clone(),
        store,
        Arc::new(PassthroughPreparer),
        discord.clone(),
        fetcher,
        Arc::new(FixedClock(2_400)),
    );

    service.tick_deadlines().unwrap();
    service.drain_pending().await.unwrap();

    let alerts = AuditRepo::list_for_event(db.lock().unwrap().conn(), EVENT)
        .unwrap()
        .into_iter()
        .filter(|entry| entry.action == "Host alert without a channel")
        .collect::<Vec<_>>();
    assert_eq!(alerts.len(), 1);
    assert!(
        alerts[0]
            .subject
            .as_deref()
            .unwrap_or_default()
            .contains("host decision"),
        "{:?}",
        alerts[0].subject
    );
    assert_eq!(
        swap_db::DeliveryRepo::count_pending(db.lock().unwrap().conn()).unwrap(),
        0
    );
}
