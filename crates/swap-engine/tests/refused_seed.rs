//! A refused seed names the reason and the fix, and the host hears about it
//! once per message.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use swap_db::{Db, PackRecord, PackRepo};
use swap_discord::{
    DiscordChannelId, DiscordUserId, DmAttachment, FakeAttachmentFetcher, FakeDiscord,
    InboundEvent, MessageId,
};
use swap_engine::{
    DeliveryPreparer, EventSettings, FixedClock, InboundService, PreparedBytes,
    create_event_with_secret, open_seed_round,
};
use swap_files::{BlobStore, FileKind, PrepareError, RenderError};

const EVENT: &str = "evt-1";
const SECRET: &str = "0000000000000000000000000000002a";
const T0: i64 = 1_000;
const USER: &str = "user-09";

/// A preparer that cannot read the module, as when the renderer fails.
struct UnreadablePreparer;

#[async_trait]
impl DeliveryPreparer for UnreadablePreparer {
    fn prepare(
        &self,
        _bytes: &[u8],
        _kind: FileKind,
        _extension: &str,
    ) -> Result<PreparedBytes, PrepareError> {
        Err(PrepareError::Render(RenderError::Failed(
            "unreadable".to_string(),
        )))
    }
}

struct Fixture {
    db: Db,
    store: BlobStore,
    _directory: tempfile::TempDir,
}

fn fixture() -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    let settings = EventSettings {
        max_file_bytes: 8 * 1024 * 1024,
        ..EventSettings::default()
    };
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

/// Send one seed DM and drain the outbox. Returns the discord fake.
async fn send(fixture: Fixture, filename: &str, bytes: &[u8], size: u64) -> Arc<FakeDiscord> {
    send_twice(fixture, filename, bytes, size).await.0
}

/// Send the same seed DM two times, as a retry would.
async fn send_twice(
    fixture: Fixture,
    filename: &str,
    bytes: &[u8],
    size: u64,
) -> (Arc<FakeDiscord>, Arc<FakeAttachmentFetcher>) {
    let discord = Arc::new(FakeDiscord::new());
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    let url = format!("https://cdn.discordapp.com/attachments/1/2/{filename}");
    fetcher.add(&url, bytes);
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db.clone(),
        fixture.store,
        Arc::new(UnreadablePreparer),
        discord.clone(),
        fetcher.clone(),
        Arc::new(FixedClock(T0 + 10)),
    )
    .with_alert_channel(Some("alerts".to_string()));
    for _ in 0..2 {
        service
            .process(InboundEvent::DmAttachment {
                user_id: DiscordUserId::new(USER),
                channel_id: DiscordChannelId::new("dm-1"),
                message_id: MessageId::new("m-seed"),
                author_name: Some("Mira".to_string()),
                attachment: DmAttachment {
                    id: "a-seed".to_string(),
                    filename: filename.to_string(),
                    size,
                    url: url.clone(),
                },
            })
            .await
            .unwrap();
        service.drain_pending().await.unwrap();
    }
    (discord, fetcher)
}

fn participant_dms(discord: &FakeDiscord) -> Vec<String> {
    discord
        .sent_dms()
        .into_iter()
        .filter(|sent| sent.user_id == DiscordUserId::new(USER))
        .map(|sent| sent.message.content)
        .collect()
}

fn host_alerts(discord: &FakeDiscord) -> Vec<String> {
    discord
        .channel_messages()
        .into_iter()
        .filter(|sent| sent.channel_id != DiscordChannelId::new("pack"))
        .map(|sent| sent.message.content)
        .collect()
}

#[tokio::test]
async fn a_seed_above_the_size_limit_names_the_size_and_the_fix() {
    let discord = send(fixture(), "R15.it", b"IMPM", 9_532_000).await;
    let dms = participant_dms(&discord);
    assert_eq!(dms.len(), 1, "{dms:?}");
    assert_eq!(
        dms[0],
        "R15.it is 9.09 MiB. This swap accepts up to 8 MiB. Ask the host to raise the limit, or export with fewer samples."
    );
}

#[tokio::test]
async fn a_seed_with_a_wrong_extension_names_the_allowed_list() {
    let discord = send(fixture(), "R15.rar", b"IMPM", 4).await;
    let dms = participant_dms(&discord);
    assert_eq!(dms.len(), 1, "{dms:?}");
    assert_eq!(
        dms[0],
        "This swap accepts .it, .mptm, .xm, .mod, .s3m, .mtm, .669, .wav, .flac, .mp3, .ogg, .zip. R15.rar is a .rar file."
    );
}

#[tokio::test]
async fn a_seed_whose_content_does_not_match_its_name_is_refused() {
    let mut xm = b"Extended Module: ".to_vec();
    xm.resize(256, 0);
    let discord = send(fixture(), "R15.it", &xm, xm.len() as u64).await;
    let dms = participant_dms(&discord);
    assert_eq!(dms.len(), 1, "{dms:?}");
    assert_eq!(
        dms[0],
        "R15.it is named .it but its content is .xm. Export it as .xm."
    );
}

#[tokio::test]
async fn an_unreadable_seed_names_the_export_format() {
    let discord = send(fixture(), "R15.it", b"IMPM", 4).await;
    let dms = participant_dms(&discord);
    assert_eq!(dms.len(), 1, "{dms:?}");
    assert_eq!(
        dms[0],
        "The app cannot read R15.it as a tracker module. Export it again as .it."
    );
}

#[tokio::test]
async fn an_empty_seed_keeps_its_own_sentence() {
    let discord = send(fixture(), "R15.it", b"", 0).await;
    let dms = participant_dms(&discord);
    assert_eq!(
        dms[0],
        "R15.it is empty. Export the track again, or send a different file."
    );
}

#[tokio::test]
async fn a_broken_zip_keeps_its_own_sentence() {
    let discord = send(fixture(), "R15.zip", b"PK\x03\x04", 4).await;
    let dms = participant_dms(&discord);
    assert_eq!(
        dms[0],
        "R15.zip is an archive the app cannot use. Send the module files, not a zip."
    );
}

#[tokio::test]
async fn the_host_hears_about_a_refused_seed_once_per_message() {
    let (discord, _fetcher) = send_twice(fixture(), "R15.rar", b"IMPM", 4).await;
    let alerts = host_alerts(&discord);
    assert_eq!(alerts.len(), 1, "one alert per refused message: {alerts:?}");
    let alert = &alerts[0];
    for expected in [
        "Mira (user-09)",
        "R15.rar",
        ".rar",
        "Host actions: ask Mira to export the track again",
        "change the format and size limits in Settings",
    ] {
        assert!(alert.contains(expected), "missing {expected} in: {alert}");
    }
    // The alert repeats the exact reason that the participant read.
    assert_eq!(
        participant_dms(&discord)[0],
        "This swap accepts .it, .mptm, .xm, .mod, .s3m, .mtm, .669, .wav, .flac, .mp3, .ogg, .zip. R15.rar is a .rar file."
    );
}

#[tokio::test]
async fn the_host_alert_names_the_size_of_a_large_seed() {
    let discord = send(fixture(), "R15.it", b"IMPM", 9_532_000).await;
    let alerts = host_alerts(&discord);
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert!(alerts[0].contains("R15.it is 9.09 MiB."), "{}", alerts[0]);
}
