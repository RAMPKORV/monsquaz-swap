//! Kick, ban, and block people in advance (D-110, MSW-304).
//!
//! A block keeps one person out of the swap: of every event of this host, or
//! of one event. A ban from the Participants row is a block plus the removal.
//! The tests read like the rules:
//!
//! - a ban removes every account of the person, revokes the turn they hold,
//!   and blocks each account; the seed and the edits stay;
//! - the host chooses at the ban whether the credits name the person;
//! - a blocked person cannot join, seed, be added, or be restored, and gets one
//!   neutral reply to a command and no answer to a DM or a file;
//! - a block for one event does not touch another event;
//! - an unblock lets the person in again.

use std::sync::{Arc, Mutex};

use swap_core::{AssignmentStatus, Membership};
use swap_db::{
    AssignmentRepo, AuditRepo, BlockRepo, Db, DeliveryRepo, FileRepo, LinkRepo, MetaRepo,
    PackRecord, PackRepo, ParticipantRepo, ProcessedAttachmentRepo, TrackCommentRecord,
    TrackCommentRepo, TrackRepo,
};
use swap_discord::{
    DiscordChannelId, DiscordUserId, DmAttachment, FakeAttachmentFetcher, FakeDiscord,
    InboundEvent, InteractionRef, MessageId, SlashCommand,
};
use swap_engine::blocks::{BLOCKED_TEXT, BlockRequest, block, is_blocked, unblock};
use swap_engine::leave::restore_removed;
use swap_engine::{
    EngineError, EventSettings, FixedClock, InboundService, JoinRequest, PassthroughPreparer,
    RemoveReason, claim, create_event_with_secret, generate_schedule, join_with_seed,
    link_accounts, lock_roster, open_round, open_seed_round, remove_event, reveal_package,
    start_event_accepting_gaps,
};
use swap_files::BlobStore;

const EVENT: &str = "evt-block";
const OTHER: &str = "evt-other";
const SECRET: &str = "0000000000000000000000000000002d";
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

fn user(index: usize) -> String {
    format!("user-{index:02}")
}

fn seed_bytes(tag: u8) -> Vec<u8> {
    let mut bytes = b"IMPM".to_vec();
    bytes.push(tag);
    bytes.resize(64, tag);
    bytes
}

fn new_event(db: &Db, store: &BlobStore, event_id: &str) {
    create_event_with_secret(
        db,
        event_id,
        "Block Swap",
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
            id: format!("pack-{event_id}"),
            event_id: event_id.to_string(),
            filename: "pack.zip".to_string(),
            sha256: blob.sha256.clone(),
            size: blob.size,
            storage_path: blob.relative_path.clone(),
            created_at: T0,
            locked_at: None,
        },
    )
    .unwrap();
    open_seed_round(db, event_id, T0 + 1_000_000, None, T0).unwrap();
}

fn join(
    db: &Db,
    store: &BlobStore,
    event_id: &str,
    user_id: &str,
    tag: u8,
) -> Result<(), EngineError> {
    join_with_seed(
        db,
        store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id,
            user_id,
            display_name: &format!("Name {user_id}"),
            timezone: "UTC",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &seed_bytes(tag),
        },
        T0 + 10,
    )
    .map(|_| ())
}

impl Fixture {
    fn seeded(people: usize) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let db = Db::open(directory.path().join("swap.db")).unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        new_event(&db, &store, EVENT);
        MetaRepo::set(db.conn(), "host.current_event", EVENT).unwrap();
        for index in 0..people {
            join(&db, &store, EVENT, &user(index), index as u8).unwrap();
        }
        Self {
            db,
            store,
            _directory: directory,
        }
    }

    /// Four people, the plan, and round 2 open: every person holds an offer.
    fn running() -> Self {
        let fixture = Self::seeded(4);
        lock_roster(&fixture.db, EVENT, T1).unwrap();
        generate_schedule(&fixture.db, EVENT, T2).unwrap();
        start_event_accepting_gaps(&fixture.db, EVENT, None, T3).unwrap();
        open_round(&fixture.db, EVENT, 0, T3).unwrap();
        fixture
    }

    fn membership(&self, user_id: &str) -> Membership {
        ParticipantRepo::get(self.db.conn(), EVENT, user_id)
            .unwrap()
            .unwrap()
            .membership
    }

    fn ban(
        &self,
        user_id: &str,
        every_event: bool,
        hide_credit: bool,
    ) -> swap_engine::blocks::BlockOutcome {
        block(
            &self.db,
            &BlockRequest {
                event_id: Some(EVENT),
                user_id,
                display_name: "Name",
                every_event,
                hide_credit,
                note: "spam in the server",
            },
            T4,
        )
        .unwrap()
    }
}

