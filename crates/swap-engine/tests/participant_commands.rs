//! Participant slash commands and the plain words the bot answers with.

use std::sync::{Arc, Mutex};

use swap_db::{
    AssignmentRepo, Db, DeadlineRepo, DeliveryRepo, FallbackThreadRepo, MetaRepo, PackRecord,
    PackRepo, SeenRepo, TrackRepo,
};
use swap_discord::{
    DiscordChannelId, DiscordUserId, DmAttachment, FakeAttachmentFetcher, FakeDiscord,
    InboundEvent, InteractionRef, MessageId, SlashCommand,
};
use swap_engine::{
    Effect, EventSettings, FixedClock, InboundService, JoinRequest, PassthroughPreparer,
    RemoveReason, SubmitRequest, claim, create_event_with_secret, decide_extension,
    generate_schedule, join_with_seed, lock_roster, open_round, open_seed_round, pause_event,
    remove_event, request_extension, resume_event, set_track_title_for_user_on_track, skip,
    start_event, start_queue_event, stop_queue_event, submit,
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
const T6: i64 = 2_500;
const T7: i64 = 2_600;

fn user(index: usize) -> String {
    format!("user-{index:02}")
}

fn seed_bytes(tag: u8) -> Vec<u8> {
    let mut bytes = b"IMPM".to_vec();
    bytes.push(tag);
    bytes.resize(64, tag);
    bytes
}

struct Fixture {
    db: Db,
    store: BlobStore,
    _directory: tempfile::TempDir,
}

/// A started three-person classic event with no round open.
fn started() -> Fixture {
    started_with(EventSettings::default())
}

/// A started event where the first extension of up to 6 hours is approved at
/// once (D-118 opt-in policy).
fn started_auto_extensions() -> Fixture {
    started_with(EventSettings {
        extension_policy: swap_engine::ExtensionPolicy::AutoFirstSixHours,
        ..EventSettings::default()
    })
}

fn started_with(settings: EventSettings) -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    create_event_with_secret(&db, EVENT, "Test Swap", 42, &settings, Some(SECRET), T0).unwrap();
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
        let user_id = user(index);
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
                bytes: &seed_bytes(index as u8),
            },
            T0,
        )
        .unwrap();
    }
    lock_roster(&db, EVENT, T1).unwrap();
    generate_schedule(&db, EVENT, T2).unwrap();
    start_event(&db, EVENT, T3).unwrap();
    Fixture {
        db,
        store,
        _directory: directory,
    }
}

/// The offers of one round: (user, assignment, track code).
fn open(db: &Db, round: u32) -> Vec<(String, String, String)> {
    open_round(db, EVENT, round, T4)
        .unwrap()
        .effects
        .into_iter()
        .filter_map(|effect| match effect {
            Effect::Offer {
                user_id,
                assignment_id,
                track_code,
                ..
            } => Some((user_id, assignment_id, track_code)),
            _ => None,
        })
        .collect()
}

fn service(
    fixture: Fixture,
) -> (
    InboundService,
    Arc<FakeDiscord>,
    Arc<Mutex<Db>>,
    tempfile::TempDir,
) {
    let discord = Arc::new(FakeDiscord::new());
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db.clone(),
        fixture.store,
        Arc::new(PassthroughPreparer),
        discord.clone(),
        Arc::new(FakeAttachmentFetcher::new()),
        Arc::new(FixedClock(T5)),
    );
    (service, discord, db, fixture._directory)
}

async fn command(service: &InboundService, user_id: &str, command: SlashCommand) {
    service
        .process(InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i-1", "token"),
            user_id: DiscordUserId::new(user_id),
            guild_id: None,
            author_name: None,
            command,
            options: Default::default(),
        })
        .await
        .unwrap();
    // A notice goes through the outbox with a nonce.
    service.drain_pending().await.unwrap();
}

fn last_dm(discord: &FakeDiscord, user_id: &str) -> String {
    discord
        .sent_dms()
        .into_iter()
        .rfind(|sent| sent.user_id.0 == user_id)
        .map(|sent| sent.message.content)
        .expect("the bot answers in a DM")
}

// TODO(scenario): A closed DM keeps the status text in the outbox (participant review, proposal pending approval)
#[tokio::test]
async fn a_closed_status_dm_is_kept_for_the_fallback() {
    let (service, discord, db, _directory) = service(started());
    discord.close_dms(DiscordUserId::new(user(0)));
    service
        .process(InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i-1", "token"),
            user_id: DiscordUserId::new(user(0)),
            guild_id: None,
            author_name: None,
            command: SlashCommand::Status,
            options: Default::default(),
        })
        .await
        .unwrap();
    let db = db.lock().unwrap();
    let pending = DeliveryRepo::pending(db.conn(), 100).unwrap();
    assert!(
        pending
            .iter()
            .any(|row| { String::from_utf8_lossy(&row.payload).contains("You have edited") }),
        "the status text is queued when the DM is closed"
    );
}

// TODO(scenario): A deleted track card is sent again (participant review, proposal pending approval)
#[tokio::test]
async fn a_deleted_track_card_is_sent_again() {
    let fixture = started();
    let (user_id, _, _) = open(&fixture.db, 0)[0].clone();
    let (service, discord, _db, _directory) = service(fixture);
    command(&service, &user_id, SlashCommand::Claim).await;
    let before = discord.sent_dms().len();
    discord.fail_next_edit(swap_discord::DiscordError::UnknownMessage);
    service.refresh_track_card(EVENT, &user_id).await;
    service.drain_pending().await.unwrap();
    assert_eq!(
        discord.sent_dms().len(),
        before + 1,
        "a deleted card is sent again"
    );
}

// TODO(scenario): A card in a fallback thread is edited or replaced there (participant review, proposal pending approval)
#[tokio::test]
async fn a_thread_card_is_edited_in_its_thread() {
    let fixture = started();
    let (user_id, _, _) = open(&fixture.db, 0)[0].clone();
    let (service, discord, db, _directory) = service(fixture);
    let service = service.with_fallback_channel(Some("announcements".to_string()));
    command(&service, &user_id, SlashCommand::Claim).await;
    {
        let db = db.lock().unwrap();
        MetaRepo::set(
            db.conn(),
            &format!("participant.card.{EVENT}.{user_id}"),
            "thread-1|missing",
        )
        .unwrap();
    }
    FallbackThreadRepo::insert(db.lock().unwrap().conn(), EVENT, &user_id, "thread-1", T0).unwrap();
    discord.close_dms(DiscordUserId::new(user_id.clone()));
    service.refresh_track_card(EVENT, &user_id).await;
    service.drain_pending().await.unwrap();
    assert!(
        discord
            .channel_messages()
            .iter()
            .any(|sent| sent.channel_id.0 == "thread-1"
                && sent.message.content.contains("track is due")),
        "{:?}",
        discord.channel_messages()
    );
}

// scenario: Blocked DMs use a private thread
#[tokio::test]
async fn a_closed_join_dm_is_kept_for_the_fallback() {
    let (service, discord, db, directory) = service(signup_open());
    discord.close_dms(DiscordUserId::new("user-09"));
    service
        .process(InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i-1", "token"),
            user_id: DiscordUserId::new("user-09"),
            guild_id: None,
            author_name: None,
            command: SlashCommand::Join,
            options: Default::default(),
        })
        .await
        .unwrap();
    {
        let db = db.lock().unwrap();
        let pending = DeliveryRepo::pending(db.conn(), 100).unwrap();
        assert!(
            pending
                .iter()
                .any(|row| { String::from_utf8_lossy(&row.payload).contains("You're in.") }),
            "the join text is queued when the DM is closed"
        );
    }
    // With the host's private-thread fallback on, the outbox sends the join
    // text in one private thread and adds the member to it.
    swap_engine::DeliveryWorker::new(db.clone(), BlobStore::new(directory.path().join("blobs")))
        .with_fallback_channel("fallback")
        .drain(discord.as_ref(), T5, 100)
        .await
        .unwrap();
    let threads = discord.created_threads();
    assert_eq!(threads.len(), 1, "one private thread for the member");
    assert!(
        discord.thread_members().iter().any(
            |member| member.thread_id == threads[0].channel_id && member.user_id.0 == "user-09"
        )
    );
    assert!(
        discord.channel_messages().iter().any(|sent| {
            sent.channel_id == threads[0].channel_id && sent.message.content.contains("You're in.")
        }),
        "the join text goes to the thread"
    );
}

// scenario: The status command shows the turns and the due times
#[tokio::test]
async fn status_shows_the_offer_and_the_turns_in_plain_words() {
    let fixture = started();
    let offers = open(&fixture.db, 0);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    let (service, discord, db, _directory) = service(fixture);

    command(&service, &user_id, SlashCommand::Status).await;
    let text = dm_starting(&discord, &user_id, "You have edited").content;
    assert!(text.contains("You have edited 0 tracks."), "{text}");
    assert!(
        text.contains("You have an open offer. Claim it by <t:"),
        "{text}"
    );
    for internal in ["Offered", "season", "seen", "Your assignments", "R1", "R2"] {
        assert!(!text.contains(internal), "{internal} in: {text}");
    }

    command(&service, &user_id, SlashCommand::Claim).await;
    {
        let db = db.lock().unwrap();
        let turn = AssignmentRepo::get(db.conn(), &assignment_id)
            .unwrap()
            .unwrap();
        assert_eq!(turn.status, swap_core::AssignmentStatus::Claimed);
    }
    command(&service, &user_id, SlashCommand::Status).await;
    let text = dm_starting(&discord, &user_id, "You have edited").content;
    assert!(
        text.contains("Your Round 2 track: working, due <t:"),
        "{text}"
    );
    assert!(!text.contains("open offer"), "{text}");
    assert!(!text.contains(&track_code), "{text}");
}

// scenario: A claim or skip command without an open turn says so
#[tokio::test]
async fn claim_and_skip_without_an_offer_say_so() {
    let fixture = started();
    let (service, discord, _db, _directory) = service(fixture);
    let user_id = user(0);
    command(&service, &user_id, SlashCommand::Claim).await;
    assert_eq!(
        last_dm(&discord, &user_id),
        "Test Swap: You have no open offer."
    );
    command(&service, &user_id, SlashCommand::Skip).await;
    assert_eq!(
        last_dm(&discord, &user_id),
        "Test Swap: You have no open offer."
    );
    // D-127: a sent static answer must not swallow the next occurrence.
    let answers = discord
        .sent_dms()
        .into_iter()
        .filter(|dm| {
            dm.user_id.0 == user_id && dm.message.content.contains("You have no open offer.")
        })
        .count();
    assert_eq!(answers, 2, "both commands get one answer");
}

// scenario: The help text names only the current commands
#[tokio::test]
async fn help_and_step_in_use_participant_words() {
    let fixture = started();
    let (service, discord, _db, _directory) = service(fixture);
    let user_id = user(0);
    command(&service, &user_id, SlashCommand::Help).await;
    let help = last_dm(&discord, &user_id);
    assert!(help.contains("Send the file here in this chat."), "{help}");
    // R4 participant M2: a person with closed DMs reads the thread rule.
    assert!(
        help.contains("mention the bot in the same message as your file or link."),
        "{help}"
    );
    assert!(help.contains("its card stays in this chat"), "{help}");
    assert!(
        help.contains("Extend, Pause offers, Leave event, Skip, Name the track, and Step in"),
        "{help}"
    );
    assert!(help.contains("/swap status"), "{help}");
    // D-123: Step in is a real opt-in; pressing again undoes it.
    command(&service, &user_id, SlashCommand::StepIn).await;
    let step_in = last_dm(&discord, &user_id);
    assert!(step_in.contains("You stepped in."), "{step_in}");
    assert!(!step_in.to_lowercase().contains("fill-in"), "{step_in}");
    command(&service, &user_id, SlashCommand::StepIn).await;
    let undone = last_dm(&discord, &user_id);
    assert!(undone.contains("You no longer step in."), "{undone}");
}

#[tokio::test]
async fn the_offer_explains_itself_in_a_private_answer() {
    let fixture = started();
    let (service, discord, _db, _directory) = service(fixture);
    let user_id = user(0);
    let before = discord.sent_dms().len();
    let help = swap_discord::CustomId::new(EVENT, swap_discord::Action::OfferHelp, None).unwrap();
    press(&service, &user_id, &help.to_string()).await;
    let reply = last_reply(&discord);
    assert_eq!(
        reply.content,
        "Claim it and the file arrives. Edit it, send it back. Skip hands the track back; it may come to you again later. If you do nothing, the offer ends and the track goes to someone else."
    );
    assert_eq!(discord.sent_dms().len(), before, "the answer stays private");
}

#[tokio::test]
async fn an_old_offer_help_answers_the_state_first() {
    let fixture = started();
    let (user_id, assignment_id, _) = open(&fixture.db, 0)[0].clone();
    let (service, discord, _db, _directory) = service(fixture);
    command(&service, &user_id, SlashCommand::Claim).await;
    let help =
        swap_discord::CustomId::new(EVENT, swap_discord::Action::OfferHelp, Some(assignment_id))
            .unwrap();
    press(&service, &user_id, &help.to_string()).await;
    assert_eq!(
        last_reply(&discord).content,
        "That offer ended; nothing changed."
    );
}

#[tokio::test]
async fn a_track_card_survives_a_restart_before_the_outbox_sends_it() {
    let fixture = started();
    let (user_id, _assignment_id, _) = open(&fixture.db, 0)[0].clone();
    let discord = Arc::new(FakeDiscord::new());
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db.clone(),
        fixture.store.clone(),
        Arc::new(PassthroughPreparer),
        discord.clone(),
        Arc::new(FakeAttachmentFetcher::new()),
        Arc::new(FixedClock(T5)),
    );
    // Claim without draining: the worker is killed before either DM is sent.
    service
        .process(InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i-restart", "token"),
            user_id: DiscordUserId::new(&user_id),
            guild_id: None,
            author_name: None,
            command: SlashCommand::Claim,
            options: Default::default(),
        })
        .await
        .unwrap();
    assert!(discord.sent_dms().is_empty());
    drop(service);

    // Restart on the same database: the card arrives once with the file.
    let restarted_discord = Arc::new(FakeDiscord::new());
    let restarted = InboundService::new(
        db.clone(),
        fixture.store.clone(),
        Arc::new(PassthroughPreparer),
        restarted_discord.clone(),
        Arc::new(FakeAttachmentFetcher::new()),
        Arc::new(FixedClock(T5)),
    );
    restarted.drain_pending().await.unwrap();
    let cards: Vec<_> = restarted_discord
        .sent_dms()
        .into_iter()
        .filter(|sent| sent.user_id.0 == user_id && sent.message.content.contains("track is due"))
        .collect();
    assert_eq!(cards.len(), 1);
    assert_eq!(
        cards[0]
            .message
            .buttons
            .iter()
            .map(|button| button.label.as_str())
            .collect::<Vec<_>>(),
        [
            "Extend",
            "Pause offers",
            "Skip",
            "Leave event",
            "Name the track",
            "Step in"
        ]
    );
    drop(restarted);

    // A second restart sends no second card.
    let third_discord = Arc::new(FakeDiscord::new());
    let again = InboundService::new(
        db,
        fixture.store,
        Arc::new(PassthroughPreparer),
        third_discord.clone(),
        Arc::new(FakeAttachmentFetcher::new()),
        Arc::new(FixedClock(T5)),
    );
    again.drain_pending().await.unwrap();
    assert!(
        third_discord
            .sent_dms()
            .iter()
            .all(|sent| !sent.message.content.contains("track is due")),
        "the card arrived twice"
    );
}
// scenario: A claim sends one message with the next step
// scenario: A claim sends the persistent track card

#[tokio::test]
async fn a_claim_sends_a_track_card_with_every_control() {
    let fixture = started_auto_extensions();
    let (user_id, assignment_id, _) = open(&fixture.db, 0)[0].clone();
    let (service, discord, db, _directory) = service(fixture);
    command(&service, &user_id, SlashCommand::Claim).await;
    let card = dm_starting(&discord, &user_id, "Your Round 2 track is due <t:");
    assert_eq!(
        labels(&card.buttons),
        [
            "Extend",
            "Pause offers",
            "Skip",
            "Leave event",
            "Name the track",
            "Step in"
        ]
    );
    // Extend asks first, then sends the request the command sends.
    let due_before = due_of(&db, &assignment_id);
    let extend = button(&card.buttons, "Extend").custom_id.clone();
    press(&service, &user_id, &extend).await;
    let ask = last_reply(&discord);
    assert_eq!(
        ask.content,
        "Add 6 hours to your Round 2 track? The bot approves this at once. You have 2 extensions left for this track."
    );
    assert_eq!(labels(&ask.buttons), ["Confirm", "Cancel"]);
    let confirm = button(&ask.buttons, "Confirm").custom_id.clone();
    press(&service, &user_id, &confirm).await;
    assert_eq!(due_of(&db, &assignment_id), due_before + 6 * 3_600);
    let extended = dm_starting(&discord, &user_id, "Your Round 2 track is due <t:");
    assert!(
        extended
            .content
            .contains(&format!("<t:{}:F>", due_before + 6 * 3_600)),
        "{}",
        extended.content
    );
    assert_eq!(
        discord
            .sent_dms()
            .iter()
            .filter(
                |sent| sent.user_id.0 == user_id && sent.message.content.contains("track is due")
            )
            .count(),
        1,
        "the card is edited in place"
    );
}

