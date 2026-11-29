//! D-087: the starter file sets the track format; setup asks for no file types.

use swap_db::{Db, EventRepo, MetaRepo};
use swap_engine::{
    EngineError, EventSettings, JoinRequest, PassthroughPreparer, create_event_with_secret,
    join_with_seed, open_seed_round, upload_pack,
};
use swap_files::{BlobStore, FileError};

const EVENT: &str = "evt-format";
const T0: i64 = 1_000;

fn it_bytes() -> Vec<u8> {
    let mut bytes = b"IMPM".to_vec();
    bytes.resize(64, 1);
    bytes
}

fn xm_bytes() -> Vec<u8> {
    let mut bytes = b"Extended Module: ".to_vec();
    bytes.resize(64, 0);
    bytes
}

fn event(pack_type: &str) -> (Db, BlobStore, tempfile::TempDir) {
    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    let settings = EventSettings {
        pack_type: Some(pack_type.to_string()),
        track_format: Some("xm".to_string()),
        ..EventSettings::default()
    };
    create_event_with_secret(&db, EVENT, "Format Swap", 7, &settings, None, T0).unwrap();
    MetaRepo::set(db.conn(), "host.current_event", EVENT).unwrap();
    (db, store, directory)
}

fn settings(db: &Db) -> EventSettings {
    let event = EventRepo::get(db.conn(), EVENT).unwrap().unwrap();
    serde_json::from_str(&event.settings_json).unwrap()
}

fn seed(db: &Db, store: &BlobStore, filename: &str, bytes: &[u8]) -> Result<(), EngineError> {
    join_with_seed(
        db,
        store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: "user-01",
            display_name: "User 1",
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename,
            bytes,
        },
        T0 + 10,
    )
    .map(|_| ())
}

// scenario: The template starter file sets the track format
#[test]
fn a_template_starter_file_sets_the_track_format() {
    let (db, store, _directory) = event("Module template + samples");
    let outcome = upload_pack(&db, &store, EVENT, "start.it", &it_bytes(), T0).unwrap();
    assert_eq!(outcome.track_format.as_deref(), Some("it"));
    assert_eq!(settings(&db).track_format.as_deref(), Some("it"));
}

#[test]
fn a_template_starter_pack_without_a_module_is_refused() {
    let (db, store, _directory) = event("Module template + samples");
    let error = upload_pack(&db, &store, EVENT, "start.wav", b"RIFF\0\0\0\0WAVE", T0).unwrap_err();
    assert!(matches!(error, EngineError::File(FileError::NoTemplate)));
    assert_eq!(settings(&db).track_format.as_deref(), Some("xm"));
}

#[test]
fn a_samples_only_pack_keeps_the_chosen_format() {
    let (db, store, _directory) = event("Samples only");
    let outcome = upload_pack(&db, &store, EVENT, "samples.zip", b"PK\x05\x06", T0).unwrap();
    assert_eq!(outcome.track_format, None);
    assert_eq!(settings(&db).track_format.as_deref(), Some("xm"));
}

#[test]
fn a_seed_in_another_format_is_refused_with_the_track_format() {
    let (db, store, _directory) = event("Module template + samples");
    upload_pack(&db, &store, EVENT, "start.it", &it_bytes(), T0).unwrap();
    open_seed_round(&db, EVENT, T0 + 1_000_000, None, T0).unwrap();
    let error = seed(&db, &store, "seed.xm", &xm_bytes()).unwrap_err();
    assert!(
        matches!(
            &error,
            EngineError::WrongTrackFormat { required, submitted }
                if required == "it" && submitted == "xm"
        ),
        "{error:?}"
    );
    seed(&db, &store, "seed.it", &it_bytes()).unwrap();
}

#[test]
fn the_round_one_post_names_the_track_format() {
    let (db, store, _directory) = event("Module template + samples");
    upload_pack(&db, &store, EVENT, "start.it", &it_bytes(), T0).unwrap();
    let outcome = open_seed_round(&db, EVENT, T0 + 1_000_000, Some("chan"), T0).unwrap();
    let post = outcome
        .effects
        .iter()
        .find_map(|effect| match effect {
            swap_engine::Effect::Channel { content, .. } => Some(content.clone()),
            _ => None,
        })
        .unwrap();
    assert!(post.contains("as an .it file"), "{post}");
}

fn blob_count(path: &std::path::Path) -> usize {
    std::fs::read_dir(path)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| {
                    let path = entry.path();
                    if path.is_dir() { blob_count(&path) } else { 1 }
                })
                .sum()
        })
        .unwrap_or(0)
}

fn inbound(
    db: Db,
    store: &BlobStore,
    fetcher: std::sync::Arc<swap_discord::FakeAttachmentFetcher>,
) -> (
    swap_engine::InboundService,
    std::sync::Arc<swap_discord::FakeDiscord>,
    std::sync::Arc<std::sync::Mutex<Db>>,
) {
    use std::sync::{Arc, Mutex};
    let discord = Arc::new(swap_discord::FakeDiscord::new());
    let db = Arc::new(Mutex::new(db));
    let service = swap_engine::InboundService::new(
        db.clone(),
        store.clone(),
        Arc::new(PassthroughPreparer),
        discord.clone(),
        fetcher,
        Arc::new(swap_engine::FixedClock(T0 + 10)),
    );
    (service, discord, db)
}

