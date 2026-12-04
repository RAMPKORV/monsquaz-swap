//! D-120: a participant can send a direct https file link instead of an
//! attachment. The bot checks the link, downloads the bytes through the
//! attachment fetcher port, and runs the normal intake. The link itself never
//! reaches a participant, and the audit log keeps only the host.

use std::sync::{Arc, Mutex};

use swap_db::{
    AuditRepo, Db, FileRepo, MetaRepo, PackRecord, PackRepo, ParticipantRepo, TrackRepo,
};
use swap_discord::{
    AttachmentError, DiscordChannelId, DiscordUserId, DmAttachment, FakeAttachmentFetcher,
    FakeDiscord, InboundEvent, MessageId,
};
use swap_engine::{
    Effect, EventSettings, FixedClock, InboundService, JoinRequest, PassthroughPreparer,
    SubmitRequest, claim, create_event_with_secret, generate_schedule, join_with_seed, lock_roster,
    open_round, open_seed_round, pause_event, start_event,
};
use swap_files::BlobStore;

const EVENT: &str = "evt-link";
const SECRET: &str = "0000000000000000000000000000003a";
const T0: i64 = 1_000;
const T1: i64 = 2_000;
const T2: i64 = 2_100;
const T3: i64 = 2_200;
const T4: i64 = 2_300;
const T5: i64 = 2_400;

fn seed_bytes(tag: u8) -> Vec<u8> {
    let mut bytes = b"IMPM".to_vec();
    bytes.push(tag);
    bytes.resize(64, tag);
    bytes
}

struct Harness {
    db: Arc<Mutex<Db>>,
    store: BlobStore,
    discord: Arc<FakeDiscord>,
    fetcher: Arc<FakeAttachmentFetcher>,
    service: InboundService,
    _directory: tempfile::TempDir,
}

impl Harness {
    fn new(db: Db, store: BlobStore, directory: tempfile::TempDir) -> Self {
        let db = Arc::new(Mutex::new(db));
        let discord = Arc::new(FakeDiscord::new());
        let fetcher = Arc::new(FakeAttachmentFetcher::new());
        let service = InboundService::new(
            db.clone(),
            store.clone(),
            Arc::new(PassthroughPreparer),
            discord.clone(),
            fetcher.clone(),
            Arc::new(FixedClock(T5)),
        );
        Self {
            db,
            store,
            discord,
            fetcher,
            service,
            _directory: directory,
        }
    }

