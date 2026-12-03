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
    Effect, EventSettings, FixedClock, InboundService, JoinRequest, PassthroughPreparer, claim,
    create_event_with_secret, generate_schedule, join_with_seed, lock_roster, open_round,
    open_seed_round, start_event,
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
        let link = swap_discord::link_in(content).expect("the message holds a link");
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
        .send_link(&user(0), "m-1", &format!("my edit: <{url}>"))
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
        dms.iter().any(|dm| dm.contains("Got version 2 of your")),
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