// M1: each claim sends a new card with the deadline, and the card of the
// older turn is edited once to a short closed text with no buttons.
#[tokio::test]
async fn each_claim_sends_a_new_card_and_closes_the_older_one() {
    let fixture = started();
    for (index, (user_id, assignment_id, _)) in open(&fixture.db, 0).iter().enumerate() {
        edit(&fixture, user_id, assignment_id, 120 + index as u8);
    }
    let (user_id, assignment_id, track_code) = open(&fixture.db, 1)[0].clone();
    let (service, discord, db, _directory) = service(fixture);
    service.drain_pending().await.unwrap();
    let first = dm_starting(&discord, &user_id, "Your Round 2 track is due <t:");
    assert!(!first.buttons.is_empty());
    command(&service, &user_id, SlashCommand::Claim).await;
    let due = due_of(&db, &assignment_id);
    let card = dm_starting(&discord, &user_id, "Your Round 3 track is due <t:");
    assert_eq!(
        card.content,
        format!(
            "Test Swap: Your Round 3 track is due <t:{due}:F> (<t:{due}:R>). Send the edited file in this chat. {}",
            swap_engine::copy::STEP_IN_HINT
        )
    );
    assert!(!card.content.contains(&track_code));
    let closed: Vec<_> = discord
        .edits()
        .into_iter()
        .filter(|edit| edit.user_id.0 == user_id && edit.message.content.ends_with("is done."))
        .collect();
    assert_eq!(closed.len(), 1, "{closed:?}");
    assert_eq!(
        closed[0].message.content,
        "Test Swap: Your Round 2 track is done."
    );
    assert!(closed[0].message.buttons.is_empty());
    // The file caption names the deadline too.
    let file = discord
        .sent_files()
        .into_iter()
        .rfind(|sent| sent.user_id.0 == user_id)
        .unwrap();
    assert!(
        file.file.caption.contains(&format!(
            "Your Round 3 track. Edit the file and send it back here by <t:{due}:F> (<t:{due}:R>)."
        )),
        "{}",
        file.file.caption
    );
    assert!(
        file.file.filename.starts_with("Test-Swap-R3-User-") && file.file.filename.ends_with(".it"),
        "{}",
        file.file.filename
    );
}

// scenario: A skip from the card asks before it burns the turn
#[tokio::test]
async fn a_skip_on_the_card_asks_first_and_keeps_the_turn_on_cancel() {
    let fixture = started();
    let (user_id, assignment_id, track) = open(&fixture.db, 0)[0].clone();
    let (service, discord, db, _directory) = service(fixture);
    command(&service, &user_id, SlashCommand::Claim).await;
    let card = dm_starting(&discord, &user_id, "Your Round 2 track is due <t:");
    let skip = button(&card.buttons, "Skip").custom_id.clone();
    press(&service, &user_id, &skip).await;
    let ask = last_reply(&discord);
    assert!(
        ask.content.contains("You will not get it again."),
        "{}",
        ask.content
    );
    assert!(
        ask.content.contains("Work you have not sent is lost."),
        "{}",
        ask.content
    );
    assert_eq!(labels(&ask.buttons), ["Skip the track", "Keep it"]);
    let keep = button(&ask.buttons, "Keep it").custom_id.clone();
    press(&service, &user_id, &keep).await;
    assert_eq!(
        AssignmentRepo::get(db.lock().unwrap().conn(), &assignment_id)
            .unwrap()
            .unwrap()
            .status,
        swap_core::AssignmentStatus::Claimed,
        "Keep it changes nothing"
    );
    // The confirm burns the turn and the track goes on.
    press(&service, &user_id, &skip).await;
    let ask = last_reply(&discord);
    let confirm = button(&ask.buttons, "Skip the track").custom_id.clone();
    press(&service, &user_id, &confirm).await;
    assert_eq!(
        AssignmentRepo::get(db.lock().unwrap().conn(), &assignment_id)
            .unwrap()
            .unwrap()
            .status,
        swap_core::AssignmentStatus::SkippedAfterClaim
    );
    assert!(SeenRepo::has(db.lock().unwrap().conn(), EVENT, &track, &user_id).unwrap());
}

// scenario: Only the final editor is asked to name the track
#[test]
fn the_previous_submitter_is_not_asked_for_the_title() {
    let fixture = started();
    let first_round = open(&fixture.db, 0);
    for (index, (user_id, assignment_id, _)) in first_round.iter().enumerate() {
        claim(
            &fixture.db,
            &fixture.store,
            EVENT,
            assignment_id,
            user_id,
            T5,
        )
        .unwrap();
        submit(
            &fixture.db,
            &fixture.store,
            &PassthroughPreparer,
            &SubmitRequest {
                event_id: EVENT,
                user_id,
                filename: "edit.it",
                bytes: &seed_bytes(120 + index as u8),
            },
            T6,
        )
        .unwrap();
    }
    let final_offers = open(&fixture.db, 1);
    let (final_user, final_assignment, final_track) = final_offers[0].clone();
    let previous = first_round
        .iter()
        .find(|(_, _, code)| code == &final_track)
        .map(|(user_id, _, _)| user_id.clone())
        .unwrap();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &final_assignment,
        &final_user,
        T5,
    )
    .unwrap();
    let outcome = submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &final_user,
            filename: "edit.it",
            bytes: &seed_bytes(220),
        },
        T6,
    )
    .unwrap();
    // D-124: the submission asks the final editor only. The previous editor
    // gets no simultaneous prompt.
    assert!(
        !outcome.effects.iter().any(|effect| matches!(
            effect,
            Effect::Prompt { user_id, content, .. }
                if user_id == &previous && content.contains("Name the track")
        )),
        "{:?}",
        outcome.effects
    );
    assert!(matches!(
        set_track_title_for_user_on_track(
            &fixture.db,
            EVENT,
            &previous,
            Some(&final_track),
            "Fallback",
            T7
        ),
        Err(swap_engine::EngineError::NotTitleHolder)
    ));
}

fn edit(fixture: &Fixture, user_id: &str, assignment_id: &str, tag: u8) {
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        assignment_id,
        user_id,
        T5,
    )
    .unwrap();
    submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id,
            filename: "edit.it",
            bytes: &seed_bytes(tag),
        },
        T6,
    )
    .unwrap();
}

// D-113: the seed owner gets no progress DM before the reveal.
#[tokio::test]
async fn the_seed_owner_gets_no_progress_message_before_the_reveal() {
    let fixture = started();
    let offers = open(&fixture.db, 0);
    let (holder, holder_assignment, track) = offers[0].clone();
    let owner = {
        let track = TrackRepo::get(fixture.db.conn(), EVENT, &track)
            .unwrap()
            .unwrap();
        track.owner_id
    };
    assert_ne!(owner, holder, "no own track");
    let owner_turn = offers
        .iter()
        .find(|(user_id, ..)| user_id == &owner)
        .cloned()
        .expect("the owner has a turn");
    // Both people hold a claimed turn, so the owner's edit is still due.
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &owner_turn.1,
        &owner,
        T5,
    )
    .unwrap();
    let owner_due = AssignmentRepo::get(fixture.db.conn(), &owner_turn.1)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &holder_assignment,
        &holder,
        T5,
    )
    .unwrap();
    let outcome = submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &holder,
            filename: "edit.it",
            bytes: &seed_bytes(230),
        },
        T6,
    )
    .unwrap();
    assert!(
        !outcome.effects.iter().any(|effect| matches!(
            effect,
            Effect::Dm { user_id, .. } if user_id == &owner
        )),
        "{:?}",
        outcome.effects
    );
    let _ = owner_due;
}

// scenario: Only the final editor is asked to name the track
/// Every final holder submits, so `/swap title` without a code names the
/// person's own final track. An earlier edit waits for no one (D-124).
#[tokio::test]
async fn title_without_a_code_picks_the_only_waiting_track() {
    let fixture = started();
    for (index, (user_id, assignment_id, _)) in open(&fixture.db, 0).iter().enumerate() {
        edit(&fixture, user_id, assignment_id, 120 + index as u8);
    }
    let final_offers = open(&fixture.db, 1);
    for (index, (user_id, assignment_id, _)) in final_offers.iter().enumerate() {
        edit(&fixture, user_id, assignment_id, 200 + index as u8);
    }
    let (user_id, _, own_track) = final_offers[0].clone();
    let (service, discord, db, _directory) = service(fixture);
    service
        .process(InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i-2", "token"),
            user_id: DiscordUserId::new(user_id.clone()),
            guild_id: None,
            author_name: None,
            command: SlashCommand::Title,
            options: Default::default(),
        })
        .await
        .unwrap();
    service.drain_pending().await.unwrap();
    let answer = dm_starting(
        &discord,
        &user_id,
        "You can name or rename your Round 3 track.",
    );
    assert!(
        answer
            .buttons
            .iter()
            .all(|button| !button.custom_id.contains(own_track.as_str())),
        "{:?}",
        answer.buttons
    );
    {
        let db = db.lock().unwrap();
        let record =
            set_track_title_for_user_on_track(&db, EVENT, &user_id, None, "Picked", T7).unwrap();
        assert_eq!(record.track_code, own_track);
    }
}

// scenario: The claim command acts on the open offer
#[tokio::test]
async fn the_claim_command_claims_the_open_offer_without_a_code() {
    let fixture = started();
    let (user_id, assignment_id, _) = open(&fixture.db, 0)[0].clone();
    let (service, _discord, db, _directory) = service(fixture);
    // `command` sends no options: the participant types no track code.
    command(&service, &user_id, SlashCommand::Claim).await;
    let db = db.lock().unwrap();
    let turn = AssignmentRepo::get(db.conn(), &assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(turn.status, swap_core::AssignmentStatus::Claimed);
}

// scenario: The skip command acts on the turn that the participant holds
#[tokio::test]
async fn the_skip_command_skips_the_claimed_track_as_seen() {
    let fixture = started();
    let (user_id, assignment_id, track_code) = open(&fixture.db, 0)[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T5,
    )
    .unwrap();
    let (service, _discord, db, _directory) = service(fixture);
    command(&service, &user_id, SlashCommand::Skip).await;
    let db = db.lock().unwrap();
    let turn = AssignmentRepo::get(db.conn(), &assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(turn.status, swap_core::AssignmentStatus::SkippedAfterClaim);
    assert!(
        swap_db::SeenRepo::list_for_event(db.conn(), EVENT)
            .unwrap()
            .iter()
            .any(|pair| pair.participant_id == user_id && pair.track_code == track_code)
    );
}

// Invariant 3 and D-045: the open schedule shows who edits each track in each
// round. It never shows seed owners, titles, or comments before the reveal.
// scenario: An open schedule shows assignments only
#[tokio::test]
async fn the_open_schedule_in_status_shows_assignments_only() {
    let fixture = started_with(EventSettings {
        schedule_visibility: Some("Open".to_string()),
        ..EventSettings::default()
    });
    let offers = open(&fixture.db, 0);
    let (user_id, _, track_code) = offers[0].clone();
    swap_engine::set_track_title(&fixture.db, EVENT, &track_code, "Secret Title", "host", T5)
        .unwrap();
    swap_engine::add_track_comment(
        &fixture.db,
        EVENT,
        &track_code,
        &user_id,
        "comment",
        "Secret comment",
        T5,
    )
    .unwrap();
    // D-110: a hidden credit stays out of the open schedule too.
    swap_db::HiddenCreditRepo::hide(fixture.db.conn(), EVENT, &user(1), T5).unwrap();
    let view = swap_engine::participant_schedule(&fixture.db, EVENT, &user_id, T5).unwrap();
    let cells = view.full.clone().unwrap();
    assert!(cells.iter().all(|cell| cell.round_no >= 2));
    assert!(
        cells
            .iter()
            .any(|cell| cell.participant_name == "Removed participant"),
        "{cells:?}"
    );
    assert!(
        cells.iter().all(|cell| cell.participant_name != "User 1"),
        "{cells:?}"
    );
    let (service, discord, _db, _directory) = service(fixture);
    command(&service, &user_id, SlashCommand::Status).await;
    let text = dm_starting(&discord, &user_id, "You have edited").content;
    // D-113: one line per track names each editor with the round, and no
    // track code.
    for cell in &cells {
        let part = format!("R{} {}", cell.round_no, cell.participant_name);
        assert!(text.contains(&part), "missing {part} in: {text}");
        assert!(!text.contains(&cell.track_code), "code in: {text}");
    }
    for hidden in [
        "Secret Title",
        "Secret comment",
        "started by",
        "Started by",
        "seed",
    ] {
        assert!(!text.contains(hidden), "{hidden} in: {text}");
    }
}

// TODO(scenario): The status in signup names the seed and the deadline (participant review, proposal pending approval)
#[tokio::test]
async fn status_in_signup_names_the_seed_and_the_deadline() {
    let fixture = signup_open_with(EventSettings {
        rounds: Some(4),
        schedule_visibility: Some("Open".to_string()),
        ..EventSettings::default()
    });
    join_with_seed(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: &user(0),
            display_name: "User 0",
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &seed_bytes(0),
        },
        T0,
    )
    .unwrap();
    let (service, discord, _db, _directory) = service(fixture);
    command(&service, &user(0), SlashCommand::Status).await;
    // The seed receipt is still in the outbox; find the status answer.
    let text = dm_starting(&discord, &user(0), "Test Swap: Your seed is in. ").content;
    // The open schedule has no plan in signup; the command still answers.
    assert!(text.contains("Your seed is in."), "{text}");
    assert!(text.contains("You have edited 0 tracks."), "{text}");
    assert!(text.contains("Round 1 is open."), "{text}");
}

// TODO(scenario): The status names a held late seed (participant review, proposal pending approval)
#[tokio::test]
async fn status_names_a_held_late_seed() {
    let fixture = signup_open_with(EventSettings {
        rounds: Some(4),
        ..EventSettings::default()
    });
    // A seed after the deadline is held for the host and creates no
    // participant row, so the status command must look for the held seed.
    join_with_seed(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: &user(0),
            display_name: "User 0",
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &seed_bytes(0),
        },
        T0 + 1_100_000,
    )
    .unwrap();
    let (service, discord, _db, _directory) = service(fixture);
    command(&service, &user(0), SlashCommand::Status).await;
    let held = discord
        .sent_dms()
        .into_iter()
        .find(|sent| {
            sent.user_id.0 == user(0) && sent.message.content.contains("held for host approval")
        })
        .expect("the status names the held seed");
    assert!(
        held.message
            .content
            .contains("Your seed is held for host approval."),
        "{}",
        held.message.content
    );
}

// TODO(scenario): A file in the fallback thread is accepted (participant review, proposal pending approval)
#[tokio::test]
async fn a_file_in_the_fallback_thread_is_accepted() {
    let fixture = signup_open_with(EventSettings {
        rounds: Some(4),
        ..EventSettings::default()
    });
    FallbackThreadRepo::insert(fixture.db.conn(), EVENT, &user(0), "thread-1", T0).unwrap();
    let bytes = seed_bytes(0);
    let url = "https://cdn.example/thread-seed.it";
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    fetcher.add(url, &bytes);
    let discord = Arc::new(FakeDiscord::new());
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db.clone(),
        fixture.store,
        Arc::new(PassthroughPreparer),
        discord,
        fetcher,
        Arc::new(FixedClock(T5)),
    );
    service
        .process(InboundEvent::ThreadAttachment {
            user_id: DiscordUserId::new(user(0)),
            channel_id: DiscordChannelId::new("thread-1"),
            message_id: MessageId::new("m-thread-1"),
            author_name: Some("User 0".to_string()),
            author_handle: Some("user0".to_string()),
            attachment: DmAttachment {
                id: "a-thread-1".to_string(),
                filename: "seed.it".to_string(),
                size: bytes.len() as u64,
                url: url.to_string(),
            },
        })
        .await
        .unwrap();
    let db = db.lock().unwrap();
    let participant = swap_db::ParticipantRepo::get(db.conn(), EVENT, &user(0))
        .unwrap()
        .expect("the thread file joins the person");
    assert_eq!(format!("{:?}", participant.membership), "Seeded");
    // R4 participant S4: a thread file never moves the DM read cursor.
    assert!(
        swap_db::DmCursorRepo::get(db.conn(), &user(0))
            .unwrap()
            .is_none_or(|cursor| cursor.channel_id != "thread-1"
                && cursor.last_seen_message_id.as_deref() != Some("m-thread-1"))
    );
}