fn template_event_open(channel: Option<&str>) -> (Db, BlobStore, tempfile::TempDir, String) {
    let (db, store, directory) = event("Module template + samples");
    upload_pack(&db, &store, EVENT, "start.it", &it_bytes(), T0).unwrap();
    let outcome = open_seed_round(&db, EVENT, T0 + 1_000_000, channel, T0).unwrap();
    let post = outcome
        .effects
        .iter()
        .find_map(|effect| match effect {
            swap_engine::Effect::Channel { content, .. } => Some(content.clone()),
            _ => None,
        })
        .unwrap_or_default();
    (db, store, directory, post)
}

// scenario: A seed in another format is refused
#[tokio::test]
async fn a_seed_dm_in_another_format_is_refused_with_the_track_format() {
    use swap_discord::{
        DiscordChannelId, DiscordUserId, DmAttachment, FakeAttachmentFetcher, InboundEvent,
        MessageId,
    };
    let (db, store, directory, _) = template_event_open(None);
    let url = "https://cdn.discordapp.com/attachments/1/2/seed.xm";
    let fetcher = std::sync::Arc::new(FakeAttachmentFetcher::new());
    fetcher.add(url, &xm_bytes());
    let (service, discord, db) = inbound(db, &store, fetcher);
    service
        .process(InboundEvent::DmAttachment {
            user_id: DiscordUserId::new("user-xm"),
            channel_id: DiscordChannelId::new("dm-1"),
            message_id: MessageId::new("m-seed"),
            author_name: Some("Ari".to_string()),
            attachment: DmAttachment {
                id: "a-seed".to_string(),
                filename: "seed.xm".to_string(),
                size: xm_bytes().len() as u64,
                url: url.to_string(),
            },
        })
        .await
        .unwrap();
    service.drain_pending().await.unwrap();
    assert!(
        discord
            .sent_dms()
            .iter()
            .any(|dm| dm.message.content
                == "This swap uses .it files. Send your track as an .it file."),
        "{:?}",
        discord.sent_dms()
    );
    // Only the starter pack is in the content store.
    assert_eq!(blob_count(&directory.path().join("blobs")), 1);
    let db = db.lock().unwrap();
    assert!(
        swap_db::TrackRepo::list_for_event(db.conn(), EVENT)
            .unwrap()
            .is_empty()
    );
    assert!(
        swap_db::ParticipantRepo::get(db.conn(), EVENT, "user-xm")
            .unwrap()
            .is_none_or(|participant| participant.membership != swap_core::Membership::Seeded)
    );
}

// scenario: Participant messages name the track format
#[tokio::test]
async fn the_signup_help_claim_and_round_one_messages_name_the_track_format() {
    use swap_discord::{
        DiscordUserId, FakeAttachmentFetcher, InboundEvent, InteractionRef, SlashCommand,
    };

    let (db, store, _directory, post) = template_event_open(Some("chan"));
    assert!(post.contains("as an .it file"), "{post}");

    // Four seeds, so the claim of the first exchange round can run.
    for index in 0..4u8 {
        let mut bytes = it_bytes();
        bytes[5] = index;
        join_with_seed(
            &db,
            &store,
            &PassthroughPreparer,
            &JoinRequest {
                event_id: EVENT,
                user_id: &format!("user-{index}"),
                display_name: &format!("User {index}"),
                timezone: "Europe/Stockholm",
                max_handoffs: 20,
                filename: "seed.it",
                bytes: &bytes,
            },
            T0 + 1,
        )
        .unwrap();
    }

    let (service, discord, db) = inbound(
        db,
        &store,
        std::sync::Arc::new(FakeAttachmentFetcher::new()),
    );
    for (command, id) in [
        (SlashCommand::Join, "i-join"),
        (SlashCommand::Help, "i-help"),
    ] {
        service
            .process(InboundEvent::SlashCommand {
                interaction: InteractionRef::new(id, "token"),
                user_id: DiscordUserId::new("user-new"),
                guild_id: None,
                command,
                options: Default::default(),
            })
            .await
            .unwrap();
    }
    service.drain_pending().await.unwrap();
    let dms = discord.sent_dms();
    assert!(
        dms.iter()
            .any(|dm| dm.message.content.contains("Send one seed as an .it file")),
        "{dms:?}"
    );
    assert!(
        dms.iter()
            .any(|dm| dm.message.content.starts_with("This swap uses .it files.")),
        "{dms:?}"
    );

    let db = db.lock().unwrap();
    swap_engine::lock_roster(&db, EVENT, T0 + 2).unwrap();
    swap_engine::generate_schedule(&db, EVENT, T0 + 3).unwrap();
    swap_engine::start_event(&db, EVENT, T0 + 4).unwrap();
    let opened = swap_engine::open_round(&db, EVENT, 0, T0 + 5).unwrap();
    let (user_id, assignment_id) = opened
        .effects
        .iter()
        .find_map(|effect| match effect {
            swap_engine::Effect::Offer {
                user_id,
                assignment_id,
                ..
            } => Some((user_id.clone(), assignment_id.clone())),
            _ => None,
        })
        .unwrap();
    let claimed = swap_engine::claim(&db, &store, EVENT, &assignment_id, &user_id, T0 + 6).unwrap();
    let caption = claimed
        .effects
        .iter()
        .find_map(|effect| match effect {
            swap_engine::Effect::TrackFile { caption, .. } => Some(caption.clone()),
            _ => None,
        })
        .unwrap();
    assert!(caption.contains("as an .it file"), "{caption}");
}