    /// An event with an open Round 1 and no participant yet.
    fn seed_round() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let db = Db::open_in_memory().unwrap();
        open_event(&db, &store);
        Self::new(db, store, directory)
    }

    /// A started event where `user-00` claimed a track. Returns the track.
    fn claimed() -> (Self, String) {
        let directory = tempfile::tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let db = Db::open_in_memory().unwrap();
        open_event(&db, &store);
        for index in 0..3 {
            join_with_seed(
                &db,
                &store,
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
        lock_roster(&db, EVENT, T1).unwrap();
        generate_schedule(&db, EVENT, T2).unwrap();
        start_event(&db, EVENT, T3).unwrap();
        let (assignment_id, track_code) = open_round(&db, EVENT, 0, T4)
            .unwrap()
            .effects
            .iter()
            .find_map(|effect| match effect {
                Effect::Offer {
                    user_id,
                    assignment_id,
                    track_code,
                    ..
                } if *user_id == user(0) => Some((assignment_id.clone(), track_code.clone())),
                _ => None,
            })
            .expect("user 0 gets an offer");
        claim(&db, &store, EVENT, &assignment_id, &user(0), T4).unwrap();
        (Self::new(db, store, directory), track_code)
    }

    async fn send_link(&self, user_id: &str, message_id: &str, content: &str) {
        let link = swap_discord::single_link(content).expect("the message is one link");
        self.service
            .process(InboundEvent::DmAttachment {
                user_id: DiscordUserId::new(user_id),
                channel_id: DiscordChannelId::new("dm-1"),
                message_id: MessageId::new(message_id),
                author_name: None,
                author_handle: None,
                attachment: DmAttachment::link(link),
            })
            .await
            .unwrap();
        self.service.drain_pending().await.unwrap();
    }

    fn versions(&self, track_code: &str) -> usize {
        FileRepo::list_for_track(self.db.lock().unwrap().conn(), EVENT, track_code)
            .unwrap()
            .len()
    }

    fn dms_to(&self, user_id: &str) -> Vec<String> {
        self.discord
            .sent_dms()
            .into_iter()
            .filter(|sent| sent.user_id.0 == user_id)
            .map(|sent| sent.message.content)
            .collect()
    }

    fn link_audit(&self) -> Vec<String> {
        AuditRepo::list_for_event(self.db.lock().unwrap().conn(), EVENT)
            .unwrap()
            .into_iter()
            .filter(|entry| entry.action == "File link used")
            .map(|entry| entry.detail_json)
            .collect()
    }

    /// Send one refused link and prove that nothing was stored and the
    /// participant got exactly the expected answer.
    async fn assert_refused(&self, track_code: &str, content: &str, expected: &str) {
        let before = self.versions(track_code);
        self.send_link(&user(0), "m-refused", content).await;
        assert_eq!(self.versions(track_code), before, "no file is stored");
        let dms = self.dms_to(&user(0));
        assert!(
            dms.iter().any(|dm| dm.ends_with(expected)),
            "expected {expected:?} in {dms:?}"
        );
        assert!(
            swap_db::ProcessedAttachmentRepo::is_processed(
                self.db.lock().unwrap().conn(),
                &user(0),
                "m-refused",
                "link"
            )
            .unwrap(),
            "a refused link is not fetched again"
        );
    }
}

fn user(index: usize) -> String {
    format!("user-{index:02}")
}

fn open_event(db: &Db, store: &BlobStore) {
    create_event_with_secret(
        db,
        EVENT,
        "Link Swap",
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
            id: "pack-link".to_string(),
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
    open_seed_round(db, EVENT, T0 + 1_000_000, None, T0).unwrap();
    MetaRepo::set(db.conn(), "host.current_event", EVENT).unwrap();
}

// scenario: The bot downloads an external link
#[tokio::test]
async fn a_link_edit_is_stored_like_an_attachment() {
    let (harness, track_code) = Harness::claimed();
    let url = "https://files.example.com/download?id=9&token=s3cret";
    let edit = seed_bytes(77);
    harness.fetcher.add(url, &edit);

    harness
        .send_link(&user(0), "m-1", &format!(" <{url}> "))
        .await;

    // The intake stored the bytes by hash as version 2 of the track.
    let versions =
        FileRepo::list_for_track(harness.db.lock().unwrap().conn(), EVENT, &track_code).unwrap();
    assert_eq!(versions.len(), 2);
    let stored = versions.last().unwrap();
    assert_eq!(stored.sha256, swap_files::sha256_hex(&edit));
    assert_eq!(harness.store.read(&stored.sha256).unwrap(), edit);
    // The link has no file name, so the bytes name the type.
    assert_eq!(stored.extension, "it");

    let dms = harness.dms_to(&user(0));
    assert!(
        dms.iter().any(|dm| dm.contains("Got your file for your")),
        "{dms:?}"
    );
    for dm in harness.discord.sent_dms() {
        assert!(
            !dm.message.content.contains("files.example.com")
                && !dm.message.content.contains("s3cret"),
            "a participant message holds the link: {}",
            dm.message.content
        );
    }

    let audit = harness.link_audit();
    assert_eq!(audit.len(), 1);
    assert!(
        audit[0].contains("\"host\":\"files.example.com\""),
        "{audit:?}"
    );
    assert!(audit[0].contains("downloaded"), "{audit:?}");
    assert!(
        !audit[0].contains("s3cret") && !audit[0].contains("download?id"),
        "the audit keeps only the host: {audit:?}"
    );
}

// D-123: in the private fallback thread a message that mentions the bot and
// holds only a link is read like a DM link. R4 participant S4: a thread file
// never moves the DM read cursor.
// scenario: A link in the private thread counts like a DM link
#[tokio::test]
async fn a_thread_link_edit_is_stored_like_a_dm_link() {
    let (harness, track_code) = Harness::claimed();
    swap_db::FallbackThreadRepo::insert(
        harness.db.lock().unwrap().conn(),
        EVENT,
        &user(0),
        "thread-0",
        T0,
    )
    .unwrap();
    let url = "https://files.example.com/edit.it";
    harness.fetcher.add(url, &seed_bytes(55));
    // The adapter maps "<@bot> <link>" in a thread to this event.
    harness
        .service
        .process(InboundEvent::ThreadAttachment {
            user_id: DiscordUserId::new(user(0)),
            channel_id: DiscordChannelId::new("thread-0"),
            message_id: MessageId::new("m-thread"),
            author_name: None,
            author_handle: None,
            attachment: DmAttachment::link(url),
        })
        .await
        .unwrap();
    harness.service.drain_pending().await.unwrap();
    assert_eq!(harness.versions(&track_code), 2, "the link edit is stored");
    assert!(
        swap_db::DmCursorRepo::get(harness.db.lock().unwrap().conn(), &user(0))
            .unwrap()
            .is_none_or(|cursor| cursor.channel_id != "thread-0"
                && cursor.last_seen_message_id.as_deref() != Some("m-thread")),
        "a thread message must not move the DM cursor"
    );
}

// scenario: A link can carry a seed
#[tokio::test]
async fn a_link_seed_joins_the_member() {
    let harness = Harness::seed_round();
    let url = "https://files.example.com/My%20Seed.it";
    harness.fetcher.add(url, &seed_bytes(9));

    harness.send_link("user-new", "m-seed", url).await;

    let db = harness.db.lock().unwrap();
    assert!(
        ParticipantRepo::get(db.conn(), EVENT, "user-new")
            .unwrap()
            .is_some(),
        "the member joins"
    );
    let track = TrackRepo::list_for_event(db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|track| track.owner_id == "user-new")
        .expect("the seed is stored");
    let files = FileRepo::list_for_track(db.conn(), EVENT, &track.code).unwrap();
    assert_eq!(files[0].sha256, swap_files::sha256_hex(&seed_bytes(9)));
}

// R9-1: a newcomer's seed during a paused signup goes through the same seed
// intake as a seed in an open signup. It is stored, not refused.
// scenario: A newcomer seed during a paused signup is stored
#[tokio::test]
async fn a_newcomer_seed_during_a_paused_signup_is_stored() {
    let harness = Harness::seed_round();
    pause_event(&harness.db.lock().unwrap(), EVENT, T0 + 10).unwrap();
    let url = "https://files.example.com/paused-seed.it";
    harness.fetcher.add(url, &seed_bytes(9));
    harness.send_link("user-new", "m-paused-seed", url).await;
    let db = harness.db.lock().unwrap();
    assert!(
        ParticipantRepo::get(db.conn(), EVENT, "user-new")
            .unwrap()
            .is_some(),
        "the paused signup takes the newcomer"
    );
    let track = TrackRepo::list_for_event(db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|track| track.owner_id == "user-new")
        .expect("the paused seed is stored");
    let files = FileRepo::list_for_track(db.conn(), EVENT, &track.code).unwrap();
    assert_eq!(files[0].sha256, swap_files::sha256_hex(&seed_bytes(9)));
}

// scenario: The bot refuses a link that is not https
#[tokio::test]
async fn an_http_link_is_refused() {
    let (harness, track) = Harness::claimed();
    harness
        .fetcher
        .add("http://files.example.com/a.it", &seed_bytes(1));
    harness
        .assert_refused(
            &track,
            "http://files.example.com/a.it",
            swap_engine::copy::LINK_NOT_HTTPS,
        )
        .await;
}

// scenario: The bot refuses a Discord file link
#[tokio::test]
async fn a_discord_file_link_is_refused() {
    let (harness, track) = Harness::claimed();
    let url = "https://cdn.discordapp.com/attachments/1/2/a.it";
    harness.fetcher.add(url, &seed_bytes(1));
    harness
        .assert_refused(&track, url, swap_engine::copy::LINK_DISCORD)
        .await;
}

// scenario: The bot refuses a link to a private address
#[tokio::test]
async fn a_private_address_link_is_refused() {
    let (harness, track) = Harness::claimed();
    let url = "https://169.254.169.254/latest/a.it";
    harness.fetcher.add(url, &seed_bytes(1));
    harness
        .assert_refused(&track, url, swap_engine::copy::LINK_PRIVATE)
        .await;
}

// scenario: The bot refuses a link with too many redirects
#[tokio::test]
async fn a_link_with_too_many_redirects_is_refused() {
    let (harness, track) = Harness::claimed();
    harness.fetcher.fail_next(AttachmentError::TooManyRedirects);
    harness
        .assert_refused(
            &track,
            "https://files.example.com/a.it",
            swap_engine::copy::LINK_REDIRECTS,
        )
        .await;
}

// scenario: The bot refuses a link file over the event limit
#[tokio::test]
async fn a_link_file_over_the_limit_is_refused() {
    let (harness, track) = Harness::claimed();
    let url = "https://files.example.com/huge.it";
    let limit = EventSettings::default().max_file_bytes;
    let mut huge = seed_bytes(1);
    huge.resize(usize::try_from(limit).unwrap() + 1, 0);
    harness.fetcher.add(url, &huge);
    harness
        .assert_refused(&track, url, &swap_engine::copy::link_too_large(limit))
        .await;
}

// scenario: The bot refuses a link that opens a web page
#[tokio::test]
async fn a_link_to_a_web_page_is_refused() {
    let (harness, track) = Harness::claimed();
    // A share page that says it is a module file: the bytes decide.
    let url = "https://files.example.com/share/a.it";
    harness
        .fetcher
        .add(url, b"<!doctype html><html><body>Sign in</body></html>");
    harness
        .assert_refused(&track, url, swap_engine::copy::LINK_WEB_PAGE)
        .await;
    let audit = harness.link_audit();
    assert!(audit[0].contains("web_page"), "{audit:?}");
}

// ---------------------------------------------------------------------------
// D-121: who can send a link, what the bot says while it downloads, and a
// file for a person who holds two open turns.

fn link_event(user_id: &str, message_id: &str, url: &str) -> InboundEvent {
    InboundEvent::DmAttachment {
        user_id: DiscordUserId::new(user_id),
        channel_id: DiscordChannelId::new("dm-1"),
        message_id: MessageId::new(message_id),
        author_name: None,
        author_handle: None,
        attachment: DmAttachment::link(url),
    }
}

fn button(user_id: &str, custom_id: &str) -> InboundEvent {
    InboundEvent::Button {
        interaction: swap_discord::InteractionRef::new("i-1", "token"),
        user_id: DiscordUserId::new(user_id),
        guild_id: None,
        custom_id: swap_discord::CustomId::parse(custom_id).unwrap(),
    }
}

// D-122 (amends D-121): a link at a time with no open turn gets the answer
// that an attachment gets, and the bot downloads nothing.
// scenario: The bot answers a link from a person who cannot send a file now
#[tokio::test]
async fn a_link_without_an_open_turn_gets_the_attachment_answer() {
    let (harness, _) = Harness::claimed();
    let url = "https://files.example.com/a.it";
    harness.fetcher.add(url, &seed_bytes(5));
    harness
        .fetcher
        .add("https://cdn.example/a.it", &seed_bytes(6));
    // A stranger, and user 1 who holds an offer but no claimed turn.
    for (person, attached) in [("user-stranger", "user-other"), ("user-01", "user-02")] {
        harness
            .service
            .process(link_event(person, &format!("m-{person}"), url))
            .await
            .unwrap();
        harness
            .service
            .process(InboundEvent::DmAttachment {
                user_id: DiscordUserId::new(attached),
                channel_id: DiscordChannelId::new("dm-2"),
                message_id: MessageId::new(format!("m-{attached}")),
                author_name: None,
                author_handle: None,
                attachment: DmAttachment {
                    id: "a-1".to_string(),
                    filename: "a.it".to_string(),
                    url: "https://cdn.example/a.it".to_string(),
                    size: 64,
                },
            })
            .await
            .unwrap();
        harness.service.drain_pending().await.unwrap();
        let link = harness.dms_to(person);
        let file = harness.dms_to(attached);
        assert_eq!(link.last(), file.last(), "the same answer: {link:?}");
        assert!(
            link.iter()
                .all(|dm| !dm.ends_with(swap_engine::copy::LINK_DOWNLOADING)),
            "{link:?}"
        );
    }
    assert!(harness.link_audit().is_empty(), "no download");
}

// scenario: The bot says that it downloads a link
#[tokio::test]
async fn a_link_download_starts_with_a_short_answer() {
    let (harness, track) = Harness::claimed();
    let url = "https://files.example.com/a.it";
    harness.fetcher.add(url, &seed_bytes(78));
    harness.send_link(&user(0), "m-ack", url).await;
    let dms = harness.dms_to(&user(0));
    let ack = dms
        .iter()
        .position(|dm| dm.ends_with(swap_engine::copy::LINK_DOWNLOADING))
        .unwrap_or_else(|| panic!("{dms:?}"));
    let receipt = dms
        .iter()
        .position(|dm| dm.contains("Got your file for your"))
        .unwrap_or_else(|| panic!("{dms:?}"));
    assert!(ack < receipt, "{dms:?}");
    assert_eq!(harness.versions(&track), 2);
}

// scenario: The bot refuses a link file of a type that the event does not take
#[tokio::test]
async fn a_link_with_an_unknown_file_type_gets_a_true_refusal() {
    let (harness, track) = Harness::claimed();
    let url = "https://files.example.com/a.pdf";
    harness.fetcher.add(url, b"%PDF-1.4 not a track at all");
    harness
        .assert_refused(
            &track,
            url,
            &swap_engine::copy::link_unknown_type(&EventSettings::default().track_extensions()),
        )
        .await;
    let dms = harness.dms_to(&user(0));
    assert!(!dms.iter().any(|dm| dm.contains("web page")), "{dms:?}");
}

/// A fetcher that holds every link download until the test opens the gate.
struct GatedFetcher {
    gate: tokio::sync::Semaphore,
    bytes: Vec<u8>,
}

#[async_trait::async_trait]
impl swap_discord::AttachmentFetcher for GatedFetcher {
    async fn fetch(&self, _url: &str, _max: u64) -> Result<Vec<u8>, AttachmentError> {
        Err(AttachmentError::InvalidUrl)
    }

    async fn fetch_link(&self, _url: &str, _max: u64) -> Result<Vec<u8>, AttachmentError> {
        let _permit = self.gate.acquire().await.unwrap();
        Ok(self.bytes.clone())
    }
}

// scenario: A slow link does not hold the person's buttons
#[tokio::test]
async fn a_slow_link_does_not_hold_the_persons_buttons() {
    use swap_discord::InboundHandler;
    let (harness, track) = Harness::claimed();
    let fetcher = Arc::new(GatedFetcher {
        gate: tokio::sync::Semaphore::new(0),
        bytes: seed_bytes(79),
    });
    let service = InboundService::new(
        harness.db.clone(),
        harness.store.clone(),
        Arc::new(PassthroughPreparer),
        harness.discord.clone(),
        fetcher.clone(),
        Arc::new(FixedClock(T5)),
    );
    service
        .handle(link_event(
            &user(0),
            "m-slow",
            "https://files.example.com/a.it",
        ))
        .await
        .unwrap();
    service
        .handle(button(&user(0), &format!("swap:{EVENT}:offer_help:")))
        .await
        .unwrap();
    let mut answered = false;
    for _ in 0..200 {
        if !harness.discord.ephemeral_replies().is_empty() {
            answered = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(answered, "the press is answered while the link downloads");
    assert_eq!(harness.versions(&track), 1, "the link is still downloading");
    fetcher.gate.add_permits(1);
    for _ in 0..200 {
        if harness.versions(&track) == 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(harness.versions(&track), 2, "the link file is stored");
    service.stop_queues().await;
}

/// A Discord snowflake id for a send time, so the order check sees a real
/// message time.
fn snowflake(seconds: i64) -> String {
    const DISCORD_EPOCH_MS: i64 = 1_420_070_400_000;
    let millis = seconds * 1_000 - DISCORD_EPOCH_MS;
    ((millis as u64) << 22).to_string()
}

/// A fetcher that serves one attachment and holds the link until the test
/// opens the gate, so the link finishes after the attachment.
struct RaceFetcher {
    gate: tokio::sync::Semaphore,
    link_bytes: Vec<u8>,
    attachment_bytes: Vec<u8>,
}

#[async_trait::async_trait]
impl swap_discord::AttachmentFetcher for RaceFetcher {
    async fn fetch(&self, _url: &str, _max: u64) -> Result<Vec<u8>, AttachmentError> {
        Ok(self.attachment_bytes.clone())
    }

    async fn fetch_link(&self, _url: &str, _max: u64) -> Result<Vec<u8>, AttachmentError> {
        let _permit = self.gate.acquire().await.unwrap();
        Ok(self.link_bytes.clone())
    }
}

// R8 link order: an older link that finishes after a newer attachment must
// not replace it. The file order follows the message send time.
// scenario: An older link cannot replace a newer attachment
#[tokio::test]
async fn an_older_link_cannot_replace_a_newer_attachment() {
    use swap_discord::InboundHandler;
    let (harness, track) = Harness::claimed();
    // Ten seconds apart: both come from Discord snowflakes, so no host-clock
    // skew applies to their order (D-127).
    let older = snowflake(1_764_400_000);
    let newer = snowflake(1_764_400_010);
    let link_bytes = seed_bytes(81);
    let attachment_bytes = seed_bytes(82);
    let fetcher = Arc::new(RaceFetcher {
        gate: tokio::sync::Semaphore::new(0),
        link_bytes: link_bytes.clone(),
        attachment_bytes: attachment_bytes.clone(),
    });
    let service = InboundService::new(
        harness.db.clone(),
        harness.store.clone(),
        Arc::new(PassthroughPreparer),
        harness.discord.clone(),
        fetcher.clone(),
        Arc::new(FixedClock(T5)),
    );
    service
        .handle(link_event(
            &user(0),
            &older,
            "https://files.example.com/older.it",
        ))
        .await
        .unwrap();
    service
        .process(InboundEvent::DmAttachment {
            user_id: DiscordUserId::new(user(0)),
            channel_id: DiscordChannelId::new("dm-1"),
            message_id: MessageId::new(&newer),
            author_name: None,
            author_handle: None,
            attachment: DmAttachment {
                id: "a-newer".to_string(),
                filename: "newer.it".to_string(),
                url: "https://cdn.example/newer.it".to_string(),
                size: attachment_bytes.len() as u64,
            },
        })
        .await
        .unwrap();
    let mut stored = 0;
    for _ in 0..200 {
        stored = harness.versions(&track);
        if stored == 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(stored, 2, "the newer attachment is stored first");
    fetcher.gate.add_permits(1);
    let mut answered = false;
    for _ in 0..200 {
        service.drain_pending().await.unwrap();
        if harness
            .dms_to(&user(0))
            .iter()
            .any(|dm| dm.contains("older than the latest file"))
        {
            answered = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(answered, "the older link gets one answer");
    assert_eq!(harness.versions(&track), 2, "the newer file stays");
    let files = FileRepo::list_for_track(harness.db.lock().unwrap().conn(), EVENT, &track).unwrap();
    let stored_bytes = harness.store.read(&files.last().unwrap().sha256).unwrap();
    assert_eq!(stored_bytes, attachment_bytes, "the newer bytes stay");
    service.stop_queues().await;
}

// R9-6: a newer host add also blocks an older participant link, because the
// file order guard records every insert path.
// scenario: An older link cannot replace a newer host file
#[tokio::test]
async fn an_older_link_cannot_replace_a_newer_host_file() {
    use swap_discord::InboundHandler;
    let (harness, track) = Harness::claimed();
    let host_bytes = seed_bytes(83);
    let host_now = 1_764_401_000;
    // The bot received a message 50 s before the host add, so the host
    // barrier sits above every message that arrived before it (R10-1).
    harness
        .service
        .handle(InboundEvent::DmText {
            user_id: DiscordUserId::new(user(0)),
            channel_id: DiscordChannelId::new("dm-1"),
            message_id: MessageId::new(snowflake(host_now - 50)),
        })
        .await
        .unwrap();
    swap_engine::submit_for_participant(
        &harness.db.lock().unwrap(),
        &harness.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &user(0),
            filename: "host.it",
            bytes: &host_bytes,
        },
        host_now,
    )
    .unwrap();
    assert_eq!(harness.versions(&track), 2, "the host correction is in");
    let meta = swap_db::MetaRepo::get(
        harness.db.lock().unwrap().conn(),
        &format!("file.source:{EVENT}:{track}"),
    )
    .unwrap();
    let received: i64 = snowflake(host_now - 50).parse().unwrap();
    let expected = (received + 1).to_string();
    assert_eq!(
        meta.as_deref(),
        Some(expected.as_str()),
        "the host order is recorded above the received message"
    );
    let older = snowflake(host_now - 100);
    let url = "https://files.example.com/older-host.it";
    let older_bytes = seed_bytes(84);
    harness.fetcher.add(url, &older_bytes);
    harness
        .send_link(&user(0), &older, &format!(" <{url}> "))
        .await;
    assert_eq!(
        harness.versions(&track),
        2,
        "the older link does not replace the host file"
    );
    let files = FileRepo::list_for_track(harness.db.lock().unwrap().conn(), EVENT, &track).unwrap();
    let stored_bytes = harness.store.read(&files.last().unwrap().sha256).unwrap();
    assert_eq!(stored_bytes, host_bytes, "the host bytes stay");
    assert!(
        harness
            .dms_to(&user(0))
            .iter()
            .any(|dm| dm.contains("older than the latest file")),
        "{:?}",
        harness.dms_to(&user(0))
    );
    harness.service.stop_queues().await;
}

// R11: with no received message the host insert clock is the only order, so
// an older link still cannot replace the host file. The tradeoff is that a
// host clock ahead of Discord can reject a newer link until the first
// message arrives.
// scenario: An unprimed host add blocks an older link
#[tokio::test]
async fn an_unprimed_host_add_blocks_an_older_link() {
    let (harness, track) = Harness::claimed();
    let host_bytes = seed_bytes(88);
    let host_now = 1_764_401_000;
    swap_engine::submit_for_participant(
        &harness.db.lock().unwrap(),
        &harness.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &user(0),
            filename: "host.it",
            bytes: &host_bytes,
        },
        host_now,
    )
    .unwrap();
    assert_eq!(harness.versions(&track), 2, "the host correction is in");
    let meta = swap_db::MetaRepo::get(
        harness.db.lock().unwrap().conn(),
        &format!("file.source:{EVENT}:{track}"),
    )
    .unwrap();
    let expected = snowflake(host_now);
    assert_eq!(
        meta.as_deref(),
        Some(expected.as_str()),
        "the host clock is the only order with no received message"
    );
    let older = snowflake(host_now - 100);
    let url = "https://files.example.com/older-unprimed.it";
    let older_bytes = seed_bytes(89);
    harness.fetcher.add(url, &older_bytes);
    harness
        .send_link(&user(0), &older, &format!(" <{url}> "))
        .await;
    assert_eq!(
        harness.versions(&track),
        2,
        "the older link does not replace the host file"
    );
    let files = FileRepo::list_for_track(harness.db.lock().unwrap().conn(), EVENT, &track).unwrap();
    let stored_bytes = harness.store.read(&files.last().unwrap().sha256).unwrap();
    assert_eq!(stored_bytes, host_bytes, "the host bytes stay");
    assert!(
        harness
            .dms_to(&user(0))
            .iter()
            .any(|dm| dm.contains("older than the latest file")),
        "{:?}",
        harness.dms_to(&user(0))
    );
}

// R10-1: the host clock can be behind Discord. A link that the bot received
// before the host add must not replace the host file, because the host source
// ranks above every received message.
// scenario: A link received before a host add cannot replace the host file
#[tokio::test]
async fn a_link_received_before_a_host_add_cannot_replace_it_with_a_skewed_clock() {
    use swap_discord::InboundHandler;
    let (harness, track) = Harness::claimed();
    // The host clock is 300 s behind Discord. The link was sent 200 s after
    // the host clock reads, but before the host add in real time.
    let host_now = 1_764_401_000;
    let older = snowflake(host_now + 200);
    let host_bytes = seed_bytes(85);
    let fetcher = Arc::new(RaceFetcher {
        gate: tokio::sync::Semaphore::new(0),
        link_bytes: seed_bytes(84),
        attachment_bytes: Vec::new(),
    });
    let service = InboundService::new(
        harness.db.clone(),
        harness.store.clone(),
        Arc::new(PassthroughPreparer),
        harness.discord.clone(),
        fetcher.clone(),
        Arc::new(FixedClock(T5)),
    );
    service
        .handle(link_event(
            &user(0),
            &older,
            "https://files.example.com/slow-host.it",
        ))
        .await
        .unwrap();
    // The link is received and waits on the gate. The host adds a file while
    // it downloads; the host barrier must rank above the received link.
    swap_engine::submit_for_participant(
        &harness.db.lock().unwrap(),
        &harness.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &user(0),
            filename: "host.it",
            bytes: &host_bytes,
        },
        host_now,
    )
    .unwrap();
    fetcher.gate.add_permits(1);
    let mut answered = false;
    for _ in 0..200 {
        service.drain_pending().await.unwrap();
        if harness
            .dms_to(&user(0))
            .iter()
            .any(|dm| dm.contains("older than the latest file"))
        {
            answered = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(answered, "the older link gets one answer");
    assert_eq!(harness.versions(&track), 2, "the host file stays alone");
    let files = FileRepo::list_for_track(harness.db.lock().unwrap().conn(), EVENT, &track).unwrap();
    let stored_bytes = harness.store.read(&files.last().unwrap().sha256).unwrap();
    assert_eq!(stored_bytes, host_bytes, "the host bytes stay");
    service.stop_queues().await;
}

// R10-1: the host clock can be ahead of Discord. A newer link must still
// replace the host file, because the host barrier follows the Discord clock.
// scenario: A newer link after a host add is not rejected
#[tokio::test]
async fn a_newer_link_after_a_host_add_is_not_rejected_by_a_clock_ahead() {
    use swap_discord::InboundHandler;
    let (harness, track) = Harness::claimed();
    // The host clock is 300 s ahead of Discord. The bot received a message
    // 100 s before the host add, so the host barrier sits at Discord time.
    let real_now = 1_764_401_000;
    let host_now = real_now + 300;
    harness
        .service
        .handle(InboundEvent::DmText {
            user_id: DiscordUserId::new(user(0)),
            channel_id: DiscordChannelId::new("dm-1"),
            message_id: MessageId::new(snowflake(real_now - 100)),
        })
        .await
        .unwrap();
    let host_bytes = seed_bytes(86);
    swap_engine::submit_for_participant(
        &harness.db.lock().unwrap(),
        &harness.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &user(0),
            filename: "host.it",
            bytes: &host_bytes,
        },
        host_now,
    )
    .unwrap();
    // The link is sent 60 s after the host add in real time. It is newer than
    // the host barrier even though the host clock reads further ahead.
    let newer = snowflake(real_now + 60);
    let newer_bytes = seed_bytes(87);
    let url = "https://files.example.com/newer-host.it";
    harness.fetcher.add(url, &newer_bytes);
    harness
        .send_link(&user(0), &newer, &format!(" <{url}> "))
        .await;
    assert!(
        harness.versions(&track) >= 3,
        "the newer link replaces the host file"
    );
    let files = FileRepo::list_for_track(harness.db.lock().unwrap().conn(), EVENT, &track).unwrap();
    let stored_bytes = harness.store.read(&files.last().unwrap().sha256).unwrap();
    assert_eq!(stored_bytes, newer_bytes, "the newer link bytes stay");
    harness.service.stop_queues().await;
}

// D-121: a submitted link after the deadline is not downloaded, and the
// answer matches the attachment path.
// scenario: A submitted link after the deadline is not downloaded
#[tokio::test]
async fn a_submitted_link_after_the_deadline_is_not_downloaded() {
    let (harness, track) = Harness::claimed();
    let assignment = {
        let db = harness.db.lock().unwrap();
        swap_db::AssignmentRepo::latest_for_participant(db.conn(), EVENT, &user(0))
            .unwrap()
            .unwrap()
    };
    let bytes = seed_bytes(83);
    swap_engine::submit(
        &harness.db.lock().unwrap(),
        &harness.store,
        &PassthroughPreparer,
        &swap_engine::SubmitRequest {
            event_id: EVENT,
            user_id: &user(0),
            filename: "edit.it",
            bytes: &bytes,
        },
        T4 + 10,
    )
    .unwrap();
    {
        let db = harness.db.lock().unwrap();
        db.conn()
            .execute(
                "UPDATE assignments SET due_at = ?2 WHERE id = ?1",
                rusqlite::params![&assignment.id, T4 - 10_000],
            )
            .unwrap();
    }
    let url = "https://files.example.com/late.it";
    harness.fetcher.add(url, &seed_bytes(84));
    harness
        .send_link(&user(0), &snowflake(1_764_402_000), url)
        .await;
    let mut answered = false;
    for _ in 0..200 {
        if harness
            .dms_to(&user(0))
            .iter()
            .any(|dm| dm.contains("The deadline for this track passed"))
        {
            answered = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert!(answered, "the participant gets the attachment answer");
    assert!(harness.link_audit().is_empty(), "no download");
    assert_eq!(harness.versions(&track), 2, "no version is added");
    let dms = harness.dms_to(&user(0));
    assert!(
        dms.iter()
            .any(|dm| dm
                .contains("The deadline for this track passed, so this file was not stored.")),
        "{dms:?}"
    );
}

// D-121: a submitted link before the deadline stores a newer version.
// scenario: A submitted link before the deadline stores a newer version
#[tokio::test]
async fn a_submitted_link_before_the_deadline_stores_a_newer_version() {
    let (harness, track) = Harness::claimed();
    let bytes = seed_bytes(85);
    swap_engine::submit(
        &harness.db.lock().unwrap(),
        &harness.store,
        &PassthroughPreparer,
        &swap_engine::SubmitRequest {
            event_id: EVENT,
            user_id: &user(0),
            filename: "edit.it",
            bytes: &bytes,
        },
        T4 + 10,
    )
    .unwrap();
    let url = "https://files.example.com/newer.it";
    harness.fetcher.add(url, &seed_bytes(86));
    harness
        .send_link(&user(0), &snowflake(1_764_403_000), url)
        .await;
    let mut stored = 2;
    for _ in 0..200 {
        stored = harness.versions(&track);
        if stored == 3 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(stored, 3, "the newer link is stored");
}