// TODO(scenario): A guild file outside a fallback thread is ignored (participant review, proposal pending approval)
#[tokio::test]
async fn a_guild_file_outside_the_fallback_thread_is_ignored() {
    let fixture = signup_open_with(EventSettings {
        rounds: Some(4),
        ..EventSettings::default()
    });
    let bytes = seed_bytes(0);
    let url = "https://cdn.example/other.it";
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    fetcher.add(url, &bytes);
    let discord = Arc::new(FakeDiscord::new());
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db.clone(),
        fixture.store,
        Arc::new(PassthroughPreparer),
        discord,
        fetcher,
        Arc::new(FixedClock(T5)),
    );
    service
        .process(InboundEvent::ThreadAttachment {
            user_id: DiscordUserId::new(user(0)),
            channel_id: DiscordChannelId::new("public-channel"),
            message_id: MessageId::new("m-public"),
            author_name: Some("User 0".to_string()),
            author_handle: Some("user0".to_string()),
            attachment: DmAttachment {
                id: "a-public".to_string(),
                filename: "seed.it".to_string(),
                size: bytes.len() as u64,
                url: url.to_string(),
            },
        })
        .await
        .unwrap();
    let db = db.lock().unwrap();
    assert!(
        swap_db::ParticipantRepo::get(db.conn(), EVENT, &user(0))
            .unwrap()
            .is_none()
    );
}

// scenario: A thread message with no visible file gets one hint
#[tokio::test]
async fn a_thread_message_without_a_file_gets_one_mention_hint() {
    let fixture = signup_open_with(EventSettings {
        rounds: Some(4),
        ..EventSettings::default()
    });
    FallbackThreadRepo::insert(fixture.db.conn(), EVENT, &user(0), "thread-1", T0).unwrap();
    let discord = Arc::new(FakeDiscord::new());
    discord.set_bot_id("99");
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db.clone(),
        fixture.store,
        Arc::new(PassthroughPreparer),
        discord.clone(),
        Arc::new(FakeAttachmentFetcher::new()),
        Arc::new(FixedClock(T5)),
    );
    let message = |user: String, channel: &str, id: &str| InboundEvent::ThreadMessage {
        user_id: DiscordUserId::new(user),
        channel_id: DiscordChannelId::new(channel),
        message_id: MessageId::new(id),
    };
    for event in [
        message(user(0), "thread-1", "m-1"),
        message(user(0), "thread-1", "m-2"),
        message(user(1), "thread-1", "m-3"),
        message(user(0), "public-channel", "m-4"),
    ] {
        service.process(event).await.unwrap();
    }
    let messages = discord.channel_messages();
    assert_eq!(messages.len(), 1, "one hint, only in the person's thread");
    assert_eq!(messages[0].channel_id.0, "thread-1");
    assert!(
        messages[0]
            .message
            .content
            .contains("Send the file or the link alone in a message that mentions <@99>."),
        "{}",
        messages[0].message.content
    );
}

/// A clock that a test moves forward.
struct StepClock(std::sync::atomic::AtomicI64);

impl swap_engine::Clock for StepClock {
    fn now(&self) -> i64 {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl StepClock {
    fn set(&self, at: i64) {
        self.0.store(at, std::sync::atomic::Ordering::SeqCst);
    }
}

const DAY: i64 = 24 * 60 * 60;

// D-122: the thread hint comes at most once a day.
// scenario: A thread message with no visible file gets one hint
#[tokio::test]
async fn the_thread_hint_comes_again_the_next_day() {
    let fixture = signup_open();
    FallbackThreadRepo::insert(fixture.db.conn(), EVENT, &user(0), "thread-1", T0).unwrap();
    let discord = Arc::new(FakeDiscord::new());
    let clock = Arc::new(StepClock(std::sync::atomic::AtomicI64::new(T5)));
    let service = InboundService::new(
        Arc::new(Mutex::new(fixture.db)),
        fixture.store,
        Arc::new(PassthroughPreparer),
        discord.clone(),
        Arc::new(FakeAttachmentFetcher::new()),
        clock.clone(),
    );
    for (at, id) in [(T5, "m-1"), (T5 + DAY - 1, "m-2"), (T5 + DAY, "m-3")] {
        clock.set(at);
        service
            .process(InboundEvent::ThreadMessage {
                user_id: DiscordUserId::new(user(0)),
                channel_id: DiscordChannelId::new("thread-1"),
                message_id: MessageId::new(id),
            })
            .await
            .unwrap();
    }
    assert_eq!(discord.channel_messages().len(), 2);
}

// D-122: a DM with text and no file gets one hint a day.
// scenario: A text DM gets one hint a day
#[tokio::test]
async fn a_text_dm_gets_one_hint_a_day() {
    let fixture = signup_open();
    let discord = Arc::new(FakeDiscord::new());
    let clock = Arc::new(StepClock(std::sync::atomic::AtomicI64::new(T5)));
    let service = InboundService::new(
        Arc::new(Mutex::new(fixture.db)),
        fixture.store,
        Arc::new(PassthroughPreparer),
        discord.clone(),
        Arc::new(FakeAttachmentFetcher::new()),
        clock.clone(),
    );
    command(&service, "user-09", SlashCommand::Join).await;
    for (at, id) in [(T5, "m-1"), (T5 + 60, "m-2"), (T5 + DAY, "m-3")] {
        clock.set(at);
        service
            .process(InboundEvent::DmText {
                user_id: DiscordUserId::new("user-09"),
                channel_id: DiscordChannelId::new("dm-9"),
                message_id: MessageId::new(id),
            })
            .await
            .unwrap();
        service.drain_pending().await.unwrap();
    }
    let hints = discord
        .sent_dms()
        .into_iter()
        .filter(|sent| {
            sent.message
                .content
                .ends_with(swap_engine::copy::DM_TEXT_HINT)
        })
        .count();
    assert_eq!(hints, 2, "one hint on each day");
}

// ---------------------------------------------------------------------------
// D-086: no command takes an option. Buttons, steps, and one-field modals
// carry every choice.

async fn press(service: &InboundService, user_id: &str, custom_id: &str) {
    service
        .process(InboundEvent::Button {
            interaction: InteractionRef::new("b-1", "token"),
            user_id: DiscordUserId::new(user_id),
            guild_id: None,
            custom_id: swap_discord::CustomId::parse(custom_id).unwrap(),
        })
        .await
        .unwrap();
}

fn last_reply(discord: &FakeDiscord) -> swap_discord::InteractionReply {
    discord.ephemeral_replies().last().unwrap().reply.clone()
}

fn last_dm_message(discord: &FakeDiscord, user_id: &str) -> swap_discord::OutboundMessage {
    discord
        .sent_dms()
        .into_iter()
        .rfind(|sent| sent.user_id.0 == user_id)
        .map(|sent| sent.message)
        .expect("the bot answers in a DM")
}

/// The DM to a user whose text starts with `start`. The outbox can deliver
/// earlier prompts in the same drain, so the last DM is not always the answer.
fn dm_starting(discord: &FakeDiscord, user_id: &str, start: &str) -> swap_discord::OutboundMessage {
    // Every participant DM names the event first (MSW-251).
    let named = format!("Test Swap: {start}");
    discord
        .sent_dms()
        .into_iter()
        .rfind(|sent| {
            sent.user_id.0 == user_id
                && (sent.message.content.starts_with(start)
                    || sent.message.content.starts_with(&named))
        })
        .map(|sent| sent.message)
        .unwrap_or_else(|| panic!("no DM starting with {start}"))
}

fn button<'a>(buttons: &'a [swap_discord::Button], label: &str) -> &'a swap_discord::Button {
    buttons
        .iter()
        .find(|button| button.label == label)
        .unwrap_or_else(|| panic!("no {label} button in {buttons:?}"))
}

fn labels(buttons: &[swap_discord::Button]) -> Vec<String> {
    buttons.iter().map(|button| button.label.clone()).collect()
}

/// A strict classic event with 4 exchange rounds in signup, no participant.
fn signup_open() -> Fixture {
    signup_open_with(EventSettings {
        rounds: Some(4),
        host_timezone: Some("Europe/Berlin".to_string()),
        ..EventSettings::default()
    })
}

/// A flexible event with 20 rounds. The picker offers 1 to 20 here.
fn signup_open_flexible() -> Fixture {
    signup_open_with(EventSettings {
        rounds: Some(20),
        handoff_policy: Some("Flexible".to_string()),
        ..EventSettings::default()
    })
}

fn signup_open_with(settings: EventSettings) -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    create_event_with_secret(&db, EVENT, "Test Swap", 42, &settings, Some(SECRET), T0).unwrap();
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
    swap_db::MetaRepo::set(db.conn(), "host.current_event", EVENT).unwrap();
    Fixture {
        db,
        store,
        _directory: directory,
    }
}

// R4 participant S1: /swap join after a seed says the seed is in and that a
// new file replaces it before the deadline. Round 1 is running, so it never
// says "Wait for the host to start".
// scenario: Join after a seed names the replace window
#[tokio::test]
async fn join_after_a_seed_names_the_replace_window() {
    let fixture = signup_open();
    join_with_seed(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: &user(0),
            display_name: "User 0",
            timezone: "UTC",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &seed_bytes(0),
        },
        T0,
    )
    .unwrap();
    let (service, discord, _db, _directory) = service(fixture);
    command(&service, &user(0), SlashCommand::Join).await;
    let join = last_dm_message(&discord, &user(0));
    assert!(
        join.content.contains(&format!(
            "Your seed is in. A new file before <t:{}:f> replaces it.",
            T0 + 1_000_000
        )),
        "{}",
        join.content
    );
    assert!(
        join.content.contains("Round 1 is open."),
        "{}",
        join.content
    );
    assert!(
        join.content
            .contains("/swap status in the event server shows your turns."),
        "{}",
        join.content
    );
    assert!(
        !join.content.contains("Wait for the host to start"),
        "{}",
        join.content
    );
}

fn participant(db: &Arc<Mutex<Db>>, user_id: &str) -> swap_db::ParticipantRecord {
    let db = db.lock().unwrap();
    swap_db::ParticipantRepo::get(db.conn(), EVENT, user_id)
        .unwrap()
        .unwrap()
}

fn claim_cap_audits(db: &Arc<Mutex<Db>>) -> usize {
    let db = db.lock().unwrap();
    swap_db::AuditRepo::list_for_event(db.conn(), EVENT)
        .unwrap()
        .iter()
        .filter(|entry| entry.action == "Claim cap set")
        .count()
}

/// The last answer to a component press: an in-place edit, else a new
/// visible message, else an ephemeral reply.
fn last_answer(discord: &FakeDiscord) -> swap_discord::OutboundMessage {
    if let Some(update) = discord.updates().last() {
        return update.message.clone();
    }
    let reply = match discord.visible_replies().last() {
        Some(visible) => visible.reply.clone(),
        None => discord.ephemeral_replies().last().unwrap().reply.clone(),
    };
    swap_discord::OutboundMessage {
        content: reply.content,
        buttons: reply.buttons,
        selects: reply.selects,
        nonce: None,
    }
}

async fn press_select(service: &InboundService, user_id: &str, custom_id: &str, value: &str) {
    service
        .process(InboundEvent::SelectMenu {
            interaction: InteractionRef::new("s-1", "token"),
            user_id: DiscordUserId::new(user_id),
            guild_id: None,
            custom_id: swap_discord::CustomId::parse(custom_id).unwrap(),
            values: vec![value.to_string()],
        })
        .await
        .unwrap();
}

async fn press_modal(
    service: &InboundService,
    user_id: &str,
    custom_id: &str,
    field: &str,
    value: &str,
) {
    let mut fields = std::collections::BTreeMap::new();
    fields.insert(field.to_string(), value.to_string());
    service
        .process(InboundEvent::ModalSubmit {
            interaction: InteractionRef::new("mo-1", "token"),
            user_id: DiscordUserId::new(user_id),
            guild_id: None,
            custom_id: swap_discord::CustomId::parse(custom_id).unwrap(),
            fields,
        })
        .await
        .unwrap();
}

// scenario: A member who presses nothing keeps the maximum

// Join and status answer a person after the seed round closes.
#[tokio::test]
async fn join_after_the_seed_round_closes_names_the_seed_and_the_host_step() {
    let (service, discord, db, _directory) = service(signup_open());
    for index in 0..3 {
        let user_id = user(index);
        join_with_seed(
            &db.lock().unwrap(),
            &BlobStore::new(tempfile::tempdir().unwrap().path().join("blobs")),
            &PassthroughPreparer,
            &JoinRequest {
                event_id: EVENT,
                user_id: &user_id,
                display_name: &format!("User {index}"),
                timezone: "Europe/Stockholm",
                max_handoffs: 20,
                filename: "seed.it",
                bytes: &seed_bytes(index as u8),
            },
            T0,
        )
        .unwrap();
    }
    lock_roster(&db.lock().unwrap(), EVENT, T1).unwrap();

    command(&service, &user(0), SlashCommand::Join).await;
    let join = last_dm_message(&discord, &user(0));
    assert!(
        join.content.contains("Your seed is in."),
        "{}",
        join.content
    );
    assert!(
        join.content.contains("The host is building the schedule"),
        "{}",
        join.content
    );
    assert!(
        !join.content.contains("no signup event open"),
        "{}",
        join.content
    );

    command(&service, &user(0), SlashCommand::Status).await;
    let status = last_dm_message(&discord, &user(0));
    assert!(
        status.content.contains("Your seed is in."),
        "{}",
        status.content
    );
    assert!(
        !status.content.contains("No track is yours now"),
        "{}",
        status.content
    );
}

// scenario: The join DM states the maximum and offers a lower limit
#[tokio::test]
async fn the_join_asks_nothing_and_offers_one_limit_change() {
    let (service, discord, _db, _directory) = service(signup_open_with(EventSettings {
        rounds: Some(4),
        handoff_policy: Some("Flexible".to_string()),
        ..EventSettings::default()
    }));
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    let join = last_dm_message(&discord, user_id);
    assert!(
        join.content.starts_with("Test Swap: You're in."),
        "{}",
        join.content
    );
    assert!(
        join.content.contains(
            "You will edit up to 4 tracks. Press Change limit to change that until Round 1 closes.",
        ),
        "{}",
        join.content
    );
    // The default event takes module and audio files. The seed line names
    // the accepted formats instead of saying "one tracker module".
    assert!(
        join.content.contains("one track you made ("),
        "{}",
        join.content
    );
    assert!(join.content.contains(".wav"), "{}", join.content);
    assert!(join.content.contains("or .mp3"), "{}", join.content);
    assert!(join.content.contains("up to 20 MB"), "{}", join.content);
    assert!(!join.content.contains("lowest is"), "{}", join.content);
    assert!(
        !join.content.contains("How many tracks"),
        "{}",
        join.content
    );
    assert_eq!(labels(&join.buttons), ["Change limit"]);
    assert_eq!(
        button(&join.buttons, "Change limit").style,
        swap_discord::ButtonStyle::Secondary
    );
    assert!(join.selects.is_empty());

    press(
        &service,
        user_id,
        &button(&join.buttons, "Change limit").custom_id,
    )
    .await;
    let picker = last_answer(&discord);
    assert_eq!(picker_values(&picker), ["1", "2", "3", "4"]);
}
// The join DM is one message: the seed deadline, who starts the swap, and the
// three rules (D-104). The bot does not promise a start time, because the host
// closes joining (invariant 5: no silent auto-advance).
#[tokio::test]
async fn the_join_dm_names_the_seed_deadline_and_the_three_rules() {
    let (service, discord, _db, _directory) = service(signup_open());
    command(&service, "user-09", SlashCommand::Join).await;
    service.drain_pending().await.unwrap();
    let join = last_dm_message(&discord, "user-09").content;
    let due = T0 + 1_000_000;
    // R7 participant S12: the pack owns the seed ask, so the join points at
    // it instead of asking for the seed twice.
    assert!(
        join.contains(&format!(
            "Use it to make your first track, and send it before <t:{due}:f>."
        )),
        "{join}"
    );
    assert!(
        join.contains(swap_engine::copy::what_happens_next(false)),
        "{join}"
    );
    assert!(!join.contains("The swap starts <t:"), "{join}");
    assert!(
        join.contains(
            "Your starter pack is in a separate message in this chat. It tells you what to make."
        ),
        "{join}"
    );
    assert!(
        join.contains(swap_engine::copy::join_rules(false)),
        "{join}"
    );
    assert!(!join.contains("A second account"), "{join}");
}

// scenario: The lower limit picker lists every cap up to the maximum
// scenario: The join bounds follow the editing rounds