// scenario: The host bans a participant during the event
#[test]
fn a_ban_removes_the_person_revokes_the_held_turn_and_keeps_the_seed() {
    let fixture = Fixture::running();
    let banned = user(1);
    let turn = AssignmentRepo::latest_for_participant(fixture.db.conn(), EVENT, &banned)
        .unwrap()
        .unwrap();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &turn.id,
        &banned,
        T3 + 5,
    )
    .unwrap();

    let outcome = fixture.ban(&banned, false, false);
    assert_eq!(outcome.blocked, std::slice::from_ref(&banned));
    assert_eq!(outcome.removed, std::slice::from_ref(&banned));
    assert_eq!(fixture.membership(&banned), Membership::Removed);
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &turn.id)
            .unwrap()
            .unwrap()
            .status,
        AssignmentStatus::Revoked
    );
    assert!(is_blocked(fixture.db.conn(), EVENT, &banned).unwrap());
    // The seed stays in the album: the file of the banned person's track is
    // still the version 1 that they sent.
    let seed_track = swap_db::TrackRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|track| track.owner_id == banned)
        .unwrap();
    assert_eq!(
        FileRepo::list_for_track(fixture.db.conn(), EVENT, &seed_track.code)
            .unwrap()
            .len(),
        1
    );
    // The host log names the ban, its scope, and the note.
    let audit = AuditRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let ban = audit
        .iter()
        .find(|entry| entry.action == "Participant banned")
        .expect("the ban is in the log");
    assert!(
        ban.detail_json.contains("\"scope\":\"event\""),
        "{}",
        ban.detail_json
    );
    assert!(
        ban.detail_json.contains("spam in the server"),
        "{}",
        ban.detail_json
    );
}

// scenario: A ban covers every linked account of the person
#[test]
fn a_ban_covers_every_linked_account() {
    let fixture = Fixture::seeded(4);
    link_accounts(&fixture.db, EVENT, &user(1), &user(2), T0 + 20).unwrap();
    let outcome = fixture.ban(&user(2), true, false);
    let mut blocked = outcome.blocked.clone();
    blocked.sort();
    assert_eq!(blocked, [user(1), user(2)]);
    for account in [user(1), user(2)] {
        assert_eq!(fixture.membership(&account), Membership::Removed);
        assert!(BlockRepo::covers_every_event(fixture.db.conn(), &account).unwrap());
    }
    assert_eq!(fixture.membership(&user(3)), Membership::Seeded);
    assert_eq!(
        LinkRepo::accounts(fixture.db.conn(), EVENT, &user(3)).unwrap(),
        [user(3)]
    );
}

// scenario: The host chooses whether the credits name a banned person
#[test]
fn the_host_chooses_whether_the_credits_name_a_banned_person() {
    let shown = Fixture::seeded(3);
    shown.ban(&user(1), false, false);
    let named = reveal_package(&shown.db, EVENT).unwrap();
    assert!(
        named
            .album
            .iter()
            .any(|track| track.seed_owner_name == format!("Name {}", user(1)))
    );

    let hidden = Fixture::seeded(3);
    hidden.ban(&user(1), false, true);
    let package = reveal_package(&hidden.db, EVENT).unwrap();
    assert!(
        !package
            .album
            .iter()
            .any(|track| track.seed_owner_name.contains(&user(1))),
        "the name is out of the credits"
    );
    assert!(
        package
            .album
            .iter()
            .any(|track| track.seed_owner_name == "Removed participant")
    );
}

