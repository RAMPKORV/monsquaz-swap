//! Participant slash commands and the plain words the bot answers with.

use std::sync::{Arc, Mutex};

use swap_db::{AssignmentRepo, Db, PackRecord, PackRepo};
use swap_discord::{
    DiscordUserId, FakeAttachmentFetcher, FakeDiscord, InboundEvent, InteractionRef, SlashCommand,
};
use swap_engine::{
    Effect, EventSettings, FixedClock, InboundService, JoinRequest, PassthroughPreparer,
    SubmitRequest, claim, create_event_with_secret, generate_schedule, join_with_seed, lock_roster,
    open_round, open_seed_round, set_track_title_for_user_on_track, start_event, submit,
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
            command,
            options: Default::default(),
        })
        .await
        .unwrap();
}

fn last_dm(discord: &FakeDiscord, user_id: &str) -> String {
    discord
        .sent_dms()
        .into_iter()
        .rfind(|sent| sent.user_id.0 == user_id)
        .map(|sent| sent.message.content)
        .expect("the bot answers in a DM")
}

// scenario: The status command shows the turns and the due times
#[tokio::test]
async fn status_shows_the_offer_and_the_turns_in_plain_words() {
    let fixture = started();
    let offers = open(&fixture.db, 0);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    let (service, discord, db, _directory) = service(fixture);

    command(&service, &user_id, SlashCommand::Status).await;
    let text = last_dm(&discord, &user_id);
    assert!(text.contains("You have edited 0 tracks."), "{text}");
    assert!(
        text.contains(&format!("Open offer: track {track_code}, claim by <t:")),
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
    let text = last_dm(&discord, &user_id);
    assert!(
        text.contains(&format!("Track {track_code}: working, due <t:")),
        "{text}"
    );
    assert!(!text.contains("Open offer"), "{text}");
}

// scenario: A claim or skip command without an open turn says so
#[tokio::test]
async fn claim_and_skip_without_an_offer_say_so() {
    let fixture = started();
    let (service, discord, _db, _directory) = service(fixture);
    let user_id = user(0);
    command(&service, &user_id, SlashCommand::Claim).await;
    assert_eq!(last_dm(&discord, &user_id), "You have no open offer.");
    command(&service, &user_id, SlashCommand::Skip).await;
    assert_eq!(last_dm(&discord, &user_id), "You have no open offer.");
}

// scenario: The help text names only the current commands
#[tokio::test]
async fn help_and_step_in_use_participant_words() {
    let fixture = started();
    let (service, discord, _db, _directory) = service(fixture);
    let user_id = user(0);
    command(&service, &user_id, SlashCommand::Help).await;
    let help = last_dm(&discord, &user_id);
    assert!(help.contains("Send the file here in this DM."), "{help}");
    assert!(help.contains("/swap stepin"), "{help}");
    // The /swap commands are guild commands, so the help says where they work.
    assert!(help.contains("in the server"), "{help}");
    assert!(!help.contains("Everything happens in this DM"), "{help}");
    for removed in ["/swap submit", "/swap schedule", "/swap fillin"] {
        assert!(!help.contains(removed), "{removed} in: {help}");
    }
    command(&service, &user_id, SlashCommand::StepIn).await;
    let step_in = last_dm(&discord, &user_id);
    assert!(step_in.contains("step in"), "{step_in}");
    assert!(!step_in.to_lowercase().contains("fill-in"), "{step_in}");
}

// scenario: The previous submitter names the final track when the final holder does not
#[test]
fn the_previous_submitter_names_the_track_without_a_track_code() {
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
    let prompt = outcome
        .effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Prompt {
                user_id,
                content,
                action: Some(swap_engine::PromptAction::Title { track_code }),
                ..
            } if user_id == &previous && track_code == &final_track => Some(content.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        prompt,
        format!("You edited track {final_track}. If nobody names it, press Name the track.")
    );
    let record =
        set_track_title_for_user_on_track(&fixture.db, EVENT, &previous, None, "Fallback", T7)
            .unwrap();
    assert_eq!(record.track_code, final_track);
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

// scenario: The previous submitter names the final track when the final holder does not
/// Every final holder submits, so each person has two tracks that wait for a
/// title: their own final track and the track they edited before.
#[tokio::test]
async fn title_without_a_code_lists_two_waiting_tracks_and_picks_none() {
    let fixture = started();
    for (index, (user_id, assignment_id, _)) in open(&fixture.db, 0).iter().enumerate() {
        edit(&fixture, user_id, assignment_id, 120 + index as u8);
    }
    let final_offers = open(&fixture.db, 1);
    for (index, (user_id, assignment_id, _)) in final_offers.iter().enumerate() {
        edit(&fixture, user_id, assignment_id, 200 + index as u8);
    }
    let (user_id, _, own_track) = final_offers[0].clone();
    let waiting = match set_track_title_for_user_on_track(
        &fixture.db,
        EVENT,
        &user_id,
        None,
        "Ambiguous",
        T7,
    ) {
        Err(swap_engine::EngineError::TitleTrackChoice(codes)) => codes,
        other => panic!("expected a track choice, got {other:?}"),
    };
    assert_eq!(waiting.len(), 2);
    assert!(waiting.contains(&own_track));

    let (service, discord, db, _directory) = service(fixture);
    service
        .process(InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i-2", "token"),
            user_id: DiscordUserId::new(user_id.clone()),
            guild_id: None,
            command: SlashCommand::Title,
            options: Default::default(),
        })
        .await
        .unwrap();
    // No silent pick: one button per waiting track.
    let answer = last_dm_message(&discord, &user_id);
    for code in &waiting {
        button(&answer.buttons, &format!("Name track {code}"));
    }
    {
        let db = db.lock().unwrap();
        assert!(
            swap_db::TrackTitleRepo::list_for_event(db.conn(), EVENT)
                .unwrap()
                .is_empty()
        );
    }
    let db = db.lock().unwrap();
    let record =
        set_track_title_for_user_on_track(&db, EVENT, &user_id, Some(&own_track), "Picked", T7)
            .unwrap();
    assert_eq!(record.track_code, own_track);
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

// Invariant 3 and D-045: the open schedule shows who edits which track code in
// each round. It never shows seed owners, titles, or comments before the reveal.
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
    let view = swap_engine::participant_schedule(&fixture.db, EVENT, &user_id, T5).unwrap();
    let cells = view.full.clone().unwrap();
    assert!(cells.iter().all(|cell| cell.round_no >= 2));
    let (service, discord, _db, _directory) = service(fixture);
    command(&service, &user_id, SlashCommand::Status).await;
    let text = last_dm(&discord, &user_id);
    for cell in &cells {
        let line = format!(
            "Round {}: track {}, edited by {}",
            cell.round_no, cell.track_code, cell.participant_name
        );
        assert!(text.contains(&line), "missing {line} in: {text}");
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

fn button<'a>(buttons: &'a [swap_discord::Button], label: &str) -> &'a swap_discord::Button {
    buttons
        .iter()
        .find(|button| button.label == label)
        .unwrap_or_else(|| panic!("no {label} button in {buttons:?}"))
}

fn labels(buttons: &[swap_discord::Button]) -> Vec<String> {
    buttons.iter().map(|button| button.label.clone()).collect()
}

/// An event in signup with no participant yet.
fn signup_open() -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    create_event_with_secret(
        &db,
        EVENT,
        "Test Swap",
        42,
        &EventSettings {
            rounds: Some(4),
            host_timezone: Some("Europe/Berlin".to_string()),
            ..EventSettings::default()
        },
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
    swap_db::MetaRepo::set(db.conn(), "host.current_event", EVENT).unwrap();
    Fixture {
        db,
        store,
        _directory: directory,
    }
}

fn participant(db: &Arc<Mutex<Db>>, user_id: &str) -> swap_db::ParticipantRecord {
    let db = db.lock().unwrap();
    swap_db::ParticipantRepo::get(db.conn(), EVENT, user_id)
        .unwrap()
        .unwrap()
}

#[tokio::test]
async fn join_asks_for_tracks_then_timezone_with_buttons() {
    let (service, discord, db, _directory) = service(signup_open());
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    // No option: the participant gets the host zone until they pick one.
    assert_eq!(participant(&db, user_id).timezone, "Europe/Berlin");

    // Step 1: the strict event has 4 rounds, so the choice is 4 to 20.
    let join = last_dm_message(&discord, user_id);
    assert!(
        join.content
            .starts_with("You're in. Now send your seed here"),
        "{}",
        join.content
    );
    let counts: Vec<String> = (4..=20).map(|count| count.to_string()).collect();
    assert_eq!(labels(&join.buttons), counts);
    assert_eq!(
        button(&join.buttons, "20").style,
        swap_discord::ButtonStyle::Primary
    );
    assert_eq!(
        button(&join.buttons, "6").style,
        swap_discord::ButtonStyle::Secondary
    );

    let six = button(&join.buttons, "6").custom_id.clone();
    press(&service, user_id, &six).await;
    // A double click is one action.
    press(&service, user_id, &six).await;
    assert_eq!(participant(&db, user_id).max_handoffs, 6);

    // Step 2: region, then zone, or Skip.
    let regions = last_reply(&discord);
    assert_eq!(
        labels(&regions.buttons),
        [
            "Europe",
            "Americas",
            "Asia/Pacific",
            "Africa/Middle East",
            "Skip"
        ]
    );
    press(
        &service,
        user_id,
        &button(&regions.buttons, "Europe").custom_id,
    )
    .await;
    let zones = last_reply(&discord);
    assert!(zones.buttons.len() <= 25);
    press(
        &service,
        user_id,
        &button(&zones.buttons, "Stockholm").custom_id,
    )
    .await;
    assert_eq!(participant(&db, user_id).timezone, "Europe/Stockholm");
    assert!(last_reply(&discord).content.contains("Europe/Stockholm"));

    press(
        &service,
        user_id,
        &button(&regions.buttons, "Skip").custom_id,
    )
    .await;
    assert_eq!(participant(&db, user_id).timezone, "Europe/Stockholm");
}

#[tokio::test]
async fn status_offers_change_buttons_and_tracks_only_before_the_lock() {
    let (signup, discord, db, _directory) = service(signup_open());
    let user_id = "user-09";
    command(&signup, user_id, SlashCommand::Join).await;
    command(&signup, user_id, SlashCommand::Status).await;
    let status = last_dm_message(&discord, user_id);
    assert_eq!(
        labels(&status.buttons),
        ["Change tracks", "Change timezone"]
    );
    press(
        &signup,
        user_id,
        &button(&status.buttons, "Change tracks").custom_id,
    )
    .await;
    assert_eq!(labels(&last_reply(&discord).buttons).len(), 17);
    drop(db);

    let fixture = started();
    let (service, discord, _db, _directory) = service(fixture);
    command(&service, &user(0), SlashCommand::Status).await;
    let status = last_dm_message(&discord, &user(0));
    assert_eq!(labels(&status.buttons), ["Change timezone"]);
}

#[tokio::test]
async fn the_title_prompt_has_a_button_that_opens_a_one_field_modal() {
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
    let discord = FakeDiscord::new();
    swap_engine::dispatch(&discord, &outcome.effects).await;
    let prompt = last_dm_message(&discord, &final_user);
    assert!(prompt.content.contains("/swap title") || prompt.content.contains("Name the track"));
    let name = button(&prompt.buttons, "Name the track").custom_id.clone();

    let (service, discord, db, _directory) = service(fixture);
    press(&service, &final_user, &name).await;
    let modals = discord.modals();
    assert_eq!(modals.len(), 1);
    let modal = modals[0].modal.clone();
    assert_eq!(modal.custom_id, name);
    let mut fields = std::collections::BTreeMap::new();
    fields.insert(modal.field_id.clone(), "Night Drive".to_string());
    for attempt in 0..2 {
        service
            .process(InboundEvent::ModalSubmit {
                interaction: InteractionRef::new(format!("m-{attempt}"), "token"),
                user_id: DiscordUserId::new(final_user.clone()),
                guild_id: None,
                custom_id: swap_discord::CustomId::parse(&modal.custom_id).unwrap(),
                fields: fields.clone(),
            })
            .await
            .unwrap();
    }
    // Each submit gets one private answer; the second one changes nothing.
    assert_eq!(discord.ephemeral_replies().len(), 2);
    let db = db.lock().unwrap();
    let titles = swap_db::TrackTitleRepo::list_for_event(db.conn(), EVENT).unwrap();
    assert_eq!(titles.len(), 1);
    assert_eq!(titles[0].track_code, final_track);
    assert_eq!(titles[0].title, "Night Drive");
}

#[tokio::test]
async fn title_command_answers_with_one_button_per_waiting_track() {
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
    let answer = last_dm_message(&discord, &user_id);
    assert_eq!(answer.buttons.len(), 2, "{answer:?}");
    assert!(
        answer
            .buttons
            .iter()
            .all(|button| button.label.starts_with("Name track "))
    );
}

#[tokio::test]
async fn extend_offers_hour_buttons_and_a_double_press_is_one_request() {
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
    let (service, discord, db, _directory) = service(fixture);
    command(&service, &user_id, SlashCommand::Extend).await;
    let answer = last_dm_message(&discord, &user_id);
    assert_eq!(
        labels(&answer.buttons),
        ["1 more hour", "6 more hours", "12 more hours"]
    );
    let six = button(&answer.buttons, "6 more hours").custom_id.clone();
    let due_before = {
        let db = db.lock().unwrap();
        AssignmentRepo::get(db.conn(), &assignment_id)
            .unwrap()
            .unwrap()
            .due_at
            .unwrap()
    };
    press(&service, &user_id, &six).await;
    press(&service, &user_id, &six).await;
    let db = db.lock().unwrap();
    let turn = AssignmentRepo::get(db.conn(), &assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(turn.due_at.unwrap(), due_before + 6 * 3_600);
    let deadline = swap_db::DeadlineRepo::get(db.conn(), &assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(deadline.extension_count, 1);
}

#[tokio::test]
async fn a_reminder_carries_the_extension_buttons() {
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
        reminder.content.contains("of your time is gone"),
        "{}",
        reminder.content
    );
    for label in [
        "1 more hour",
        "6 more hours",
        "12 more hours",
        "Leave event",
    ] {
        button(&reminder.buttons, label);
    }
}

#[tokio::test]
async fn host_commands_take_no_option_and_change_nothing_from_discord() {
    let fixture = started();
    let (service, discord, db, _directory) = service(fixture);
    for host in [SlashCommand::HostLock, SlashCommand::HostReveal] {
        command(&service, &user(0), host).await;
        assert!(
            last_dm(&discord, &user(0)).contains("host app"),
            "{host:?} must point to the host app"
        );
    }
    let db = db.lock().unwrap();
    let event = swap_db::EventRepo::get(db.conn(), EVENT).unwrap().unwrap();
    assert_eq!(event.state, swap_core::EventState::Active);
}