// TODO(scenario): map "The join names the same bound as the picker" after
// approval.
#[tokio::test]
async fn the_join_names_the_same_bounds_as_the_picker() {
    // A strict 4-round event: 4 to 4. There is nothing to change, so the
    // join names the cap and offers no control.
    {
        let (service, discord, _db, _directory) = service(signup_open());
        command(&service, "user-09", SlashCommand::Join).await;
        let join = last_dm_message(&discord, "user-09");
        assert!(
            join.content
                .contains("You will edit up to 4 tracks. The host sets this number."),
            "{}",
            join.content
        );
        assert!(
            !join.content.contains("You can change that"),
            "{}",
            join.content
        );
        assert!(
            join.buttons
                .iter()
                .all(|button| button.label != "Change limit")
        );
    }

    // A flexible 12-round event: 1 to 12.
    {
        let (service, discord, _db, _directory) = service(signup_open_with(EventSettings {
            rounds: Some(12),
            handoff_policy: Some("Flexible".to_string()),
            ..EventSettings::default()
        }));
        command(&service, "user-09", SlashCommand::Join).await;
        let join = last_dm_message(&discord, "user-09");
        assert!(
            join.content.contains(
                "You will edit up to 12 tracks. Press Change limit to change that until Round 1 closes."
            ),
            "{}",
            join.content
        );
        press(
            &service,
            "user-09",
            &button(&join.buttons, "Change limit").custom_id,
        )
        .await;
        let picker = last_answer(&discord);
        let values = picker_values(&picker);
        assert_eq!(values.first().map(String::as_str), Some("1"));
        assert_eq!(values.last().map(String::as_str), Some("12"));
    }
}

#[tokio::test]
async fn the_claim_cap_answer_keeps_the_join_message() {
    let (service, discord, db, _directory) = service(signup_open_with(EventSettings {
        rounds: Some(4),
        handoff_policy: Some("Flexible".to_string()),
        ..EventSettings::default()
    }));
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    let join = last_dm_message(&discord, user_id);
    assert!(join.content.starts_with("Test Swap: You're in."));

    let open = button(&join.buttons, "Change limit").custom_id.clone();
    press(&service, user_id, &open).await;
    assert!(
        discord.updates().is_empty(),
        "the picker is a new message, not an edit of the join message"
    );
    let picker = last_answer(&discord);
    assert!(picker.content.contains("How many tracks will you edit?"));

    let value = button(&picker.buttons, "4").custom_id.clone();
    press(&service, user_id, &value).await;
    assert_eq!(
        last_answer(&discord).content,
        "You will edit at most 4 tracks. Send one track file in this chat when you are ready."
    );
    assert_eq!(participant(&db, user_id).max_handoffs, 4);
    assert!(
        discord
            .sent_dms()
            .iter()
            .any(|sent| sent.user_id.0 == user_id
                && sent.message.content.starts_with("Test Swap: You're in.")),
        "the join message stays as the record"
    );
    assert!(
        discord
            .updates()
            .iter()
            .all(|update| !update.message.content.contains("You're in.")),
        "no edit removes the join message"
    );
}
// scenario: A reconnect does not send the starter pack twice

/// A person who joins twice, and a bot that restarts, get one starter pack.
#[tokio::test]
async fn a_reconnect_does_not_send_the_starter_pack_twice() {
    let fixture = signup_open();
    let store = fixture.store.clone();
    let discord = Arc::new(FakeDiscord::new());
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db.clone(),
        store.clone(),
        Arc::new(PassthroughPreparer),
        discord.clone(),
        Arc::new(FakeAttachmentFetcher::new()),
        Arc::new(FixedClock(T5)),
    );
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    assert_eq!(discord.sent_files().len(), 1, "the join sends one pack");

    command(&service, user_id, SlashCommand::Join).await;
    assert_eq!(
        discord.sent_files().len(),
        1,
        "a second join sends no second pack"
    );

    let restarted = InboundService::new(
        db,
        store,
        Arc::new(PassthroughPreparer),
        discord.clone(),
        Arc::new(FakeAttachmentFetcher::new()),
        Arc::new(FixedClock(T5 + 10_000)),
    );
    restarted.mark_backfill_pending();
    restarted.retry_backfill().await.unwrap();
    restarted.drain_pending().await.unwrap();
    assert_eq!(
        discord.sent_files().len(),
        1,
        "a restart sends no second pack"
    );
}

#[tokio::test]
async fn the_join_names_the_payload_upload_limit() {
    let (service, discord, _db, _directory) = service(signup_open());
    let user_id = "user-09";
    service
        .process(InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i-1", "token")
                .with_attachment_size_limit(10 * 1024 * 1024),
            user_id: DiscordUserId::new(user_id),
            guild_id: None,
            author_name: None,
            command: SlashCommand::Join,
            options: Default::default(),
        })
        .await
        .unwrap();
    service.drain_pending().await.unwrap();
    let join = last_dm_message(&discord, user_id);
    assert!(join.content.contains("up to 10 MB"), "{}", join.content);
}

/// Every value that the picker offers, from the select or the buttons.
fn picker_values(message: &swap_discord::OutboundMessage) -> Vec<String> {
    if let Some(select) = message.selects.first() {
        return select
            .options
            .iter()
            .map(|option| option.label.clone())
            .collect();
    }
    message
        .buttons
        .iter()
        .map(|choice| choice.label.clone())
        .filter(|label| label != "Other number…")
        .collect()
}

#[test]
fn the_lower_limit_starts_at_the_minimum_that_fills_the_schedule() {
    use swap_engine::Mode;
    use swap_engine::preferences::{limit_picker, maximum_tracks, minimum_tracks};

    let strict = EventSettings {
        rounds: Some(4),
        ..EventSettings::default()
    };
    let flexible = EventSettings {
        rounds: Some(4),
        handoff_policy: Some("Flexible".to_string()),
        ..EventSettings::default()
    };
    let asynchronous = EventSettings {
        mode: Mode::Queue,
        rounds: Some(4),
        ..EventSettings::default()
    };
    for settings in [strict, flexible, asynchronous] {
        let minimum = minimum_tracks(&settings);
        let maximum = maximum_tracks(&settings);
        assert_eq!(maximum, 4, "the event has 4 rounds");
        let (buttons, selects) = limit_picker(EVENT, "user-09", minimum, maximum);
        let message = swap_discord::OutboundMessage {
            selects,
            nonce: None,
            content: String::new(),
            buttons,
        };
        let values = picker_values(&message);
        assert_eq!(
            values.first().map(String::as_str),
            Some(minimum.to_string().as_str()),
            "the lowest offer is the derived minimum"
        );
    }
}

#[tokio::test]
async fn the_lower_limit_picker_offers_no_value_that_breaks_coverage() {
    let (service, discord, _db, _directory) = service(signup_open_with(EventSettings {
        rounds: Some(4),
        handoff_policy: Some("Flexible".to_string()),
        ..EventSettings::default()
    }));
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    let open = button(&last_dm_message(&discord, user_id).buttons, "Change limit")
        .custom_id
        .clone();
    press(&service, user_id, &open).await;
    let picker = last_answer(&discord);
    assert!(
        picker.content.contains("Pick a number from 1 to 4."),
        "{}",
        picker.content
    );
    assert_eq!(picker_values(&picker), ["1", "2", "3", "4"]);
}
// scenario: A picker choice sets the claim cap one time

#[tokio::test]
async fn a_select_sets_the_claim_cap_and_says_at_most() {
    let (service, discord, db, _directory) = service(signup_open_flexible());
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    let open = button(&last_dm_message(&discord, user_id).buttons, "Change limit")
        .custom_id
        .clone();
    press(&service, user_id, &open).await;
    let picker = last_answer(&discord);
    let select = picker.selects[0].custom_id.clone();
    press_select(&service, user_id, &select, "6").await;
    assert_eq!(
        last_answer(&discord).content,
        "You will edit at most 6 tracks. Send one track file in this chat when you are ready."
    );
    assert_eq!(participant(&db, user_id).max_handoffs, 6);
    assert_eq!(claim_cap_audits(&db), 1);
}
// scenario: The other number form sets the claim cap one time

#[tokio::test]
async fn other_number_opens_a_modal_and_sets_the_claim_cap() {
    let (service, discord, db, _directory) = service(signup_open_flexible());
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    let open = button(&last_dm_message(&discord, user_id).buttons, "Change limit")
        .custom_id
        .clone();
    press(&service, user_id, &open).await;
    let other = button(&last_answer(&discord).buttons, "Other number…")
        .custom_id
        .clone();
    press(&service, user_id, &other).await;
    let modal = discord.modals().pop().expect("the bot opens a modal");
    assert!(modal.modal.numeric);
    assert_eq!(modal.modal.field_id, swap_engine::preferences::LIMIT_FIELD);
    press_modal(
        &service,
        user_id,
        &other,
        swap_engine::preferences::LIMIT_FIELD,
        "7",
    )
    .await;
    assert_eq!(
        last_answer(&discord).content,
        "You will edit at most 7 tracks. Send one track file in this chat when you are ready."
    );
    assert_eq!(participant(&db, user_id).max_handoffs, 7);
}
// scenario: The claim cap form refuses text

#[tokio::test]
async fn a_bad_limit_shows_one_validation_message() {
    let (service, discord, db, _directory) = service(signup_open_with(EventSettings {
        rounds: Some(4),
        handoff_policy: Some("Flexible".to_string()),
        ..EventSettings::default()
    }));
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    let open = button(&last_dm_message(&discord, user_id).buttons, "Change limit")
        .custom_id
        .clone();
    press(&service, user_id, &open).await;
    let other = button(&last_answer(&discord).buttons, "Other number…")
        .custom_id
        .clone();
    press_modal(
        &service,
        user_id,
        &other,
        swap_engine::preferences::LIMIT_FIELD,
        "99",
    )
    .await;
    let answer = last_answer(&discord);
    assert_eq!(
        answer.content,
        "Pick a whole number from 1 to 4.\n\nSend one track file in this chat when you are ready. You now edit up to 4 tracks. How many tracks will you edit? Pick a number from 1 to 4."
    );
    assert_eq!(participant(&db, user_id).max_handoffs, 4);
}
// scenario: The claim cap form refuses a number above the maximum

#[tokio::test]
async fn a_limit_below_the_minimum_is_refused_with_the_reason() {
    let (service, discord, db, _directory) = service(signup_open_with(EventSettings {
        rounds: Some(4),
        handoff_policy: Some("Flexible".to_string()),
        ..EventSettings::default()
    }));
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    let open = button(&last_dm_message(&discord, user_id).buttons, "Change limit")
        .custom_id
        .clone();
    press(&service, user_id, &open).await;
    let other = button(&last_answer(&discord).buttons, "Other number…")
        .custom_id
        .clone();
    press_modal(
        &service,
        user_id,
        &other,
        swap_engine::preferences::LIMIT_FIELD,
        "0",
    )
    .await;
    let answer = last_answer(&discord);
    assert!(
        answer.content.contains("Pick a whole number from 1 to 4."),
        "{}",
        answer.content
    );
    assert_eq!(participant(&db, user_id).max_handoffs, 4);
}

#[tokio::test]
async fn the_lower_limit_menu_uses_buttons_for_a_small_range() {
    let (service, discord, _db, _directory) = service(signup_open_with(EventSettings {
        rounds: Some(5),
        handoff_policy: Some("Flexible".to_string()),
        ..EventSettings::default()
    }));
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    let open = button(&last_dm_message(&discord, user_id).buttons, "Change limit")
        .custom_id
        .clone();
    press(&service, user_id, &open).await;
    let picker = last_answer(&discord);
    assert!(picker.selects.is_empty());
    assert_eq!(
        labels(&picker.buttons),
        ["1", "2", "3", "4", "5", "Other number…"]
    );
}
// D-117: an old timezone button answers once and changes nothing.
// scenario: An old timezone button changes nothing
#[tokio::test]
async fn an_old_timezone_button_says_the_bot_needs_no_timezone() {
    let (service, discord, db, _directory) = service(signup_open());
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    let before = participant(&db, user_id).timezone;
    let old = swap_discord::CustomId::new(
        EVENT,
        swap_discord::Action::Region,
        Some(format!("{user_id}_")),
    )
    .unwrap();
    press(&service, user_id, &old.to_string()).await;
    assert_eq!(
        last_reply(&discord).content,
        swap_engine::copy::TIMEZONE_GONE
    );
    assert_eq!(participant(&db, user_id).timezone, before);
}

fn queue_signup() -> Fixture {
    signup_open_with(EventSettings {
        mode: swap_engine::Mode::Queue,
        ..EventSettings::default()
    })
}

// scenario: A queue join skips the claim cap step
#[tokio::test]
async fn an_queue_join_asks_nothing_and_names_the_host() {
    let (service, discord, _db, _directory) = service(queue_signup());
    command(&service, "user-09", SlashCommand::Join).await;
    let join = last_dm_message(&discord, "user-09");
    assert!(join.buttons.is_empty(), "{}", join.content);
    assert!(
        join.content.contains(
            "The host can set a cap on the tracks you claim. Until then, it follows the tracks in the event."
        ),
        "{}",
        join.content
    );
}

// scenario: A queue join names the real claim cap
#[tokio::test]
async fn a_queue_join_names_the_claim_cap() {
    let fixture = signup_open_with(EventSettings {
        mode: swap_engine::Mode::Queue,
        queue_claims_per_participant: Some(2),
        ..EventSettings::default()
    });
    let (service, discord, _db, _directory) = service(fixture);
    command(&service, "user-09", SlashCommand::Join).await;
    let join = last_dm_message(&discord, "user-09");
    assert!(
        join.content.contains("You will edit up to 2 tracks."),
        "{}",
        join.content
    );
}

// scenario: A removed person reads the removal truth and is not offered a restore
#[tokio::test]
async fn a_removed_person_reads_the_removal_truth() {
    let fixture = started();
    remove_event(&fixture.db, EVENT, &user(0), RemoveReason::Other, T3 + 10).unwrap();
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    let discord = Arc::new(FakeDiscord::new());
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db.clone(),
        fixture.store,
        Arc::new(PassthroughPreparer),
        discord.clone(),
        fetcher.clone(),
        Arc::new(FixedClock(T5)),
    );
    command(&service, &user(0), SlashCommand::Join).await;
    let join = last_dm(&discord, &user(0));
    assert!(join.contains("removed you"), "{join}");
    assert!(join.contains("Only the host can add you back"), "{join}");
    assert!(!join.contains("You left"), "{join}");

    // A file from the removed person keeps nothing and offers no restore ask.
    let bytes = seed_bytes(90);
    let url = "https://cdn.example/removed.it";
    fetcher.add(url, &bytes);
    service
        .process(InboundEvent::DmAttachment {
            user_id: DiscordUserId::new(user(0)),
            channel_id: DiscordChannelId::new("dm"),
            message_id: MessageId::new("m-removed"),
            author_name: Some("User 0".to_string()),
            author_handle: Some("user0".to_string()),
            attachment: DmAttachment {
                id: "a-removed".to_string(),
                filename: "edit.it".to_string(),
                size: bytes.len() as u64,
                url: url.to_string(),
            },
        })
        .await
        .unwrap();
    service.drain_pending().await.unwrap();
    let file = last_dm(&discord, &user(0));
    assert!(file.contains("did not keep this file"), "{file}");
    assert!(file.contains("Only the host can add you back"), "{file}");
    assert!(!file.contains("You left"), "{file}");
}

// scenario: A person who joins by file still gets the starter pack once
#[tokio::test]
async fn a_join_by_file_gets_the_starter_pack_once() {
    let fixture = signup_open();
    let bytes = seed_bytes(7);
    let url = "https://cdn.example/file-join.it";
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    fetcher.add(url, &bytes);
    let discord = Arc::new(FakeDiscord::new());
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db.clone(),
        fixture.store,
        Arc::new(PassthroughPreparer),
        discord.clone(),
        fetcher,
        Arc::new(FixedClock(T5)),
    );
    let user_id = "user-09";
    service
        .process(InboundEvent::DmAttachment {
            user_id: DiscordUserId::new(user_id),
            channel_id: DiscordChannelId::new("dm"),
            message_id: MessageId::new("m-file-join"),
            author_name: Some("User 9".to_string()),
            author_handle: Some("user9".to_string()),
            attachment: DmAttachment {
                id: "a-file-join".to_string(),
                filename: "seed.it".to_string(),
                size: bytes.len() as u64,
                url: url.to_string(),
            },
        })
        .await
        .unwrap();
    service.drain_pending().await.unwrap();
    assert_eq!(
        discord.sent_files().len(),
        1,
        "the file join sends the starter pack"
    );
    {
        let db = db.lock().unwrap();
        let participant = swap_db::ParticipantRepo::get(db.conn(), EVENT, user_id)
            .unwrap()
            .expect("the file join creates the person");
        assert_eq!(participant.membership, swap_core::Membership::Seeded);
    }
    command(&service, user_id, SlashCommand::Join).await;
    assert_eq!(
        discord.sent_files().len(),
        1,
        "a later join sends no second pack"
    );
}