// scenario: A removed participant's comment says "a removed participant"
#[test]
fn a_removed_participants_comment_keeps_the_text_without_a_name() {
    let fixture = Fixture::seeded(2);
    let track = TrackRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|track| track.owner_id == user(1))
        .expect("the second person seeded a track");
    TrackCommentRepo::insert(
        fixture.db.conn(),
        &TrackCommentRecord {
            id: "comment-1".to_string(),
            event_id: EVENT.to_string(),
            track_code: track.code,
            participant_id: user(1),
            kind: "comment".to_string(),
            body: "my note".to_string(),
            redacted_at: None,
            created_at: T0 + 20,
        },
    )
    .unwrap();
    fixture.ban(&user(1), false, true);
    let package = reveal_package(&fixture.db, EVENT).unwrap();
    let comment = package
        .album
        .iter()
        .flat_map(|track| &track.comments)
        .find(|comment| comment.id == "comment-1")
        .expect("the comment stays in the reveal");
    assert_eq!(comment.author_name, "a removed participant");
    assert_eq!(comment.body, "my note");
}

// scenario: A blocked person cannot join or store a seed
#[test]
fn a_blocked_person_cannot_join_seed_or_be_restored() {
    let fixture = Fixture::seeded(2);
    block(
        &fixture.db,
        &BlockRequest {
            event_id: Some(EVENT),
            user_id: "user-new",
            display_name: "Newcomer",
            every_event: false,
            hide_credit: false,
            note: "",
        },
        T0 + 30,
    )
    .unwrap();
    assert!(matches!(
        join(&fixture.db, &fixture.store, EVENT, "user-new", 77),
        Err(EngineError::Blocked)
    ));
    assert!(
        ParticipantRepo::get(fixture.db.conn(), EVENT, "user-new")
            .unwrap()
            .is_none()
    );

    // A removed person on the list cannot be restored until the host
    // unblocks them.
    remove_event(&fixture.db, EVENT, &user(0), RemoveReason::Conduct, T0 + 40).unwrap();
    fixture.ban(&user(0), false, false);
    assert!(matches!(
        restore_removed(&fixture.db, EVENT, &user(0), T0 + 50),
        Err(EngineError::Blocked)
    ));
    assert!(unblock(&fixture.db, Some(EVENT), None, &user(0), T0 + 60).unwrap());
    restore_removed(&fixture.db, EVENT, &user(0), T0 + 70).unwrap();
    // D-117/D-127: the event is still in signup, so the restored person
    // returns as a seeded signup, not as an active roster member.
    assert_eq!(fixture.membership(&user(0)), Membership::Seeded);
}

// scenario: A block for one event does not touch another event
#[test]
fn a_block_for_one_event_leaves_another_event_open_and_an_unblock_lets_the_person_in() {
    let fixture = Fixture::seeded(1);
    new_event(&fixture.db, &fixture.store, OTHER);
    block(
        &fixture.db,
        &BlockRequest {
            event_id: Some(EVENT),
            user_id: "user-x",
            display_name: "X",
            every_event: false,
            hide_credit: false,
            note: "",
        },
        T0 + 30,
    )
    .unwrap();
    assert!(is_blocked(fixture.db.conn(), EVENT, "user-x").unwrap());
    assert!(!is_blocked(fixture.db.conn(), OTHER, "user-x").unwrap());
    join(&fixture.db, &fixture.store, OTHER, "user-x", 9).unwrap();

    // A block for every event covers both, and the unblock lifts it.
    block(
        &fixture.db,
        &BlockRequest {
            event_id: None,
            user_id: "user-y",
            display_name: "Y",
            every_event: true,
            hide_credit: false,
            note: "",
        },
        T0 + 31,
    )
    .unwrap();
    for event_id in [EVENT, OTHER] {
        assert!(is_blocked(fixture.db.conn(), event_id, "user-y").unwrap());
    }
    assert!(unblock(&fixture.db, None, None, "user-y", T0 + 40).unwrap());
    join(&fixture.db, &fixture.store, EVENT, "user-y", 10).unwrap();
}

