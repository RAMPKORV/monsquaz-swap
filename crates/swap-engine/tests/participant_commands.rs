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
            Effect::Dm { user_id, content } if user_id == &previous => Some(content.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        prompt,
        format!(
            "You edited track {final_track}. If nobody names it, run /swap title in the server."
        )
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
    let mut options = std::collections::BTreeMap::new();
    options.insert("title".to_string(), "Ambiguous".to_string());
    service
        .process(InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i-2", "token"),
            user_id: DiscordUserId::new(user_id.clone()),
            guild_id: None,
            command: SlashCommand::Title,
            options,
        })
        .await
        .unwrap();
    let text = last_dm(&discord, &user_id);
    for code in &waiting {
        assert!(text.contains(code.as_str()), "{text}");
    }
    assert!(text.contains("track option"), "{text}");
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