// TODO(scenario): The join DM discloses the open schedule (participant review, proposal pending approval)
#[tokio::test]
async fn the_join_dm_discloses_the_open_schedule() {
    let fixture = signup_open_with(EventSettings {
        rounds: Some(4),
        schedule_visibility: Some("Open".to_string()),
        ..EventSettings::default()
    });
    let (service, discord, _db, _directory) = service(fixture);
    command(&service, "user-09", SlashCommand::Join).await;
    let join = dm_starting(&discord, "user-09", "Test Swap: You're in").content;
    assert!(!join.contains("stay secret"), "{join}");
    assert!(
        join.contains(
            "Three rules: this event uses the open schedule, so everyone can see who edits each track and can work out who made what."
        ),
        "{join}"
    );
}

// scenario: The status command offers to change the choices
#[tokio::test]
async fn status_offers_both_changes_before_the_signups_close() {
    let (service, discord, _db, _directory) = service(signup_open_flexible());
    command(&service, "user-09", SlashCommand::Join).await;
    command(&service, "user-09", SlashCommand::Status).await;
    let status = last_dm_message(&discord, "user-09");
    assert!(
        status.content.starts_with("Test Swap: "),
        "{}",
        status.content
    );
    assert_eq!(labels(&status.buttons), ["Change limit"]);
    press(
        &service,
        "user-09",
        &button(&status.buttons, "Change limit").custom_id,
    )
    .await;
    let picker = last_answer(&discord);
    assert_eq!(picker.selects.len(), 1);
    assert_eq!(picker.buttons.len(), 1, "Other number…");
}

// After the signups close or in the queue, the status DM has no button.
// scenario: The status command offers no change after the signups close
#[tokio::test]
async fn status_offers_no_change_after_close_or_in_the_queue() {
    let (svc, discord, _db, _directory) = service(started());
    command(&svc, &user(0), SlashCommand::Status).await;
    assert_eq!(
        labels(&dm_starting(&discord, &user(0), "Test Swap: You have edited").buttons),
        Vec::<String>::new()
    );

    let (service, discord, _db, _directory) = service(queue_signup());
    command(&service, "user-09", SlashCommand::Join).await;
    command(&service, "user-09", SlashCommand::Status).await;
    assert_eq!(
        labels(&last_dm_message(&discord, "user-09").buttons),
        Vec::<String>::new()
    );
}
// R3 S7: the status seed line names the deadline as D-116 does.
// scenario: Queue mode names joining, never Round 1
#[tokio::test]
async fn the_status_seed_line_names_the_first_deadline() {
    for (settings, expected) in [
        (EventSettings::default(), "The Round 1 deadline passed."),
        (
            EventSettings {
                mode: swap_engine::Mode::Queue,
                ..EventSettings::default()
            },
            "The joining deadline passed.",
        ),
    ] {
        let fixture = signup_open_with(settings);
        fixture
            .db
            .conn()
            .execute(
                "UPDATE event_rounds SET deadline_at = ?1 WHERE event_id = ?2 AND round_no = 1",
                rusqlite::params![T1, EVENT],
            )
            .unwrap();
        let (service, discord, _db, _directory) = service(fixture);
        command(&service, "user-09", SlashCommand::Join).await;
        command(&service, "user-09", SlashCommand::Status).await;
        let status = last_dm_message(&discord, "user-09").content;
        assert!(status.contains(expected), "{status}");
        assert!(!status.contains("seed deadline"), "{status}");
    }
}

// R3 S2: an edit far up the chat looks like no answer, so every status
// command sends a new message and retires the old one.
// scenario: The second status command sends a new status message
#[tokio::test]
async fn the_second_status_command_sends_a_new_message() {
    let (service, discord, _db, _directory) = service(signup_open());
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    command(&service, user_id, SlashCommand::Status).await;
    let first = discord
        .sent_dms()
        .into_iter()
        .filter(|sent| sent.user_id.0 == user_id)
        .collect::<Vec<_>>();
    command(&service, user_id, SlashCommand::Status).await;
    let after = discord
        .sent_dms()
        .into_iter()
        .filter(|sent| sent.user_id.0 == user_id)
        .collect::<Vec<_>>();
    assert_eq!(after.len(), first.len() + 1, "the second status is new");
    assert_eq!(
        after.last().unwrap().message.content,
        first.last().unwrap().message.content
    );
    let edits = discord.edits();
    assert_eq!(edits.len(), 1, "{edits:?}");
    assert_eq!(
        edits[0].message.content,
        "Test Swap: See the newer status below."
    );
    assert!(edits[0].message.buttons.is_empty());
}

// scenario: An old limit button does nothing after the signups close
#[tokio::test]
async fn an_old_limit_button_does_nothing_after_close() {
    let fixture = signup_open_with(EventSettings {
        rounds: Some(4),
        handoff_policy: Some("Flexible".to_string()),
        ..EventSettings::default()
    });
    let (service, discord, db, _directory) = service(fixture);
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    // The join no longer carries Keep maximum; an old message still can.
    let keep = swap_discord::CustomId::new(
        EVENT,
        swap_discord::Action::Tracks,
        Some("user-09_keep".to_string()),
    )
    .unwrap()
    .to_string();
    command(&service, user_id, SlashCommand::Status).await;
    let change = button(&last_dm_message(&discord, user_id).buttons, "Change limit")
        .custom_id
        .clone();
    {
        let db = db.lock().unwrap();
        db.conn()
            .execute("UPDATE events SET state = 'active' WHERE id = ?1", [EVENT])
            .unwrap();
    }
    for old in [&change, &keep] {
        press(&service, user_id, old).await;
        let answer = last_answer(&discord);
        assert_eq!(
            answer.content,
            "Joining is closed, so your track limit stays as it is."
        );
        assert!(answer.buttons.is_empty());
    }
    assert_eq!(participant(&db, user_id).max_handoffs, 4);
    assert_eq!(claim_cap_audits(&db), 0);
}
// scenario: An old offer button changes nothing

#[tokio::test]
async fn an_old_offer_button_answers_that_the_offer_ended() {
    let fixture = started();
    let (user_id, assignment_id, _track) = open(&fixture.db, 0)[0].clone();
    let (service, discord, db, _directory) = service(fixture);
    command(&service, &user_id, SlashCommand::Claim).await;
    let old_skip = swap_discord::CustomId::new(
        EVENT,
        swap_discord::Action::Skip,
        Some(assignment_id.clone()),
    )
    .unwrap();
    press(&service, &user_id, &old_skip.to_string()).await;
    // The old offer press is ephemeral; the claim's card edit is not.
    assert_eq!(
        discord.ephemeral_replies().last().unwrap().reply.content,
        "That offer ended; nothing changed."
    );
    let db = db.lock().unwrap();
    let turn = AssignmentRepo::get(db.conn(), &assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(turn.status, swap_core::AssignmentStatus::Claimed);
}

#[tokio::test]
async fn an_extension_button_edits_the_reminder_message() {
    let fixture = started_auto_extensions();
    let (user_id, assignment_id, _track) = open(&fixture.db, 0)[0].clone();
    let (service, discord, _db, _directory) = service(fixture);
    command(&service, &user_id, SlashCommand::Claim).await;
    let due_at = {
        let db = _db.lock().unwrap();
        AssignmentRepo::get(db.conn(), &assignment_id)
            .unwrap()
            .unwrap()
            .due_at
            .unwrap()
    };
    let before = discord.sent_dms().len();
    let extend = swap_discord::CustomId::new(
        EVENT,
        swap_discord::Action::Extend,
        Some(format!("1-{assignment_id}-{due_at}")),
    )
    .unwrap();
    press(&service, &user_id, &extend.to_string()).await;
    assert_eq!(discord.sent_dms().len(), before, "no new DM");
    let answer = last_answer(&discord);
    assert!(
        answer
            .content
            .starts_with("Your Round 2 track: 1 more hour."),
        "{}",
        answer.content
    );
}
// scenario: The pause confirmation states that an open offer survives

#[tokio::test]
async fn pause_says_an_open_offer_survives() {
    let fixture = started();
    let (user_id, _assignment_id, _track) = open(&fixture.db, 0)[0].clone();
    let (service, discord, _db, _directory) = service(fixture);
    command(&service, &user_id, SlashCommand::Pause).await;
    let text = dm_starting(&discord, &user_id, "Paused.").content;
    assert!(
        text.contains("Your open offer is still yours until"),
        "{text}"
    );
}

// scenario: The pause button asks first and names the turns it gives up
#[tokio::test]
async fn the_pause_button_asks_first_and_errors_read_plain() {
    let fixture = started();
    let (user_id, _assignment_id, _track) = open(&fixture.db, 0)[0].clone();
    let (service, discord, db, _directory) = service(fixture);
    let readiness = |db: &Arc<Mutex<Db>>| {
        let db = db.lock().unwrap();
        swap_db::ParticipantRepo::get(db.conn(), EVENT, &user_id)
            .unwrap()
            .unwrap()
            .readiness
    };
    let before = readiness(&db);
    press(&service, &user_id, &format!("swap:{EVENT}:pause:")).await;
    let ask = discord.ephemeral_replies().last().unwrap().reply.clone();
    assert!(ask.content.starts_with("Pause offers?"), "{}", ask.content);
    assert!(ask.content.contains("give up"), "{}", ask.content);
    assert_eq!(labels(&ask.buttons), ["Pause offers", "Keep offers coming"]);
    assert_eq!(readiness(&db), before, "one tap changes nothing");

    press(&service, &user_id, &ask.buttons[0].custom_id).await;
    assert_eq!(format!("{:?}", readiness(&db)), "Paused");

    // A press for an event that is gone reads plain, never engine text.
    press(&service, &user_id, "swap:evt-gone:pause_ok:").await;
    let error = discord
        .ephemeral_replies()
        .last()
        .unwrap()
        .reply
        .content
        .clone();
    assert_eq!(error, "This swap is not running now. Nothing changed.");
}

/// Final holders submit; returns the fixture, the final holder, and the track.
fn final_holder_with_prompt() -> (Fixture, String, String, Vec<Effect>) {
    let fixture = started();
    for (index, (user_id, assignment_id, _)) in open(&fixture.db, 0).iter().enumerate() {
        edit(&fixture, user_id, assignment_id, 120 + index as u8);
    }
    let (final_user, final_assignment, final_track) = open(&fixture.db, 1)[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &final_assignment,
        &final_user,
        T5,
    )
    .unwrap();
    let outcome = submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &final_user,
            filename: "edit.it",
            bytes: &seed_bytes(230),
        },
        T6,
    )
    .unwrap();
    (fixture, final_user, final_track, outcome.effects)
}

async fn send_title(service: &InboundService, user_id: &str, custom_id: &str, title: &str) {
    let mut fields = std::collections::BTreeMap::new();
    fields.insert("title".to_string(), title.to_string());
    service
        .process(InboundEvent::ModalSubmit {
            interaction: InteractionRef::new("m-1", "token"),
            user_id: DiscordUserId::new(user_id),
            guild_id: None,
            custom_id: swap_discord::CustomId::parse(custom_id).unwrap(),
            fields,
        })
        .await
        .unwrap();
}

fn titles(db: &Arc<Mutex<Db>>) -> Vec<swap_db::TrackTitleRecord> {
    let db = db.lock().unwrap();
    swap_db::TrackTitleRepo::list_for_event(db.conn(), EVENT).unwrap()
}

/// The prompt DM of the final holder and its "Name the track" custom id.
async fn title_prompt(effects: &[Effect], final_user: &str, final_track: &str) -> String {
    let discord = FakeDiscord::new();
    swap_engine::dispatch(&discord, effects).await;
    let prompt = last_dm_message(&discord, final_user);
    assert_eq!(
        prompt.content,
        "Your edit is the last one on your Round 3 track. Press Name the track to give it a title."
    );
    assert!(!prompt.content.contains(final_track));
    assert_eq!(labels(&prompt.buttons), ["Name the track", "Leave event"]);
    button(&prompt.buttons, "Name the track").custom_id.clone()
}

// scenario: The title button opens a form with one field
#[tokio::test]
async fn the_title_button_opens_a_one_field_form() {
    let (fixture, final_user, final_track, effects) = final_holder_with_prompt();
    let name = title_prompt(&effects, &final_user, &final_track).await;
    let (service, discord, db, _directory) = service(fixture);
    press(&service, &final_user, &name).await;
    let modals = discord.modals();
    assert_eq!(modals.len(), 1);
    let modal = &modals[0].modal;
    assert_eq!(modal.custom_id, name);
    assert_eq!(modal.field_id, "title");
    assert_eq!(modal.max_length, 80);

    // Another member cannot send the form of the final holder.
    send_title(&service, "user-99", &name, "Stolen").await;
    assert!(titles(&db).is_empty());

    for _ in 0..2 {
        send_title(&service, &final_user, &name, "Night Drive").await;
    }
    // One answer per send: the stranger's, then two for the final holder.
    assert_eq!(discord.ephemeral_replies().len(), 3);
    let titles = titles(&db);
    assert_eq!(titles.len(), 1);
    assert_eq!(titles[0].track_code, final_track);
    assert_eq!(titles[0].title, "Night Drive");
}

// scenario: An empty or too long title is refused
#[tokio::test]
async fn an_empty_or_too_long_title_is_refused_with_the_limit() {
    let (fixture, final_user, final_track, effects) = final_holder_with_prompt();
    let name = title_prompt(&effects, &final_user, &final_track).await;
    let (service, discord, db, _directory) = service(fixture);
    for title in ["   ", &"x".repeat(81)] {
        send_title(&service, &final_user, &name, title).await;
        assert_eq!(
            last_reply(&discord).content,
            "Use a title between 1 and 80 characters."
        );
    }
    assert!(titles(&db).is_empty());
}

// scenario: Only the final editor is asked to name the track
#[tokio::test]
async fn title_command_names_the_final_editors_waiting_track() {
    let fixture = started();
    for (index, (user_id, assignment_id, _)) in open(&fixture.db, 0).iter().enumerate() {
        edit(&fixture, user_id, assignment_id, 120 + index as u8);
    }
    let final_offers = open(&fixture.db, 1);
    for (index, (user_id, assignment_id, _)) in final_offers.iter().enumerate() {
        edit(&fixture, user_id, assignment_id, 200 + index as u8);
    }
    let user_id = final_offers[0].0.clone();
    let (service, discord, _db, _directory) = service(fixture);
    command(&service, &user_id, SlashCommand::Title).await;
    service.drain_pending().await.unwrap();
    let answer = dm_starting(
        &discord,
        &user_id,
        "You can name or rename your Round 3 track.",
    );
    assert_eq!(answer.buttons.len(), 1, "{answer:?}");
    assert_eq!(answer.buttons[0].label, "Name the track");
}

/// A started event where user(0) holds a claimed track.
async fn held_track() -> (
    InboundService,
    Arc<FakeDiscord>,
    Arc<Mutex<Db>>,
    tempfile::TempDir,
    String,
    String,
) {
    let fixture = started_auto_extensions();
    let (user_id, assignment_id, _) = open(&fixture.db, 0)[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T5,
    )
    .unwrap();
    let (service, discord, db, directory) = service(fixture);
    (service, discord, db, directory, user_id, assignment_id)
}