// The offer guard: no path may offer a track to a blocked person. The ban
// removes the person, so a blocked account that is still active can only be
// a bug or a hand edit; the guard refuses the offer with a typed error.
// scenario: A blocked person never gets a track
#[test]
fn the_round_opens_without_an_offer_to_a_blocked_account() {
    let fixture = Fixture::seeded(4);
    lock_roster(&fixture.db, EVENT, T1).unwrap();
    generate_schedule(&fixture.db, EVENT, T2).unwrap();
    start_event_accepting_gaps(&fixture.db, EVENT, None, T3).unwrap();
    // A row that only a hand edit could make: a block with the person active.
    BlockRepo::insert(
        fixture.db.conn(),
        &swap_db::BlockRecord {
            event_id: None,
            user_id: user(2),
            display_name: "Name".to_string(),
            note: String::new(),
            created_at: T3,
        },
    )
    .unwrap();
    open_round(&fixture.db, EVENT, 0, T3 + 1).unwrap();
    let offers = AssignmentRepo::list_active(fixture.db.conn(), EVENT).unwrap();
    assert!(!offers.is_empty());
    assert!(
        offers.iter().all(|offer| offer.participant_id != user(2)),
        "{offers:?}"
    );
}

fn service(fixture: &Fixture) -> (InboundService, Arc<FakeDiscord>) {
    let discord = Arc::new(FakeDiscord::new());
    let db = Arc::new(Mutex::new(
        Db::open(fixture._directory.path().join("swap.db")).unwrap(),
    ));
    let service = InboundService::new(
        db,
        fixture.store.clone(),
        Arc::new(PassthroughPreparer),
        discord.clone(),
        Arc::new(FakeAttachmentFetcher::new()),
        Arc::new(FixedClock(T0 + 100)),
    );
    (service, discord)
}

// scenario: A blocked person cannot join or store a seed
// scenario: A blocked person gets no other answer
#[tokio::test]
async fn a_blocked_person_gets_one_neutral_reply_and_no_answer_to_a_file() {
    let fixture = Fixture::seeded(2);
    block(
        &fixture.db,
        &BlockRequest {
            event_id: None,
            user_id: "user-blocked",
            display_name: "Blocked",
            every_event: true,
            hide_credit: false,
            note: "",
        },
        T0 + 30,
    )
    .unwrap();
    let (service, discord) = service(&fixture);
    service
        .process(InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i-1", "token"),
            user_id: DiscordUserId::new("user-blocked"),
            guild_id: None,
            author_name: Some("Blocked".to_string()),
            command: SlashCommand::Join,
            options: Default::default(),
        })
        .await
        .unwrap();
    let answers = discord.ephemeral_replies();
    assert_eq!(answers.len(), 1, "{answers:?}");
    assert_eq!(answers[0].reply.content, BLOCKED_TEXT);
    assert!(
        ParticipantRepo::get(fixture.db.conn(), EVENT, "user-blocked")
            .unwrap()
            .is_none()
    );

    // A seed file: no answer, no download, no stored file. The attachment is
    // marked done, so a backfill does not try it again.
    service
        .process(InboundEvent::DmAttachment {
            user_id: DiscordUserId::new("user-blocked"),
            channel_id: DiscordChannelId::new("dm-blocked"),
            message_id: MessageId::new("m-1"),
            author_name: Some("Blocked".to_string()),
            author_handle: Some("blocked".to_string()),
            attachment: DmAttachment {
                id: "a-1".to_string(),
                filename: "seed.it".to_string(),
                size: 64,
                url: "https://cdn.example/seed.it".to_string(),
            },
        })
        .await
        .unwrap();
    assert!(
        discord
            .sent_dms()
            .iter()
            .all(|dm| dm.user_id.0 != "user-blocked")
    );
    assert_eq!(discord.ephemeral_replies().len(), 1, "no second answer");
    assert!(
        ProcessedAttachmentRepo::is_processed(fixture.db.conn(), "user-blocked", "m-1", "a-1")
            .unwrap()
    );
    assert!(
        DeliveryRepo::pending(fixture.db.conn(), 1_000)
            .unwrap()
            .iter()
            .all(|row| row.recipient_id.as_deref() != Some("user-blocked")),
        "no message waits for a blocked person"
    );
}

