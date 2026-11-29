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

// scenario: The status command shows the turns and the due times
#[tokio::test]
async fn status_shows_the_offer_and_the_turns_in_plain_words() {
    let fixture = started();
    let offers = open(&fixture.db, 0);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    let (service, discord, db, _directory) = service(fixture);

    command(&service, &user_id, SlashCommand::Status).await;
    let text = last_dm(&discord, &user_id);
    assert!(
        text.contains("You can edit up to 20 tracks; 0 so far."),
        "{text}"
    );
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
            author_name: None,
            command: SlashCommand::Title,
            options: Default::default(),
        })
        .await
        .unwrap();
    service.drain_pending().await.unwrap();
    // No silent pick: one button per waiting track.
    let answer = dm_starting(
        &discord,
        &user_id,
        "These tracks wait for a title from you.",
    );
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

/// The DM to a user whose text starts with `start`. The outbox can deliver
/// earlier prompts in the same drain, so the last DM is not always the answer.
fn dm_starting(discord: &FakeDiscord, user_id: &str, start: &str) -> swap_discord::OutboundMessage {
    discord
        .sent_dms()
        .into_iter()
        .rfind(|sent| sent.user_id.0 == user_id && sent.message.content.starts_with(start))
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

/// A flexible classic event with 8 exchange rounds in signup, no participant.
fn flexible_signup() -> Fixture {
    signup_open_with(EventSettings {
        rounds: Some(8),
        handoff_policy: Some("Flexible".to_string()),
        host_timezone: Some("Europe/Berlin".to_string()),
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

/// Join, set one claim cap through the menu, and stop at the region step.
async fn join_and_pick(service: &InboundService, discord: &FakeDiscord, user_id: &str, cap: &str) {
    command(service, user_id, SlashCommand::Join).await;
    let join = last_dm_message(discord, user_id);
    press(
        service,
        user_id,
        &button(&join.buttons, "Set a lower limit").custom_id,
    )
    .await;
    let menu = last_reply(discord).select.expect("the lower limit menu");
    choose(service, user_id, &menu.custom_id, cap).await;
}

/// A choice in the claim cap select menu.
async fn choose(service: &InboundService, user_id: &str, custom_id: &str, value: &str) {
    service
        .process(InboundEvent::Select {
            interaction: InteractionRef::new("s-1", "token"),
            user_id: DiscordUserId::new(user_id),
            guild_id: None,
            custom_id: swap_discord::CustomId::parse(custom_id).unwrap(),
            values: vec![value.to_string()],
        })
        .await
        .unwrap();
}

/// A submit of the one-field claim cap form.
async fn submit_cap(service: &InboundService, user_id: &str, custom_id: &str, value: &str) {
    let mut fields = std::collections::BTreeMap::new();
    fields.insert("cap".to_string(), value.to_string());
    service
        .process(InboundEvent::ModalSubmit {
            interaction: InteractionRef::new("c-1", "token"),
            user_id: DiscordUserId::new(user_id),
            guild_id: None,
            custom_id: swap_discord::CustomId::parse(custom_id).unwrap(),
            fields,
        })
        .await
        .unwrap();
}

const REGIONS: [&str; 5] = [
    "Europe",
    "Americas",
    "Asia/Pacific",
    "Africa/Middle East",
    "Skip",
];

// scenario: The join DM asks for the claim cap and the timezone with buttons
#[tokio::test]
async fn the_join_dm_states_the_maximum_and_offers_a_lower_limit() {
    let (service, discord, db, _directory) = service(flexible_signup());
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    let join = last_dm_message(&discord, user_id);
    assert!(
        join.content
            .starts_with("You're in. Now send your seed here"),
        "{}",
        join.content
    );
    assert!(
        join.content.contains(
            "You will edit up to 8 tracks. They arrive one at a time. Want a lower limit?"
        ),
        "{}",
        join.content
    );
    // The maximum is the default, so the DM asks one question with two answers.
    assert_eq!(
        labels(&join.buttons),
        ["Keep the maximum", "Set a lower limit"]
    );
    assert_eq!(join.buttons.len(), 2, "the DM holds no number buttons");
    assert_eq!(
        button(&join.buttons, "Keep the maximum").style,
        swap_discord::ButtonStyle::Primary
    );
    assert!(join.select.is_none());
    assert_eq!(participant(&db, user_id).max_handoffs, 8);
}

#[tokio::test]
async fn a_member_who_presses_nothing_keeps_the_maximum() {
    let (service, _discord, db, _directory) = service(flexible_signup());
    command(&service, "user-09", SlashCommand::Join).await;
    assert_eq!(participant(&db, "user-09").max_handoffs, 8);
    assert_eq!(claim_cap_audits(&db), 0, "the default records nothing");
}

#[tokio::test]
async fn keep_the_maximum_continues_to_the_region_step() {
    let (service, discord, db, _directory) = service(flexible_signup());
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    let keep = button(
        &last_dm_message(&discord, user_id).buttons,
        "Keep the maximum",
    )
    .custom_id
    .clone();
    press(&service, user_id, &keep).await;
    press(&service, user_id, &keep).await;
    assert_eq!(participant(&db, user_id).max_handoffs, 8);
    assert_eq!(claim_cap_audits(&db), 0, "the same cap twice is one change");
    let reply = last_reply(&discord);
    assert!(
        reply
            .content
            .starts_with("Saved. You can edit up to 8 tracks."),
        "{}",
        reply.content
    );
    assert_eq!(labels(&reply.buttons), REGIONS);
}

#[tokio::test]
async fn the_lower_limit_menu_lists_only_the_possible_caps() {
    let (service, discord, _db, _directory) = service(flexible_signup());
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    press(
        &service,
        user_id,
        &button(
            &last_dm_message(&discord, user_id).buttons,
            "Set a lower limit",
        )
        .custom_id
        .clone(),
    )
    .await;
    let reply = last_reply(&discord);
    let menu = reply.select.expect("the lower limit menu");
    let values: Vec<String> = menu
        .options
        .iter()
        .map(|option| option.value.clone())
        .collect();
    assert_eq!(values, ["1", "2", "3", "4", "5", "6", "7"]);
    assert_eq!(menu.options[0].label, "Up to 1 track");
    assert_eq!(menu.options[6].label, "Up to 7 tracks");
    assert_eq!(labels(&reply.buttons), ["Other number…"]);
    // An impossible value, and the maximum itself, never appear in the menu.
    assert!(!values.iter().any(|value| value == "8"));
    assert!(!values.iter().any(|value| value.parse::<u32>().unwrap() > 8));
}

#[tokio::test]
async fn a_menu_pick_sets_the_claim_cap_one_time() {
    let (service, discord, db, _directory) = service(flexible_signup());
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    press(
        &service,
        user_id,
        &button(
            &last_dm_message(&discord, user_id).buttons,
            "Set a lower limit",
        )
        .custom_id
        .clone(),
    )
    .await;
    let menu = last_reply(&discord).select.expect("the lower limit menu");
    choose(&service, user_id, &menu.custom_id, "3").await;
    assert_eq!(participant(&db, user_id).max_handoffs, 3);
    assert_eq!(claim_cap_audits(&db), 1);
    let reply = last_reply(&discord);
    assert_eq!(
        reply.content,
        "Saved. You can edit up to 3 tracks. Now pick your region for quiet hours, or press Skip."
    );
    assert_eq!(labels(&reply.buttons), REGIONS);

    choose(&service, user_id, &menu.custom_id, "3").await;
    assert_eq!(participant(&db, user_id).max_handoffs, 3);
    assert_eq!(claim_cap_audits(&db), 1, "the same cap twice is one change");
}

#[tokio::test]
async fn the_other_number_form_accepts_a_cap_in_range() {
    let (service, discord, db, _directory) = service(flexible_signup());
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    press(
        &service,
        user_id,
        &button(
            &last_dm_message(&discord, user_id).buttons,
            "Set a lower limit",
        )
        .custom_id
        .clone(),
    )
    .await;
    let other = button(&last_reply(&discord).buttons, "Other number…")
        .custom_id
        .clone();
    press(&service, user_id, &other).await;
    let modal = discord
        .modals()
        .last()
        .expect("the claim cap form")
        .modal
        .clone();
    assert_eq!(modal.title, "Set a lower limit");
    assert_eq!(modal.field_id, "cap");
    assert_eq!(modal.label, "A number from 1 to 8");

    submit_cap(&service, user_id, &modal.custom_id, "5").await;
    assert_eq!(participant(&db, user_id).max_handoffs, 5);
    assert_eq!(claim_cap_audits(&db), 1);
    assert!(
        last_reply(&discord)
            .content
            .starts_with("Saved. You can edit up to 5 tracks."),
        "{}",
        last_reply(&discord).content
    );
}

#[tokio::test]
async fn the_form_refuses_a_number_above_the_editing_rounds() {
    let (service, discord, db, _directory) = service(flexible_signup());
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    submit_cap(
        &service,
        user_id,
        &cap_modal_id(&service, &discord, user_id).await,
        "12",
    )
    .await;
    let reply = last_reply(&discord);
    assert_eq!(
        reply.content,
        "This event has 8 editing rounds, so pick up to 8 tracks."
    );
    assert!(reply.buttons.is_empty());
    assert_eq!(participant(&db, user_id).max_handoffs, 8);
    assert_eq!(claim_cap_audits(&db), 0);
}

#[tokio::test]
async fn the_form_refuses_text() {
    let (service, discord, db, _directory) = service(flexible_signup());
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    submit_cap(
        &service,
        user_id,
        &cap_modal_id(&service, &discord, user_id).await,
        "eight",
    )
    .await;
    assert_eq!(
        last_reply(&discord).content,
        "Enter a whole number from 1 to 8."
    );
    assert_eq!(participant(&db, user_id).max_handoffs, 8);
}

#[tokio::test]
async fn a_menu_pick_and_the_same_form_value_record_one_cap() {
    let (service, discord, db, _directory) = service(flexible_signup());
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    press(
        &service,
        user_id,
        &button(
            &last_dm_message(&discord, user_id).buttons,
            "Set a lower limit",
        )
        .custom_id
        .clone(),
    )
    .await;
    let menu = last_reply(&discord).select.expect("the lower limit menu");
    choose(&service, user_id, &menu.custom_id, "3").await;
    submit_cap(
        &service,
        user_id,
        &cap_modal_id(&service, &discord, user_id).await,
        "3",
    )
    .await;
    assert_eq!(participant(&db, user_id).max_handoffs, 3);
    assert_eq!(claim_cap_audits(&db), 1, "one value, one record");
    assert!(
        last_reply(&discord)
            .content
            .starts_with("Saved. You can edit up to 3 tracks."),
        "{}",
        last_reply(&discord).content
    );
}

/// The custom id of the claim cap form, reached through the join DM.
async fn cap_modal_id(service: &InboundService, discord: &FakeDiscord, user_id: &str) -> String {
    let lower = button(
        &last_dm_message(discord, user_id).buttons,
        "Set a lower limit",
    )
    .custom_id
    .clone();
    press(service, user_id, &lower).await;
    let other = button(&last_reply(discord).buttons, "Other number…")
        .custom_id
        .clone();
    press(service, user_id, &other).await;
    discord
        .modals()
        .last()
        .expect("the claim cap form")
        .modal
        .custom_id
        .clone()
}

#[tokio::test]
async fn a_strict_event_has_no_lower_limit() {
    let (service, discord, db, _directory) = service(signup_open());
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    let join = last_dm_message(&discord, user_id);
    assert!(
        join.content
            .contains("You will edit up to 4 tracks. They arrive one at a time."),
        "{}",
        join.content
    );
    assert!(!join.content.contains("Want a lower limit?"));
    assert!(join.select.is_none());
    assert_eq!(labels(&join.buttons), REGIONS);
    assert_eq!(participant(&db, user_id).max_handoffs, 4);
}

// scenario: The member picks a timezone by region and zone
#[tokio::test]
async fn a_new_member_skips_then_picks_a_timezone() {
    let (service, discord, db, _directory) = service(flexible_signup());
    let user_id = "user-09";
    join_and_pick(&service, &discord, user_id, "6").await;
    let regions = last_reply(&discord);

    // Skip on a new member keeps the host zone and names it.
    press(
        &service,
        user_id,
        &button(&regions.buttons, "Skip").custom_id,
    )
    .await;
    assert_eq!(participant(&db, user_id).timezone, "Europe/Berlin");
    assert_eq!(
        last_reply(&discord).content,
        "Skipped. Quiet hours follow Europe/Berlin."
    );

    press(
        &service,
        user_id,
        &button(&regions.buttons, "Europe").custom_id,
    )
    .await;
    let zones = last_reply(&discord);
    assert!(!zones.buttons.is_empty() && zones.buttons.len() <= 25);
    press(
        &service,
        user_id,
        &button(&zones.buttons, "Stockholm").custom_id,
    )
    .await;
    assert_eq!(participant(&db, user_id).timezone, "Europe/Stockholm");
    assert_eq!(
        last_reply(&discord).content,
        "Saved. Quiet hours follow Europe/Stockholm."
    );
}

fn async_signup() -> Fixture {
    signup_open_with(EventSettings {
        mode: swap_engine::Mode::Async,
        async_expected_songs: Some(6),
        ..EventSettings::default()
    })
}

// scenario: An async join skips the claim cap step
#[tokio::test]
async fn an_async_join_starts_at_the_region_step() {
    let (service, discord, _db, _directory) = service(async_signup());
    command(&service, "user-09", SlashCommand::Join).await;
    let join = last_dm_message(&discord, "user-09");
    assert_eq!(labels(&join.buttons), REGIONS);
    assert!(join.select.is_none());
    assert!(
        join.content
            .contains("You will edit up to 6 tracks. They arrive one at a time."),
        "{}",
        join.content
    );
    assert!(!join.content.contains("lower limit"));
}

#[tokio::test]
async fn status_states_the_maximum_and_the_real_count() {
    let (service, discord, _db, _directory) = service(flexible_signup());
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    let keep = button(
        &last_dm_message(&discord, user_id).buttons,
        "Keep the maximum",
    )
    .custom_id
    .clone();
    press(&service, user_id, &keep).await;
    command(&service, user_id, SlashCommand::Status).await;
    let status = last_dm_message(&discord, user_id);
    assert!(
        status
            .content
            .starts_with("You can edit up to 8 tracks; 0 so far."),
        "{}",
        status.content
    );
    assert_eq!(
        labels(&status.buttons),
        ["Change tracks", "Change timezone"]
    );
}

// scenario: The status command offers to change the choices
#[tokio::test]
async fn status_offers_both_changes_before_the_signups_close() {
    let (service, discord, _db, _directory) = service(flexible_signup());
    command(&service, "user-09", SlashCommand::Join).await;
    command(&service, "user-09", SlashCommand::Status).await;
    let status = last_dm_message(&discord, "user-09");
    assert_eq!(
        labels(&status.buttons),
        ["Change tracks", "Change timezone"]
    );
    press(
        &service,
        "user-09",
        &button(&status.buttons, "Change tracks").custom_id,
    )
    .await;
    // The same menu as the join question, not a second implementation.
    let menu = last_reply(&discord).select.expect("the lower limit menu");
    assert_eq!(menu.options.len(), 7);
    assert_eq!(labels(&last_reply(&discord).buttons), ["Other number…"]);
}

// scenario: The status command offers only the timezone after the signups close
#[tokio::test]
async fn status_offers_only_the_timezone_after_close_or_in_async() {
    let (svc, discord, _db, _directory) = service(started());
    command(&svc, &user(0), SlashCommand::Status).await;
    assert_eq!(
        labels(&last_dm_message(&discord, &user(0)).buttons),
        ["Change timezone"]
    );

    let (service, discord, _db, _directory) = service(async_signup());
    command(&service, "user-09", SlashCommand::Join).await;
    command(&service, "user-09", SlashCommand::Status).await;
    assert_eq!(
        labels(&last_dm_message(&discord, "user-09").buttons),
        ["Change timezone"]
    );
}

#[tokio::test]
async fn a_strict_event_offers_no_change_tracks_button() {
    let (service, discord, _db, _directory) = service(signup_open());
    command(&service, "user-09", SlashCommand::Join).await;
    command(&service, "user-09", SlashCommand::Status).await;
    assert_eq!(
        labels(&last_dm_message(&discord, "user-09").buttons),
        ["Change timezone"]
    );
}

// scenario: An old Change tracks button does nothing after the signups close
#[tokio::test]
async fn an_old_change_tracks_button_does_nothing_after_close() {
    let fixture = flexible_signup();
    let (service, discord, db, _directory) = service(fixture);
    let user_id = "user-09";
    command(&service, user_id, SlashCommand::Join).await;
    let lower = button(
        &last_dm_message(&discord, user_id).buttons,
        "Set a lower limit",
    )
    .custom_id
    .clone();
    press(&service, user_id, &lower).await;
    let menu = last_reply(&discord).select.expect("the lower limit menu");
    command(&service, user_id, SlashCommand::Status).await;
    let change = button(&last_dm_message(&discord, user_id).buttons, "Change tracks")
        .custom_id
        .clone();
    {
        let db = db.lock().unwrap();
        db.conn()
            .execute("UPDATE events SET state = 'active' WHERE id = ?1", [EVENT])
            .unwrap();
    }
    for old in [&change, &lower] {
        press(&service, user_id, old).await;
        let reply = last_reply(&discord);
        assert_eq!(
            reply.content,
            "Signups are closed, so you cannot change the number of tracks now."
        );
        assert!(reply.buttons.is_empty());
    }
    choose(&service, user_id, &menu.custom_id, "3").await;
    assert_eq!(
        last_reply(&discord).content,
        "Signups are closed, so you cannot change the number of tracks now."
    );
    assert_eq!(participant(&db, user_id).max_handoffs, 8);
    assert_eq!(claim_cap_audits(&db), 0);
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
        format!("Your edit closes track {final_track}. Press Name the track to give it a title.")
    );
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

// scenario: The previous submitter names the final track when the final holder does not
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
    let answer = dm_starting(
        &discord,
        &user_id,
        "These tracks wait for a title from you.",
    );
    assert_eq!(
        answer.content,
        "These tracks wait for a title from you. Pick one."
    );
    assert_eq!(answer.buttons.len(), 2, "{answer:?}");
    assert!(
        answer
            .buttons
            .iter()
            .all(|button| button.label.starts_with("Name track "))
    );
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

const HOURS: [&str; 3] = ["1 more hour", "6 more hours", "12 more hours"];

// scenario: A double press of an extension button is one request
#[tokio::test]
async fn extend_offers_hour_buttons_and_a_double_press_is_one_request() {
    let (service, discord, db, _directory, user_id, assignment_id) = held_track().await;
    command(&service, &user_id, SlashCommand::Extend).await;
    let answer = last_dm_message(&discord, &user_id);
    assert_eq!(labels(&answer.buttons), HOURS);
    let six = button(&answer.buttons, "6 more hours").custom_id.clone();
    let due_before = due_of(&db, &assignment_id);
    press(&service, &user_id, &six).await;
    press(&service, &user_id, &six).await;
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
    let six = button(&last_dm_message(&discord, &user_id).buttons, "6 more hours")
        .custom_id
        .clone();
    command(&svc, &user_id, SlashCommand::Status).await;
    let change_zone = button(
        &last_dm_message(&discord, &user_id).buttons,
        "Change timezone",
    )
    .custom_id
    .clone();
    let stranger = if user_id == user(1) { user(2) } else { user(1) };
    let due_before = due_of(&db, &assignment_id);
    // In a private-thread fallback any member can press; the press names them.
    press(&svc, &stranger, &six).await;
    assert_eq!(due_of(&db, &assignment_id), due_before);
    press(&svc, &stranger, &change_zone).await;
    let reply = last_reply(&discord);
    assert_eq!(
        reply.content,
        "These buttons belong to another participant. Nothing changed."
    );
    assert!(reply.buttons.is_empty());

    // The claim cap and zone buttons are bound to the participant too.
    let (service, discord, db, _directory) = service(flexible_signup());
    command(&service, "user-09", SlashCommand::Join).await;
    let lower = button(
        &last_dm_message(&discord, "user-09").buttons,
        "Set a lower limit",
    )
    .custom_id
    .clone();
    command(&service, "user-10", SlashCommand::Join).await;
    press(&service, "user-10", &lower).await;
    assert_eq!(participant(&db, "user-09").max_handoffs, 8);
    assert_eq!(participant(&db, "user-10").max_handoffs, 8);
    assert_eq!(
        last_reply(&discord).content,
        "These buttons belong to another participant. Nothing changed."
    );
}

// scenario: An old extension button without hours shows the hour buttons
#[tokio::test]
async fn an_old_extension_button_without_hours_shows_the_hour_buttons() {
    let (service, discord, db, _directory, user_id, assignment_id) = held_track().await;
    let due_before = due_of(&db, &assignment_id);
    let old = swap_discord::CustomId::new(EVENT, swap_discord::Action::Extend, None).unwrap();
    press(&service, &user_id, &old.to_string()).await;
    assert_eq!(due_of(&db, &assignment_id), due_before);
    let reply = last_reply(&discord);
    assert_eq!(labels(&reply.buttons), HOURS);
}

// scenario: The extension hours are buttons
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
    let mut expected = HOURS.map(str::to_string).to_vec();
    expected.push("Leave event".to_string());
    assert_eq!(labels(&reminder.buttons), expected);
}