fn due_of(db: &Arc<Mutex<Db>>, assignment_id: &str) -> i64 {
    let db = db.lock().unwrap();
    AssignmentRepo::get(db.conn(), assignment_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap()
}

// A single allowed format is named; a list is not.
#[tokio::test]
async fn a_single_seed_format_is_named_in_the_join() {
    let (service, discord, _db, _directory) = service(signup_open_with(EventSettings {
        rounds: Some(4),
        allowed_extensions: vec!["it".to_string()],
        ..EventSettings::default()
    }));
    command(&service, "user-09", SlashCommand::Join).await;
    let join = last_dm_message(&discord, "user-09");
    assert!(
        join.content
            .contains("one track you made (.it, up to 20 MB)"),
        "{}",
        join.content
    );
}

// The hour buttons disappear when the two-extension budget is used up.
#[tokio::test]
async fn a_reminder_hides_the_extension_buttons_when_the_budget_is_used() {
    let fixture = started_auto_extensions();
    let (user_id, assignment_id, _) = open(&fixture.db, 0)[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T5,
    )
    .unwrap();
    request_extension(&fixture.db, EVENT, &user_id, 6, T4 + 10, true).unwrap();
    let pending = request_extension(&fixture.db, EVENT, &user_id, 6, T4 + 20, true).unwrap();
    decide_extension(
        &fixture.db,
        &pending.decision_id.unwrap(),
        true,
        "extra time",
        T4 + 30,
    )
    .unwrap();
    // The budget is spent: no hour button may appear.
    let due = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    let claimed_at = T5;
    let at = claimed_at + (due - claimed_at) * 55 / 100;
    swap_engine::tick_deadlines(&fixture.db, at).unwrap();
    let discord = FakeDiscord::new();
    swap_engine::dispatch_pending(&fixture.db, &fixture.store, &discord, at, 100)
        .await
        .unwrap();
    let reminder = dm_starting(&discord, &user_id, "No more extensions");
    assert_eq!(
        reminder.content,
        format!(
            "Test Swap: No more extensions for your Round 2 track. Send what you have before <t:{due}:f>."
        )
    );
    assert_eq!(labels(&reminder.buttons), ["Leave event"]);

    // The sentence arrives once, not again at 80% or 95%.
    let later = claimed_at + (due - claimed_at) * 95 / 100;
    swap_engine::tick_deadlines(&fixture.db, later).unwrap();
    let discord = FakeDiscord::new();
    swap_engine::dispatch_pending(&fixture.db, &fixture.store, &discord, later, 100)
        .await
        .unwrap();
    assert!(
        discord
            .sent_dms()
            .iter()
            .all(|sent| !sent.message.content.starts_with("No more extensions")),
        "the no-more sentence arrived twice"
    );
}

// A press that arrives after the budget is spent gets the same sentence.
#[tokio::test]
async fn a_stale_extension_press_is_refused_with_the_same_sentence() {
    let (service, discord, db, _directory, user_id, assignment_id) = held_track().await;
    let (_, due) = {
        let db = db.lock().unwrap();
        DeadlineRepo::ensure(db.conn(), &assignment_id).unwrap();
        DeadlineRepo::increment_extension(db.conn(), &assignment_id).unwrap();
        DeadlineRepo::increment_extension(db.conn(), &assignment_id).unwrap();
        let turn = AssignmentRepo::get(db.conn(), &assignment_id)
            .unwrap()
            .unwrap();
        (turn.track_code, turn.due_at.unwrap())
    };
    let stale = swap_discord::CustomId::new(
        EVENT,
        swap_discord::Action::Extend,
        Some(format!("6-{assignment_id}-{due}")),
    )
    .unwrap();
    press(&service, &user_id, &stale.to_string()).await;
    assert_eq!(
        last_answer(&discord).content,
        format!(
            "No more extensions for your Round 2 track. Send what you have before <t:{due}:f>."
        )
    );

    command(&service, &user_id, SlashCommand::Extend).await;
    let answer = last_dm_message(&discord, &user_id);
    assert!(answer.buttons.is_empty(), "{:?}", answer.buttons);
    assert_eq!(
        answer.content,
        format!(
            "Test Swap: No more extensions for your Round 2 track. Send what you have before <t:{due}:f>."
        )
    );
}

// scenario: A double press of an extension button is one request
#[tokio::test]
async fn extend_asks_first_and_a_double_press_is_one_request() {
    let (service, discord, db, _directory, user_id, assignment_id) = held_track().await;
    command(&service, &user_id, SlashCommand::Extend).await;
    let answer = last_dm_message(&discord, &user_id);
    // One Extend opens the ask; the hours are no longer a menu.
    assert_eq!(labels(&answer.buttons), ["Extend"]);
    let extend = button(&answer.buttons, "Extend").custom_id.clone();
    press(&service, &user_id, &extend).await;
    let ask = last_answer(&discord);
    let confirm = button(&ask.buttons, "Confirm").custom_id.clone();
    let due_before = due_of(&db, &assignment_id);
    press(&service, &user_id, &confirm).await;
    press(&service, &user_id, &confirm).await;
    assert_eq!(due_of(&db, &assignment_id), due_before + 6 * 3_600);
    let db = db.lock().unwrap();
    let deadline = swap_db::DeadlineRepo::get(db.conn(), &assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(deadline.extension_count, 1);
}

// scenario: Another member cannot use a participant's buttons
#[tokio::test]
async fn another_member_cannot_use_a_participants_buttons() {
    let (svc, discord, db, _directory, user_id, assignment_id) = held_track().await;
    command(&svc, &user_id, SlashCommand::Extend).await;
    let extend = button(&last_dm_message(&discord, &user_id).buttons, "Extend")
        .custom_id
        .clone();
    let stranger = if user_id == user(1) { user(2) } else { user(1) };
    let due_before = due_of(&db, &assignment_id);
    // In a private-thread fallback any member can press; the press names them.
    press(&svc, &stranger, &extend).await;
    assert_eq!(due_of(&db, &assignment_id), due_before);
    assert_eq!(
        last_reply(&discord).content,
        "That offer ended; nothing changed."
    );

    // The claim cap buttons are bound to the participant too.
    let (service, discord, db, _directory) = service(signup_open_with(EventSettings {
        rounds: Some(4),
        handoff_policy: Some("Flexible".to_string()),
        ..EventSettings::default()
    }));
    command(&service, "user-09", SlashCommand::Join).await;
    let limit = button(
        &last_dm_message(&discord, "user-09").buttons,
        "Change limit",
    )
    .custom_id
    .clone();
    command(&service, "user-10", SlashCommand::Join).await;
    press(&service, "user-10", &limit).await;
    assert_eq!(
        last_reply(&discord).content,
        "These buttons belong to another participant. Nothing changed."
    );
    assert_eq!(participant(&db, "user-09").max_handoffs, 4);
    assert_eq!(participant(&db, "user-10").max_handoffs, 4);
    assert_eq!(
        last_reply(&discord).content,
        "These buttons belong to another participant. Nothing changed."
    );
}

// scenario: An old extension button without hours shows the hour buttons
#[tokio::test]
async fn an_old_extension_button_without_hours_changes_nothing() {
    let (service, discord, db, _directory, user_id, assignment_id) = held_track().await;
    let due_before = due_of(&db, &assignment_id);
    let old = swap_discord::CustomId::new(EVENT, swap_discord::Action::Extend, None).unwrap();
    press(&service, &user_id, &old.to_string()).await;
    assert_eq!(due_of(&db, &assignment_id), due_before);
    // An old button gets the current ask, never a spent hour choice.
    assert_eq!(labels(&last_answer(&discord).buttons), ["Extend"]);
}

// scenario: The deadline reminder carries one Extend button
#[tokio::test]
async fn a_reminder_carries_the_extend_button() {
    let fixture = started();
    let (user_id, assignment_id, _) = open(&fixture.db, 0)[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T5,
    )
    .unwrap();
    let due = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    let at = T5 + (due - T5) * 6 / 10;
    swap_engine::tick_deadlines(&fixture.db, at).unwrap();
    let discord = FakeDiscord::new();
    swap_engine::dispatch_pending(&fixture.db, &fixture.store, &discord, at, 100)
        .await
        .unwrap();
    let reminder = last_dm_message(&discord, &user_id);
    assert!(
        reminder.content.contains("Your Round 2 track is due <t:"),
        "{}",
        reminder.content
    );
    assert_eq!(labels(&reminder.buttons), ["Extend", "Leave event"]);
}
// scenario: The Extend button asks before it requests an extension
// scenario: A confirmed extension records six hours

#[tokio::test]
async fn the_reminder_extend_button_asks_then_requests_more_time() {
    let (service, discord, db, _directory, user_id, assignment_id) = held_track().await;
    let due = due_of(&db, &assignment_id);
    let extend = swap_discord::CustomId::new(
        EVENT,
        swap_discord::Action::ExtendAsk,
        Some(format!("{assignment_id}-{due}")),
    )
    .unwrap();
    press(&service, &user_id, &extend.to_string()).await;
    let ask = last_reply(&discord);
    assert!(
        ask.content
            .starts_with("Add 6 hours to your Round 2 track?"),
        "{}",
        ask.content
    );
    assert!(
        ask.content
            .ends_with("The bot approves this at once. You have 2 extensions left for this track."),
        "{}",
        ask.content
    );
    assert_eq!(labels(&ask.buttons), ["Confirm", "Cancel"]);
    let confirm = button(&ask.buttons, "Confirm").custom_id.clone();
    press(&service, &user_id, &confirm).await;
    assert_eq!(due_of(&db, &assignment_id), due + 6 * 3_600);
    // The host hears about the confirmed request.
    let db = db.lock().unwrap();
    assert!(
        swap_db::AuditRepo::list_for_event(db.conn(), EVENT)
            .unwrap()
            .iter()
            .any(|entry| entry.action == "Extension approved")
    );
}

// R11: the participant's own extension answer during a pause names no time;
// the resume DM names the stored deadline.
// scenario: An extension answer during a pause names no deadline
#[tokio::test]
async fn a_paused_extension_answer_names_no_deadline() {
    let (service, discord, db, _directory, user_id, assignment_id) = held_track().await;
    {
        let db = db.lock().unwrap();
        pause_event(&db, EVENT, T5 + 1).unwrap();
    }
    let ask = |due: i64| {
        swap_discord::CustomId::new(
            EVENT,
            swap_discord::Action::ExtendAsk,
            Some(format!("{assignment_id}-{due}")),
        )
        .unwrap()
        .to_string()
    };
    // The first 6 hours are auto-approved.
    let first_due = due_of(&db, &assignment_id);
    press(&service, &user_id, &ask(first_due)).await;
    let confirm = button(&last_reply(&discord).buttons, "Confirm")
        .custom_id
        .clone();
    press(&service, &user_id, &confirm).await;
    let approved = last_answer(&discord).content;
    assert!(!approved.contains("<t:"), "{approved}");
    assert!(approved.contains("moves with the resume"), "{approved}");
    assert!(approved.contains("6 more hours"), "{approved}");
    // The second request goes to the host and names no time either.
    let second_due = due_of(&db, &assignment_id);
    press(&service, &user_id, &ask(second_due)).await;
    let confirm = button(&last_reply(&discord).buttons, "Confirm")
        .custom_id
        .clone();
    press(&service, &user_id, &confirm).await;
    let pending = last_answer(&discord).content;
    assert!(!pending.contains("<t:"), "{pending}");
    assert!(pending.contains("moves with the resume"), "{pending}");
    assert!(pending.contains("went to the host"), "{pending}");
    // The resume names the stored deadline.
    let due = {
        let db = db.lock().unwrap();
        resume_event(&db, EVENT, T5 + 7_200).unwrap();
        AssignmentRepo::get(db.conn(), &assignment_id)
            .unwrap()
            .unwrap()
            .due_at
            .unwrap()
    };
    service.drain_pending().await.unwrap();
    let resumed = dm_starting(&discord, &user_id, "The event resumed");
    assert!(
        resumed.content.contains(&format!("<t:{due}:f>")),
        "the resume names the stored deadline: {}",
        resumed.content
    );
}

// R3 S6: a request that waits for the host does not stop auto-skip, so the
// answer names the skip time.
// scenario: A pending extension states that auto-skip can still skip the turn
#[tokio::test]
async fn a_pending_extension_names_the_auto_skip_time() {
    let fixture = started_with(EventSettings {
        auto_skip_grace_hours: Some(2),
        ..EventSettings::default()
    });
    let (user_id, assignment_id, _) = open(&fixture.db, 0)[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T5,
    )
    .unwrap();
    let (service, discord, db, _directory) = service(fixture);
    let due = due_of(&db, &assignment_id);
    let ask = swap_discord::CustomId::new(
        EVENT,
        swap_discord::Action::ExtendAsk,
        Some(format!("{assignment_id}-{due}")),
    )
    .unwrap();
    press(&service, &user_id, &ask.to_string()).await;
    let confirm = button(&last_reply(&discord).buttons, "Confirm")
        .custom_id
        .clone();
    press(&service, &user_id, &confirm).await;
    let skip_at = due + 2 * 3_600;
    let texts = participant_texts(&discord);
    assert!(
        texts.iter().any(|text| text.contains(&format!(
            "until they answer. If the host does not answer, the bot skips this turn at <t:{skip_at}:F>."
        ))),
        "{texts:?}"
    );
}

/// Every text a participant can read: DMs, file captions and names, edits,
/// private answers, in-place updates, and button labels and custom ids.
fn participant_texts(discord: &FakeDiscord) -> Vec<String> {
    let mut texts = Vec::new();
    let buttons = |texts: &mut Vec<String>, buttons: &[swap_discord::Button]| {
        for button in buttons {
            texts.push(button.label.clone());
            texts.push(button.custom_id.clone());
        }
    };
    for sent in discord.sent_dms() {
        texts.push(sent.message.content.clone());
        buttons(&mut texts, &sent.message.buttons);
    }
    for sent in discord.sent_files() {
        texts.push(sent.file.caption.clone());
        texts.push(sent.file.filename.clone());
        buttons(&mut texts, &sent.file.buttons);
    }
    for edit in discord.edits() {
        texts.push(edit.message.content.clone());
        buttons(&mut texts, &edit.message.buttons);
    }
    for reply in discord.ephemeral_replies() {
        texts.push(reply.reply.content.clone());
        buttons(&mut texts, &reply.reply.buttons);
    }
    for reply in discord.visible_replies() {
        texts.push(reply.reply.content.clone());
        buttons(&mut texts, &reply.reply.buttons);
    }
    for update in discord.updates() {
        texts.push(format!("{update:?}"));
    }
    for modal in discord.modals() {
        texts.push(modal.modal.title.clone());
    }
    texts
}

// D-113: a participant never sees a track code. The journey covers the offer,
// the claim, the card, the file, an extension, a reminder, the deadline
// prompt, a skip on the next turn, the status, and the title prompt.
#[tokio::test]
async fn a_participant_text_never_contains_a_track_code() {
    let fixture = started();
    let codes: Vec<String> = TrackRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .map(|track| track.code)
        .collect();
    let first = open(&fixture.db, 0);
    let (service, discord, db, _directory) = service(fixture);
    service.drain_pending().await.unwrap();
    for (index, (user_id, assignment_id, _)) in first.iter().enumerate() {
        command(&service, user_id, SlashCommand::Status).await;
        command(&service, user_id, SlashCommand::Claim).await;
        if index == 0 {
            let due = due_of(&db, assignment_id);
            let ask = swap_discord::CustomId::new(
                EVENT,
                swap_discord::Action::ExtendAsk,
                Some(format!("{assignment_id}-{due}")),
            )
            .unwrap();
            press(&service, user_id, &ask.to_string()).await;
            command(&service, user_id, SlashCommand::Extend).await;
            command(&service, user_id, SlashCommand::Status).await;
            let title = swap_discord::CustomId::new(
                EVENT,
                swap_discord::Action::Title,
                Some(assignment_id.clone()),
            )
            .unwrap();
            press(&service, user_id, &title.to_string()).await;
        }
        if index == 1 {
            let skip = swap_discord::CustomId::new(
                EVENT,
                swap_discord::Action::SkipAsk,
                Some(assignment_id.clone()),
            )
            .unwrap();
            press(&service, user_id, &skip.to_string()).await;
            command(&service, user_id, SlashCommand::Skip).await;
        }
    }
    {
        let db = db.lock().unwrap();
        let due = AssignmentRepo::get(db.conn(), &first[0].1)
            .unwrap()
            .unwrap()
            .due_at
            .unwrap();
        swap_engine::tick_deadlines(&db, T5 + (due - T5) * 6 / 10).unwrap();
        swap_engine::tick_deadlines(&db, due + 1).unwrap();
    }
    service.drain_pending().await.unwrap();
    let texts = participant_texts(&discord);
    assert!(texts.len() > 20, "{texts:?}");
    for text in &texts {
        for code in &codes {
            assert!(!text.contains(code.as_str()), "{code} in: {text}");
        }
    }
}

/// A classic event in Draft: Round 1 has not opened. `pack` adds a starter
/// pack.
fn draft_event(pack: bool) -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    let settings = EventSettings {
        rounds: Some(4),
        allowed_extensions: vec!["it".to_string()],
        ..EventSettings::default()
    };
    create_event_with_secret(&db, EVENT, "Test Swap", 42, &settings, Some(SECRET), T0).unwrap();
    if pack {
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
    }
    swap_db::MetaRepo::set(db.conn(), "host.current_event", EVENT).unwrap();
    Fixture {
        db,
        store,
        _directory: directory,
    }
}

// scenario: A member signs up before Round 1 opens
#[tokio::test]
async fn a_member_signs_up_before_round_one_opens() {
    let (service, discord, db, _directory) = service(draft_event(false));
    command(&service, "user-09", SlashCommand::Join).await;
    assert_eq!(
        participant(&db, "user-09").membership,
        swap_core::Membership::SignedUp
    );
    let dm = last_dm(&discord, "user-09");
    assert!(
        dm.starts_with(
            "Test Swap: You're signed up. Round 1 has not started yet. The bot tells you here when it starts."
        ),
        "{dm}"
    );
    assert!(dm.contains(swap_engine::copy::join_rules(false)), "{dm}");
    assert!(!dm.contains("A second account"), "{dm}");
    // A second join does not sign up twice.
    command(&service, "user-09", SlashCommand::Join).await;
    let db = db.lock().unwrap();
    assert_eq!(
        swap_db::ParticipantRepo::list_for_event(db.conn(), EVENT)
            .unwrap()
            .len(),
        1
    );
}

// scenario: A seed before Round 1 opens waits for the round
#[tokio::test]
async fn a_seed_before_round_one_opens_is_not_stored() {
    let fixture = draft_event(false);
    let bytes = seed_bytes(7);
    let url = "https://cdn.example/early.it";
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    fetcher.add(url, &bytes);
    let discord = Arc::new(FakeDiscord::new());
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db.clone(),
        fixture.store,
        Arc::new(PassthroughPreparer),
        discord.clone(),
        fetcher,
        Arc::new(FixedClock(T0 + 10)),
    );
    command(&service, "user-09", SlashCommand::Join).await;
    service
        .process(InboundEvent::DmAttachment {
            user_id: DiscordUserId::new("user-09"),
            channel_id: DiscordChannelId::new("dm-09"),
            message_id: MessageId::new("m-early"),
            author_name: Some("Early".to_string()),
            author_handle: None,
            attachment: DmAttachment {
                id: "a-early".to_string(),
                filename: "early.it".to_string(),
                size: bytes.len() as u64,
                url: url.to_string(),
            },
        })
        .await
        .unwrap();
    service.drain_pending().await.unwrap();
    assert_eq!(
        last_dm(&discord, "user-09"),
        format!(
            "Test Swap: {}",
            swap_engine::copy::seed_before_round_one(false)
        )
    );
    let db = db.lock().unwrap();
    assert!(
        TrackRepo::list_for_event(db.conn(), EVENT)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        swap_db::ParticipantRepo::get(db.conn(), EVENT, "user-09")
            .unwrap()
            .unwrap()
            .membership,
        swap_core::Membership::SignedUp
    );
}