#[tokio::test]
async fn a_block_for_the_signup_event_answers_the_join_and_sends_no_dm() {
    let fixture = Fixture::seeded(1);
    block(
        &fixture.db,
        &BlockRequest {
            event_id: Some(EVENT),
            user_id: "user-late",
            display_name: "Late",
            every_event: false,
            hide_credit: false,
            note: "",
        },
        T0 + 30,
    )
    .unwrap();
    let (service, discord) = service(&fixture);
    service
        .process(InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i-2", "token"),
            user_id: DiscordUserId::new("user-late"),
            guild_id: None,
            author_name: Some("Late".to_string()),
            command: SlashCommand::Join,
            options: Default::default(),
        })
        .await
        .unwrap();
    let answers = discord.ephemeral_replies();
    assert_eq!(answers.len(), 1, "{answers:?}");
    assert_eq!(answers[0].reply.content, BLOCKED_TEXT);
    assert!(discord.sent_dms().is_empty(), "no join DM");
}

// scenario: The host cannot add a blocked person
#[test]
fn the_host_cannot_add_a_blocked_person_until_the_block_is_lifted() {
    let fixture = Fixture::running();
    block(
        &fixture.db,
        &BlockRequest {
            event_id: None,
            user_id: "user-new",
            display_name: "Newcomer",
            every_event: true,
            hide_credit: false,
            note: "",
        },
        T4,
    )
    .unwrap();
    let host = swap_engine::cohost::Actor::Host;
    let refused = swap_engine::mid_event::add_person_as(
        &fixture.db,
        EVENT,
        "user-new",
        "Newcomer",
        "UTC",
        T4 + 1,
        &host,
    );
    assert!(
        matches!(&refused, Err(EngineError::PersonCannotJoin(reason)) if reason.contains("block list")),
        "{refused:?}"
    );
    unblock(&fixture.db, None, Some(EVENT), "user-new", T4 + 2).unwrap();
    swap_engine::mid_event::add_person_as(
        &fixture.db,
        EVENT,
        "user-new",
        "Newcomer",
        "UTC",
        T4 + 3,
        &host,
    )
    .unwrap();
}

// The browser journey found these: after a ban from a running event, a file
// still got "You left this swap." and a join answered "there is no signup
// event". D-110 says one neutral reply to a command and no answer to a file,
// for a block of this event too.
// TODO(scenario): A blocked person gets one neutral reply and no answer to a file (proposal pending approval)
#[tokio::test]
async fn a_ban_from_a_running_event_silences_the_file_and_answers_the_join_neutrally() {
    let fixture = Fixture::running();
    let banned = user(1);
    fixture.ban(&banned, false, false);
    let (service, discord) = service(&fixture);
    service
        .process(InboundEvent::DmAttachment {
            user_id: DiscordUserId::new(&banned),
            channel_id: DiscordChannelId::new("dm-banned"),
            message_id: MessageId::new("m-banned"),
            author_name: Some("Name".to_string()),
            author_handle: Some("name".to_string()),
            attachment: DmAttachment {
                id: "a-banned".to_string(),
                filename: "edit.it".to_string(),
                size: 64,
                url: "https://cdn.example/edit.it".to_string(),
            },
        })
        .await
        .unwrap();
    assert!(discord.sent_dms().is_empty(), "{:?}", discord.sent_dms());
    service
        .process(InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i-banned", "token"),
            user_id: DiscordUserId::new(&banned),
            guild_id: None,
            author_name: Some("Name".to_string()),
            command: SlashCommand::Join,
            options: Default::default(),
        })
        .await
        .unwrap();
    let answers = discord.ephemeral_replies();
    assert_eq!(answers.len(), 1, "{answers:?}");
    assert_eq!(answers[0].reply.content, BLOCKED_TEXT);
    assert!(discord.sent_dms().is_empty(), "no DM to a blocked person");
}