// scenario: An early signup hears when Round 1 opens without a pack
#[tokio::test]
async fn an_early_signup_hears_once_when_round_one_opens() {
    let fixture = draft_event(false);
    // A person whose seed the host added before Round 1 needs to do nothing.
    swap_engine::add_seeded_person_as(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: "user-08",
            display_name: "Added",
            timezone: "UTC",
            max_handoffs: 4,
            filename: "seed.it",
            bytes: &seed_bytes(8),
        },
        T0,
    )
    .unwrap();
    let (service, discord, db, _directory) = service(fixture);
    command(&service, "user-09", SlashCommand::Join).await;
    let due = T0 + 1_000_000;
    {
        let db = db.lock().unwrap();
        open_seed_round(&db, EVENT, due, None, T0 + 5).unwrap();
        // A retry of the same notice is not a second message.
        let rows = DeliveryRepo::pending(db.conn(), 100).unwrap();
        assert_eq!(
            rows.iter()
                .filter(|row| row.recipient_id.as_deref() == Some("user-09"))
                .count(),
            1
        );
    }
    service.drain_pending().await.unwrap();
    let started = dm_starting(&discord, "user-09", "Round 1 has started.");
    assert_eq!(
        started.content,
        format!(
            "Test Swap: Round 1 has started. Make one track and send it here before <t:{due}:F>. Use an .it file. {} {}\n{} Use a tracker such as OpenMPT (free, openmpt.org).",
            swap_engine::copy::drop_rule(false),
            swap_engine::copy::LINK_TIP,
            swap_engine::copy::NAME_RULE
        )
    );
    let seeded = dm_starting(&discord, "user-08", "Round 1 has started.");
    assert_eq!(
        seeded.content,
        format!(
            "Test Swap: {}",
            swap_engine::copy::round_one_started_seeded(false)
        )
    );
}

// R4 participant S7: before Round 1 opens, a person can still join with
// /swap join, so a file from a stranger names that step.
// scenario: A file from a stranger before Round 1 names the join command
#[tokio::test]
async fn a_file_from_a_stranger_in_draft_names_the_join_command() {
    let (service, discord, _db, _directory) = service(draft_event(false));
    service
        .process(InboundEvent::DmAttachment {
            user_id: DiscordUserId::new("user-77"),
            channel_id: DiscordChannelId::new("dm-77"),
            message_id: MessageId::new("m-77"),
            author_name: None,
            author_handle: None,
            attachment: DmAttachment {
                id: "a-77".to_string(),
                filename: "seed.it".to_string(),
                size: 64,
                url: "https://cdn.example/seed.it".to_string(),
            },
        })
        .await
        .unwrap();
    service.drain_pending().await.unwrap();
    let answer = last_dm_message(&discord, "user-77");
    assert!(
        answer
            .content
            .contains("Run /swap join in the server first."),
        "{}",
        answer.content
    );
}

// scenario: The host opens Round 1 with the pack
#[tokio::test]
async fn the_pack_tells_an_early_signup_that_round_one_started() {
    let (service, discord, db, _directory) = service(draft_event(true));
    command(&service, "user-09", SlashCommand::Join).await;
    let due = T0 + 1_000_000;
    {
        let db = db.lock().unwrap();
        open_seed_round(&db, EVENT, due, None, T0 + 5).unwrap();
    }
    service.drain_pending().await.unwrap();
    let packs: Vec<_> = discord
        .sent_files()
        .into_iter()
        .filter(|sent| sent.user_id.0 == "user-09")
        .collect();
    assert_eq!(packs.len(), 1);
    // D-116, R4 participant S6: the pack is the Round 1 input, so it arrives
    // as Event-R1-Name with the host file's extension.
    let name = &packs[0].file.filename;
    assert!(
        name.starts_with("Test-Swap-R1-") && name.ends_with(".zip"),
        "{name}"
    );
    assert!(
        !packs[0].file.caption.contains("pack.zip"),
        "{}",
        packs[0].file.caption
    );
    assert!(
        packs[0].file.caption.contains("Round 1 has started."),
        "{}",
        packs[0].file.caption
    );
    assert!(
        packs[0].file.caption.contains(&format!("<t:{due}:f>")),
        "{}",
        packs[0].file.caption
    );
}

// D-126: a paused signup keeps taking people, and the pack names the
// pause-shifted seed deadline.
#[tokio::test]
async fn a_paused_signup_pack_names_the_shifted_seed_deadline() {
    let fixture = draft_event(true);
    open_seed_round(&fixture.db, EVENT, T0 + 1_000_000, None, T0).unwrap();
    pause_event(&fixture.db, EVENT, T0 + 100).unwrap();
    let (service, discord, _db, _directory) = service(fixture);
    command(&service, "user-09", SlashCommand::Join).await;
    let packs: Vec<_> = discord
        .sent_files()
        .into_iter()
        .filter(|sent| sent.user_id.0 == "user-09")
        .collect();
    assert_eq!(packs.len(), 1);
    let caption = &packs[0].file.caption;
    let due = T0 + 1_000_000;
    let shift = T5 - (T0 + 100);
    assert!(
        caption.contains(&format!("<t:{}:f>", due + shift)),
        "{caption}"
    );
    assert!(!caption.contains(&format!("<t:{due}:f>")), "{caption}");
}

// D-126/R8: a file in the private thread during Draft gets the same answer
// as the DM path, not silence.
#[tokio::test]
async fn a_thread_file_in_draft_gets_the_dm_answer() {
    let fixture = draft_event(false);
    FallbackThreadRepo::insert(fixture.db.conn(), EVENT, "user-09", "thread-09", T0).unwrap();
    let (service, discord, _db, _directory) = service(fixture);
    command(&service, "user-09", SlashCommand::Join).await;
    service
        .process(InboundEvent::ThreadAttachment {
            user_id: DiscordUserId::new("user-09"),
            channel_id: DiscordChannelId::new("thread-09"),
            message_id: MessageId::new("m-thread-draft"),
            author_name: None,
            author_handle: None,
            attachment: DmAttachment {
                id: "a-thread-draft".to_string(),
                filename: "seed.it".to_string(),
                size: 64,
                url: "https://cdn.example/seed.it".to_string(),
            },
        })
        .await
        .unwrap();
    service.drain_pending().await.unwrap();
    let dms = discord.sent_dms();
    assert!(
        dms.iter().any(|sent| sent
            .message
            .content
            .contains("Round 1 has not started yet, so the bot did not keep this file")),
        "{dms:?}"
    );
}

// scenario: A second extension needs the host
#[test]
fn a_second_extension_waits_for_the_host() {
    let fixture = started_auto_extensions();
    let (user_id, assignment_id, _) = open(&fixture.db, 0)[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T5,
    )
    .unwrap();
    let first = request_extension(&fixture.db, EVENT, &user_id, 6, T5 + 10, true).unwrap();
    assert_eq!(first.status, swap_engine::ExtensionStatus::Approved);
    let due = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap()
        .due_at;
    let second = request_extension(&fixture.db, EVENT, &user_id, 6, T5 + 20, true).unwrap();
    assert_eq!(second.status, swap_engine::ExtensionStatus::PendingHost);
    assert!(second.decision_id.is_some(), "the host gets a decision");
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &assignment_id)
            .unwrap()
            .unwrap()
            .due_at,
        due,
        "the deadline does not move before the host decides"
    );
}

// scenario: A third extension is refused
#[tokio::test]
async fn a_third_extension_is_refused_and_names_the_deadline() {
    let fixture = started_auto_extensions();
    let (user_id, assignment_id, track_code) = open(&fixture.db, 0)[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T5,
    )
    .unwrap();
    request_extension(&fixture.db, EVENT, &user_id, 6, T5 + 10, true).unwrap();
    let pending = request_extension(&fixture.db, EVENT, &user_id, 6, T5 + 20, true).unwrap();
    decide_extension(
        &fixture.db,
        &pending.decision_id.unwrap(),
        true,
        "ok",
        T5 + 30,
    )
    .unwrap();
    let due = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    let third = request_extension(&fixture.db, EVENT, &user_id, 6, T5 + 40, true).unwrap();
    assert_eq!(third.status, swap_engine::ExtensionStatus::Refused);
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &assignment_id)
            .unwrap()
            .unwrap()
            .due_at,
        Some(due)
    );
    let discord = FakeDiscord::new();
    swap_engine::dispatch_pending(&fixture.db, &fixture.store, &discord, T5 + 41, 100)
        .await
        .unwrap();
    let refusal = dm_starting(&discord, &user_id, "No more extensions");
    assert_eq!(
        refusal.content,
        format!(
            "Test Swap: No more extensions for your Round 2 track. Send what you have before <t:{due}:f>."
        )
    );
    assert!(!refusal.content.contains(&track_code));
}

// scenario: A receipt names the next action
#[test]
fn a_receipt_names_the_version_and_the_next_action() {
    let fixture = started();
    let (user_id, assignment_id, track_code) = open(&fixture.db, 0)[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T5,
    )
    .unwrap();
    let due = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    let outcome = submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &user_id,
            filename: "edit.it",
            bytes: &seed_bytes(77),
        },
        T5 + 10,
    )
    .unwrap();
    let receipt = outcome
        .effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Dm {
                user_id: to,
                content,
                ..
            } if to == &user_id => Some(content.clone()),
            _ => None,
        })
        .expect("one receipt");
    assert_eq!(
        receipt,
        format!(
            "Got your file for your Round 2 track. You can send a newer file before <t:{due}:f> if the track has not gone on to the next person."
        )
    );
    assert!(!receipt.contains(&track_code));
    for index in 0..4 {
        assert!(!receipt.contains(&format!("User {index}")), "{receipt}");
    }
}

// scenario: A repeated receipt is one message
#[tokio::test]
async fn a_seed_read_again_after_a_reconnect_gets_one_receipt() {
    let fixture = signup_open();
    let bytes = seed_bytes(31);
    let url = "https://cdn.example/again.it";
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    fetcher.add(url, &bytes);
    let discord = Arc::new(FakeDiscord::new());
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db.clone(),
        fixture.store,
        Arc::new(PassthroughPreparer),
        discord.clone(),
        fetcher,
        Arc::new(FixedClock(T0 + 10)),
    );
    let event = || InboundEvent::DmAttachment {
        user_id: DiscordUserId::new("user-09"),
        channel_id: DiscordChannelId::new("dm-09"),
        message_id: MessageId::new("m-again"),
        author_name: Some("Again".to_string()),
        author_handle: None,
        attachment: DmAttachment {
            id: "a-again".to_string(),
            filename: "again.it".to_string(),
            size: bytes.len() as u64,
            url: url.to_string(),
        },
    };
    service.process(event()).await.unwrap();
    service.drain_pending().await.unwrap();
    // The reconnect backfill reads the same message again.
    service.process(event()).await.unwrap();
    service.drain_pending().await.unwrap();
    let receipts = discord
        .sent_dms()
        .into_iter()
        .filter(|sent| {
            sent.user_id.0 == "user-09" && sent.message.content.contains("Your seed is in:")
        })
        .count();
    assert_eq!(receipts, 1);
    let db = db.lock().unwrap();
    assert_eq!(
        TrackRepo::list_for_event(db.conn(), EVENT).unwrap().len(),
        1
    );
}

// D-117: one optional note per submitted turn.

/// A started event with one submitted turn. Returns the fixture, the person,
/// the turn, and the track.
fn submitted_turn() -> (Fixture, String, String, String) {
    let fixture = started();
    let (user_id, assignment_id, track_code) = open(&fixture.db, 0)[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4 + 10,
    )
    .unwrap();
    submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &user_id,
            filename: "edit.it",
            bytes: &seed_bytes(240),
        },
        T4 + 20,
    )
    .unwrap();
    (fixture, user_id, assignment_id, track_code)
}

fn notes(db: &Db, track_code: &str) -> Vec<swap_engine::RevealComment> {
    swap_engine::reveal_package(db, EVENT)
        .unwrap()
        .album
        .into_iter()
        .find(|track| track.track_code == track_code)
        .unwrap()
        .comments
}

// scenario: The submission receipt has an Add a note button
// scenario: The note button opens a form with one field
// scenario: A note shows at the reveal next to the edit
// scenario: The note form shows the current note
#[tokio::test]
async fn the_receipt_note_button_saves_one_note_for_the_reveal() {
    let (fixture, user_id, _, track_code) = submitted_turn();
    let discord = FakeDiscord::new();
    swap_engine::dispatch_pending(&fixture.db, &fixture.store, &discord, T4 + 30, 100)
        .await
        .unwrap();
    let receipt = discord
        .sent_dms()
        .into_iter()
        .filter(|dm| dm.user_id.0 == user_id)
        .map(|dm| dm.message)
        .find(|message| message.buttons.iter().any(|b| b.label == "Add a note"))
        .expect("the receipt has an Add a note button");
    let note = button(&receipt.buttons, "Add a note").custom_id.clone();

    let (service, discord, db, _directory) = service(fixture);
    press(&service, &user_id, &note).await;
    let modal = discord.modals().last().unwrap().modal.clone();
    assert_eq!(modal.max_length, 300);
    assert!(!modal.numeric);
    assert_eq!(modal.value, None, "no note yet");
    assert!(!modal.required, "an empty note removes the note");

    press_modal(&service, &user_id, &note, "note", "  I doubled the bass.  ").await;
    assert_eq!(last_reply(&discord).content, swap_engine::copy::NOTE_SAVED);
    let saved = notes(&db.lock().unwrap(), &track_code);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].body, "I doubled the bass.");
    assert_eq!(saved[0].participant_id, user_id);
    assert_eq!(saved[0].kind, "note");

    // The form starts with the current note.
    press(&service, &user_id, &note).await;
    let modal = discord.modals().last().unwrap().modal.clone();
    assert_eq!(modal.value.as_deref(), Some("I doubled the bass."));

    // A second note replaces the first: one note per turn.
    press_modal(&service, &user_id, &note, "note", "Bass and drums.").await;
    let saved = notes(&db.lock().unwrap(), &track_code);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].body, "Bass and drums.");
}

// scenario: An empty note removes the note
// scenario: A note has at most 300 characters
#[tokio::test]
async fn an_empty_note_clears_it_and_a_long_note_is_refused() {
    let (fixture, user_id, assignment_id, track_code) = submitted_turn();
    let note = swap_discord::CustomId::new(
        EVENT,
        swap_discord::Action::Note,
        Some(assignment_id.clone()),
    )
    .unwrap()
    .to_string();
    let (service, discord, db, _directory) = service(fixture);
    press_modal(&service, &user_id, &note, "note", "First idea").await;
    press_modal(&service, &user_id, &note, "note", &"x".repeat(301)).await;
    assert_eq!(
        last_reply(&discord).content,
        swap_engine::copy::NOTE_TOO_LONG
    );
    assert_eq!(
        notes(&db.lock().unwrap(), &track_code)[0].body,
        "First idea"
    );

    press_modal(&service, &user_id, &note, "note", "   ").await;
    assert_eq!(
        last_reply(&discord).content,
        swap_engine::copy::NOTE_CLEARED
    );
    assert!(notes(&db.lock().unwrap(), &track_code).is_empty());

    // Another person cannot write the note of this turn.
    let refused = swap_engine::set_turn_note(
        &db.lock().unwrap(),
        EVENT,
        "someone-else",
        &assignment_id,
        "Not mine",
        T5,
    );
    assert!(matches!(
        refused,
        Err(swap_engine::EngineError::NotAssignmentOwner)
    ));
}

// scenario: A note cannot change after the reveal
#[test]
fn a_note_cannot_change_after_the_reveal() {
    let (fixture, user_id, assignment_id, _) = submitted_turn();
    swap_db::EventRepo::set_state(fixture.db.conn(), EVENT, swap_core::EventState::Reveal, T5)
        .unwrap();
    assert!(matches!(
        swap_engine::set_turn_note(&fixture.db, EVENT, &user_id, &assignment_id, "Late", T5),
        Err(swap_engine::EngineError::WrongEventState { .. })
    ));
}

// scenario: The join command names the real phase
#[tokio::test]
async fn join_names_the_running_paused_and_queue_phases() {
    let (service, discord, db, _directory) = service(started());
    command(&service, &user(0), SlashCommand::Join).await;
    let active = last_dm_message(&discord, &user(0)).content;
    assert!(active.contains("No round is open now."), "{active}");
    assert!(
        active.contains("/swap status in the event server shows your turns."),
        "{active}"
    );

    swap_engine::pause_event(&db.lock().unwrap(), EVENT, T5).unwrap();
    command(&service, &user(0), SlashCommand::Join).await;
    let paused = last_dm_message(&discord, &user(0)).content;
    assert!(
        paused.contains("The swap is paused between rounds now."),
        "{paused}"
    );
    assert!(!paused.contains("building the schedule"), "{paused}");
}

// scenario: The join command names the real phase
#[tokio::test]
async fn join_in_queue_schedule_review_names_the_queue_start() {
    let fixture = signup_open_with(EventSettings {
        mode: swap_engine::Mode::Queue,
        ..EventSettings::default()
    });
    for index in 0..3 {
        join_with_seed(
            &fixture.db,
            &fixture.store,
            &PassthroughPreparer,
            &JoinRequest {
                event_id: EVENT,
                user_id: &user(index),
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
    lock_roster(&fixture.db, EVENT, T1).unwrap();
    let (service, discord, _db, _directory) = service(fixture);
    command(&service, &user(0), SlashCommand::Join).await;
    let join = last_dm_message(&discord, &user(0)).content;
    assert!(
        join.contains("Joining is closed. The host starts the queue soon."),
        "{join}"
    );
    assert!(!join.contains("building the schedule"), "{join}");
}

// scenario: The join command names the real phase
#[tokio::test]
async fn a_paused_signup_keeps_the_seed_ask_and_its_deadline() {
    let (service, discord, db, _directory) = service(signup_open());
    command(&service, "user-09", SlashCommand::Join).await;
    service.drain_pending().await.unwrap();
    swap_engine::pause_event(&db.lock().unwrap(), EVENT, T5).unwrap();
    command(&service, "user-09", SlashCommand::Join).await;
    service.drain_pending().await.unwrap();
    let join = last_dm_message(&discord, "user-09").content;
    assert!(join.contains("Round 1 is open."), "{join}");
    assert!(
        join.contains("Send one track file in this chat before <t:"),
        "{join}"
    );
    assert!(join.contains("The swap is paused now."), "{join}");

    command(&service, "user-09", SlashCommand::Status).await;
    service.drain_pending().await.unwrap();
    let status = last_dm_message(&discord, "user-09").content;
    assert!(
        status.contains("Send one track file in this chat before <t:"),
        "the status keeps the seed ask: {status}"
    );
}

// scenario: Every file ask in the private thread mentions the bot
#[tokio::test]
async fn the_thread_claim_cap_answers_carry_the_mention_line() {
    let (service, discord, db, _directory) = service(signup_open_flexible());
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    service.drain_pending().await.unwrap();
    {
        let db = db.lock().unwrap();
        FallbackThreadRepo::insert(db.conn(), EVENT, user_id, "thread-limit", T5).unwrap();
    }
    discord.set_bot_id("99");
    let join = last_dm_message(&discord, user_id);
    let open = button(&join.buttons, "Change limit").custom_id.clone();
    service
        .process(InboundEvent::Button {
            interaction: InteractionRef::new("b-thread", "token").with_channel_id("thread-limit"),
            user_id: DiscordUserId::new(user_id),
            guild_id: None,
            custom_id: swap_discord::CustomId::parse(&open).unwrap(),
        })
        .await
        .unwrap();
    let picker = last_answer(&discord);
    let line = "Send the file or the link alone in a message that mentions <@99>.";
    assert!(picker.content.contains(line), "{}", picker.content);

    let select = picker.selects.first().expect("the picker lists numbers");
    service
        .process(InboundEvent::SelectMenu {
            interaction: InteractionRef::new("s-thread", "token").with_channel_id("thread-limit"),
            user_id: DiscordUserId::new(user_id),
            guild_id: None,
            custom_id: swap_discord::CustomId::parse(&select.custom_id).unwrap(),
            values: vec!["4".to_string()],
        })
        .await
        .unwrap();
    let confirmation = last_answer(&discord);
    assert!(
        confirmation.content.contains(line),
        "{}",
        confirmation.content
    );
}

// scenario: The queue status names no plan
#[tokio::test]
async fn the_queue_status_names_no_plan() {
    let fixture = signup_open_with(EventSettings {
        mode: swap_engine::Mode::Queue,
        ..EventSettings::default()
    });
    for index in 0..3 {
        join_with_seed(
            &fixture.db,
            &fixture.store,
            &PassthroughPreparer,
            &JoinRequest {
                event_id: EVENT,
                user_id: &user(index),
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
    lock_roster(&fixture.db, EVENT, T1).unwrap();
    start_queue_event(&fixture.db, EVENT, T2).unwrap();
    skip(&fixture.db, EVENT, &user(0), T2 + 1).unwrap();
    let (service, discord, _db, _directory) = service(fixture);
    command(&service, &user(0), SlashCommand::Status).await;
    let status = dm_starting(&discord, &user(0), "Test Swap: You have claimed").content;
    assert!(
        status.contains(
            "The next offer arrives here when the queue has a track for you and you have claims left.",
        ),
        "{status}"
    );
    assert!(!status.contains("plan"), "{status}");
}

// scenario: Every file ask in the private thread mentions the bot
#[tokio::test]
async fn the_status_seed_ask_marks_the_file_ask() {
    let (service, discord, db, _directory) = service(signup_open());
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    discord.close_dms(DiscordUserId::new(user_id));
    service
        .process(InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i-2", "token"),
            user_id: DiscordUserId::new(user_id),
            guild_id: None,
            author_name: None,
            command: SlashCommand::Status,
            options: Default::default(),
        })
        .await
        .unwrap();
    let db = db.lock().unwrap();
    let flagged = DeliveryRepo::pending(db.conn(), 100)
        .unwrap()
        .into_iter()
        .filter_map(|row| swap_engine::PendingDelivery::decode(&row.payload).ok())
        .any(|delivery| match delivery {
            swap_engine::PendingDelivery::ButtonDm {
                content, file_ask, ..
            }
            | swap_engine::PendingDelivery::Dm {
                content, file_ask, ..
            } => content.contains("Send one track file in this chat") && file_ask,
            _ => false,
        });
    assert!(flagged, "the status seed ask is a file ask");
}

// scenario: Every file ask in the private thread mentions the bot
#[tokio::test]
async fn the_seed_replacement_replay_marks_the_file_ask() {
    let fixture = signup_open();
    join_with_seed(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: &user(0),
            display_name: "User 0",
            timezone: "UTC",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &seed_bytes(0),
        },
        T0,
    )
    .unwrap();
    let (service, discord, db, _directory) = service(fixture);
    discord.close_dms(DiscordUserId::new(user(0)));
    service
        .process(InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i-2", "token"),
            user_id: DiscordUserId::new(user(0)),
            guild_id: None,
            author_name: None,
            command: SlashCommand::Join,
            options: Default::default(),
        })
        .await
        .unwrap();
    let db = db.lock().unwrap();
    let flagged = DeliveryRepo::pending(db.conn(), 100)
        .unwrap()
        .into_iter()
        .filter_map(|row| swap_engine::PendingDelivery::decode(&row.payload).ok())
        .any(|delivery| match delivery {
            swap_engine::PendingDelivery::Dm {
                content, file_ask, ..
            } => content.contains("replaces it") && file_ask,
            _ => false,
        });
    assert!(flagged, "the seed replacement replay is a file ask");
}

// D-125/D-126: `/swap title` renames a track that already has a name, until
// the reveal (R7 participant M4).
// scenario: The title command renames a named track
#[tokio::test]
async fn the_title_command_renames_a_named_track() {
    let (fixture, final_user, final_track, _effects) = final_holder_with_prompt();
    let (service, discord, db, _directory) = service(fixture);

    command(&service, &final_user, SlashCommand::Title).await;
    service.drain_pending().await.unwrap();
    let first = dm_starting(&discord, &final_user, "You can name or rename");
    let name = button(&first.buttons, "Name the track").custom_id.clone();
    press(&service, &final_user, &name).await;
    let modal = discord.modals().last().unwrap().modal.custom_id.clone();
    send_title(&service, &final_user, &modal, "First name").await;

    command(&service, &final_user, SlashCommand::Title).await;
    service.drain_pending().await.unwrap();
    let again = dm_starting(&discord, &final_user, "You can name or rename");
    assert!(
        again.content.contains("your Round 3 track"),
        "{}",
        again.content
    );
    let name = button(&again.buttons, "Name the track").custom_id.clone();
    press(&service, &final_user, &name).await;
    let modal = discord.modals().last().unwrap().modal.custom_id.clone();
    send_title(&service, &final_user, &modal, "Second name").await;

    let saved = titles(&db);
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].track_code, final_track);
    assert_eq!(saved[0].title, "Second name");
}

// D-126/R7 participant M2: a 429 on the join DM does not lose the only seed
// ask. The durable outbox keeps it for the worker.
// scenario: A rate-limited join DM stays in the outbox
#[tokio::test]
async fn a_rate_limited_join_dm_stays_in_the_outbox() {
    let (service, discord, db, _directory) = service(signup_open());
    {
        let db = db.lock().unwrap();
        // No pack, so the join DM is the only seed ask.
        db.conn()
            .execute("DELETE FROM packs WHERE event_id = ?1", [EVENT])
            .unwrap();
    }
    discord.fail_next_dm(swap_discord::DiscordError::RateLimited);
    command(&service, "user-09", SlashCommand::Join).await;
    service.drain_pending().await.unwrap();
    let pending = {
        let db = db.lock().unwrap();
        DeliveryRepo::pending(db.conn(), 100)
            .unwrap()
            .into_iter()
            .any(|row| String::from_utf8_lossy(&row.payload).contains("You're in."))
    };
    assert!(pending, "the join DM waits for the next attempt");
}

// D-126: `/swap status` says that the event is paused and that deadlines
// wait, even for a person who holds a track (R7 participant S5).
// scenario: The status names a paused event
#[tokio::test]
async fn the_status_names_a_paused_event() {
    let fixture = started();
    let offer = open(&fixture.db, 0)[0].clone();
    claim(&fixture.db, &fixture.store, EVENT, &offer.1, &offer.0, T4).unwrap();
    pause_event(&fixture.db, EVENT, T4 + 10).unwrap();
    let (service, discord, _db, _directory) = service(fixture);
    command(&service, &offer.0, SlashCommand::Status).await;
    service.drain_pending().await.unwrap();
    let status = dm_starting(&discord, &offer.0, "Test Swap: You have edited").content;
    assert!(
        status.contains("The swap is paused now. Deadlines wait."),
        "{status}"
    );
    assert!(!status.contains("The deadline passed"), "{status}");
    assert!(status.contains("working, due <t:"), "{status}");
}

// D-125: the stopped line stays visible while the person holds a turn
// (R7 participant S6).
// scenario: The status names the queue stop while a turn is held
#[tokio::test]
async fn the_status_names_the_queue_stop_while_a_turn_is_held() {
    let fixture = signup_open_with(EventSettings {
        mode: swap_engine::Mode::Queue,
        ..EventSettings::default()
    });
    for index in 0..3 {
        join_with_seed(
            &fixture.db,
            &fixture.store,
            &PassthroughPreparer,
            &JoinRequest {
                event_id: EVENT,
                user_id: &user(index),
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
    lock_roster(&fixture.db, EVENT, T1).unwrap();
    start_queue_event(&fixture.db, EVENT, T2).unwrap();
    let offer = AssignmentRepo::list_active(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|turn| turn.participant_id == user(0))
        .expect("user 0 holds an offer");
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &offer.id,
        &offer.participant_id,
        T2 + 1,
    )
    .unwrap();
    stop_queue_event(&fixture.db, EVENT, T2 + 10).unwrap();
    let (service, discord, _db, _directory) = service(fixture);
    command(&service, &user(0), SlashCommand::Status).await;
    service.drain_pending().await.unwrap();
    let status = dm_starting(&discord, &user(0), "Test Swap: You have claimed").content;
    assert!(
        status.contains("The host stopped the queue. You get no more offers."),
        "{status}"
    );
    assert!(status.contains("working, due <t:"), "{status}");
}

// D-126: a new person who runs `/swap join` while the signup is paused gets
// the seed ask and the pause line, not "there is no signup event".
// scenario: A paused signup answers a new join
#[tokio::test]
async fn a_paused_signup_answers_a_new_join() {
    let (service, discord, db, _directory) = service(signup_open());
    {
        let db = db.lock().unwrap();
        db.conn()
            .execute("DELETE FROM packs WHERE event_id = ?1", [EVENT])
            .unwrap();
    }
    pause_event(&db.lock().unwrap(), EVENT, T5).unwrap();
    command(&service, "user-09", SlashCommand::Join).await;
    service.drain_pending().await.unwrap();
    let join = dm_starting(&discord, "user-09", "Test Swap: You're in.").content;
    assert!(
        join.contains("Send one track file in this chat before <t:"),
        "{join}"
    );
    assert!(
        join.contains("The swap is paused now. Deadlines wait."),
        "{join}"
    );
}

// R7 participant S9: an Extend button from an older reminder names the stale
// deadline but does not say the offer ended.
// scenario: A stale Extend button names the earlier deadline
#[tokio::test]
async fn a_stale_extend_button_does_not_say_the_offer_ended() {
    let (service, discord, db, _directory, user_id, assignment_id) = held_track().await;
    let due = due_of(&db, &assignment_id);
    for action in [
        swap_discord::Action::ExtendAsk,
        swap_discord::Action::ExtendConfirm,
    ] {
        let stale = swap_discord::CustomId::new(
            EVENT,
            action,
            Some(format!("{assignment_id}-{}", due - 1)),
        )
        .unwrap();
        press(&service, &user_id, &stale.to_string()).await;
        let answer = last_answer(&discord);
        assert!(
            answer.content.contains("Your track is still yours"),
            "{}",
            answer.content
        );
        assert!(
            !answer.content.contains("That offer ended"),
            "{}",
            answer.content
        );
    }
    assert_eq!(
        due_of(&db, &assignment_id),
        due,
        "the due time is unchanged"
    );
}

// D-122/R7 participant M3: a submission receipt that names a newer-file
// window is a file ask, so its thread copy carries the mention line.
// scenario: The submission receipt marks the newer-file ask
#[tokio::test]
async fn the_submission_receipt_marks_the_newer_file_ask() {
    let fixture = started();
    let (user_id, assignment_id, _) = open(&fixture.db, 0)[0].clone();
    let (service, _discord, db, _directory) = service(fixture);
    command(&service, &user_id, SlashCommand::Claim).await;
    submit(
        &db.lock().unwrap(),
        &BlobStore::new(tempfile::tempdir().unwrap().path().join("blobs")),
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &user_id,
            filename: "edit.it",
            bytes: &seed_bytes(90),
        },
        T5 + 1,
    )
    .unwrap();
    let receipt = {
        let db = db.lock().unwrap();
        DeliveryRepo::pending(db.conn(), 100)
            .unwrap()
            .into_iter()
            .filter_map(|row| swap_engine::PendingDelivery::decode(&row.payload).ok())
            .find_map(|delivery| match delivery {
                swap_engine::PendingDelivery::ButtonDm {
                    content, file_ask, ..
                } if content.contains("You can send a newer file") => Some((content, file_ask)),
                _ => None,
            })
    };
    let (content, file_ask) = receipt.expect("the submit receipt is queued");
    assert!(content.contains("You can send a newer file"), "{content}");
    assert!(file_ask, "the receipt is a file ask");
    let _ = assignment_id;
}