// MSW-298: a moved seed deadline must reach the people who already joined,
// because their seed DM froze the old time.
// TODO(scenario): A moved seed deadline reaches every participant (proposal pending approval)
#[test]
fn a_moved_seed_deadline_is_announced_to_everyone_who_joined() {
    let fixture = Fixture::seeded(2);
    // R4 participant S2: a host-added seed (Active) cannot be replaced, so
    // its DM must not offer a new file.
    let mut host_added = swap_db::ParticipantRepo::get(fixture.db.conn(), EVENT, &user(1))
        .unwrap()
        .unwrap();
    host_added.membership = swap_core::Membership::Active;
    swap_db::ParticipantRepo::upsert(fixture.db.conn(), &host_added).unwrap();
    let new_deadline = T0 + 2_000_000;
    swap_engine::extend_seed_deadline(&fixture.db, EVENT, new_deadline, T0 + 500).unwrap();
    let pending = DeliveryRepo::pending(fixture.db.conn(), 1_000).unwrap();
    let move_rows: Vec<&swap_db::DeliveryRecord> = pending
        .iter()
        .filter(|row| String::from_utf8_lossy(&row.payload).contains("Round 1 deadline moved"))
        .collect();
    let told: Vec<String> = move_rows
        .iter()
        .filter_map(|row| row.recipient_id.clone())
        .collect();
    for account in [user(0), user(1)] {
        assert!(
            told.contains(&account),
            "{account} hears the new time: {told:?}"
        );
    }
    let text_for = |account: &str| {
        move_rows
            .iter()
            .find(|row| row.recipient_id.as_deref() == Some(account))
            .map(|row| String::from_utf8_lossy(&row.payload).into_owned())
            .unwrap()
    };
    let text = text_for(&user(0));
    assert!(text.contains(&format!("<t:{new_deadline}:f>")), "{text}");
    // A person whose seed is already in is not asked to send it again.
    assert!(text.contains("Your seed is in"), "{text}");
    assert!(text.contains("you can send a new file"), "{text}");
    let added = text_for(&user(1));
    assert!(added.contains("Your seed is in."), "{added}");
    assert!(!added.contains("send a new file"), "{added}");
}

// A block for one event must not keep the person out of another Draft event
// that they could join. The Draft target has no signup event row yet.
#[tokio::test]
async fn a_block_in_one_event_does_not_answer_a_draft_join() {
    let fixture = Fixture::running();
    let banned = user(1);
    fixture.ban(&banned, false, false);
    create_event_with_secret(
        &fixture.db,
        OTHER,
        "Draft Swap",
        42,
        &EventSettings::default(),
        Some(SECRET),
        T0,
    )
    .unwrap();
    MetaRepo::set(fixture.db.conn(), "host.current_event", OTHER).unwrap();
    let (service, discord) = service(&fixture);
    service
        .process(InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i-draft", "token"),
            user_id: DiscordUserId::new(&banned),
            guild_id: None,
            author_name: Some("Name".to_string()),
            command: SlashCommand::Join,
            options: Default::default(),
        })
        .await
        .unwrap();
    let answers = discord.ephemeral_replies();
    assert!(
        answers
            .iter()
            .all(|answer| answer.reply.content != BLOCKED_TEXT),
        "a block in the running event must not refuse a Draft join: {answers:?}"
    );
}

// A block for one event must not keep the person out of another event: the
// join of an event that does not block them proceeds (D-110).
#[tokio::test]
async fn a_block_in_one_event_does_not_answer_the_join_of_another() {
    let fixture = Fixture::running();
    let banned = user(1);
    fixture.ban(&banned, false, false);
    // A second event in signup that does not block the person.
    new_event(&fixture.db, &fixture.store, OTHER);
    // The host's current event is the one that takes joins.
    MetaRepo::set(fixture.db.conn(), "host.current_event", OTHER).unwrap();
    let (service, discord) = service(&fixture);
    service
        .process(InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i-other", "token"),
            user_id: DiscordUserId::new(&banned),
            guild_id: None,
            author_name: Some("Name".to_string()),
            command: SlashCommand::Join,
            options: Default::default(),
        })
        .await
        .unwrap();
    let answers = discord.ephemeral_replies();
    assert!(
        answers
            .iter()
            .all(|answer| answer.reply.content != BLOCKED_TEXT),
        "the join of another event must not be refused: {answers:?}"
    );
}
