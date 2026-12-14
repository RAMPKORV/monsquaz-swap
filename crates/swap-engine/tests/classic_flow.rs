use swap_core::{
    AssignmentStatus, EventState, Membership, Readiness, Role, RoundStatus, TrackState, album_order,
};
use swap_db::{
    AssignmentRepo, AuditRepo, Db, DeadlineRepo, DeliveryRepo, DmCursorRepo, EventRepo,
    ExpiryStateRepo, FileRepo, HostDecisionRepo, MetaRepo, PackRecord, PackRepo, ParticipantRepo,
    PlanRepo, PrivacyRepo, RoundRepo, SeedRefusalRepo, SeenRepo, TrackRepo,
};
use swap_engine::{
    DeliveryPreparer, Effect, EngineError, EventSettings, JoinRequest, LeaveActor, Mode,
    PassthroughPreparer, PreparedBytes, SubmitRequest, accept_late_seed, add_availability,
    add_track_comment, assign_fill_in, claim, create_event, create_event_with_secret, dispatch,
    dispatch_pending, dispatch_queue_release, dispatch_queue_wave, event_status, expire_offer,
    fill_in_candidates, generate_schedule, join_with_seed, leave_event, list_availability,
    lock_roster, move_round_deadline, next_queue_release, open_round, open_seed_round,
    participant_schedule, pending_late_seeds, plan_lock_check, queue_coverage,
    queue_release_wall_times, redact_track_comment, reject_late_seed, reopen_seed_round, reveal,
    reveal_package, reveal_with_channel, reveal_zip, set_participant_ready, set_track_title,
    set_track_title_for_user, set_track_title_for_user_on_track, signup, skip, start_event,
    start_event_accepting_gaps, start_event_with_channel, start_queue_event, stop_queue_event,
    submit, tick_deadlines,
};
use swap_files::{BlobStore, FileError, FileKind, NameGuard, PrepareError, sha256_hex};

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
const T8: i64 = 2_700;
const T9: i64 = 2_800;
const T10: i64 = 2_900;
const T11: i64 = 3_000;
const T12: i64 = 3_100;

struct Fixture {
    db: Db,
    store: BlobStore,
    _directory: tempfile::TempDir,
}

impl Fixture {
    fn new(seeded: usize, signups: usize) -> Self {
        Self::with_settings(seeded, signups, EventSettings::default())
    }

    fn with_settings(seeded: usize, signups: usize, settings: EventSettings) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let db = Db::open_in_memory().unwrap();
        create_event_with_secret(&db, EVENT, "Test Swap", 42, &settings, Some(SECRET), T0).unwrap();
        MetaRepo::set(db.conn(), "host.current_event", EVENT).unwrap();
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
        for index in 0..seeded {
            join(&db, &store, index);
        }
        for index in 0..signups {
            signup(
                &db,
                EVENT,
                &user(seeded + index),
                &format!("Signup {index}"),
                "Europe/Stockholm",
                3,
                T0,
            )
            .unwrap();
        }
        Self {
            db,
            store,
            _directory: directory,
        }
    }

    fn lock_and_schedule(&self) -> Vec<swap_db::PlanAssignmentRecord> {
        lock_roster(&self.db, EVENT, T1).unwrap();
        generate_schedule(&self.db, EVENT, T2).unwrap().assignments
    }

    fn lock_roster_only(&self) {
        lock_roster(&self.db, EVENT, T1).unwrap();
    }

    fn start(&self) {
        start_event(&self.db, EVENT, T3).unwrap();
    }

    fn open(&self, round: u32) -> Vec<(String, String, String)> {
        self.open_at(round, T4)
    }

    fn open_at(&self, round: u32, now: i64) -> Vec<(String, String, String)> {
        let outcome = open_round(&self.db, EVENT, round, now).unwrap();
        offers(&outcome.effects)
    }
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

fn xm_bytes() -> Vec<u8> {
    let mut bytes = b"Extended Module: ".to_vec();
    bytes.resize(64, 0);
    bytes
}

fn open_named_event(db: &Db, store: &BlobStore, event_id: &str) {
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

fn open_test_event(db: &Db, store: &BlobStore, settings: EventSettings) {
    create_event_with_secret(db, EVENT, "Test Swap", 42, &settings, Some(SECRET), T0).unwrap();
    open_named_event(db, store, EVENT);
}

fn join(db: &Db, store: &BlobStore, index: usize) {
    let user_id = user(index);
    let bytes = seed_bytes(index as u8);
    let outcome = join_with_seed(
        db,
        store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: &user_id,
            display_name: &format!("User {index}"),
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &bytes,
        },
        T0,
    )
    .unwrap();
    assert_eq!(outcome.effects.len(), 1);
}

/// The host explicitly passes every unresolved turn in one domain round. An
/// expired turn is not a resolution (MSW-213).
fn pass_unresolved(fixture: &Fixture, round_no: u32, now: i64) {
    pass_unresolved_in(&fixture.db, EVENT, round_no, now);
}

fn pass_unresolved_in(db: &Db, event_id: &str, round_no: u32, now: i64) {
    for turn in swap_engine::unresolved_turns(db, event_id, round_no - 2).unwrap() {
        swap_engine::pass_fill_in_unchanged(db, event_id, &turn.track_code, round_no, now).unwrap();
    }
}

fn offers(effects: &[Effect]) -> Vec<(String, String, String)> {
    effects
        .iter()
        .map(|effect| match effect {
            Effect::Offer {
                user_id,
                assignment_id,
                track_code,
                ..
            } => (user_id.clone(), assignment_id.clone(), track_code.clone()),
            other => panic!("expected an offer, got {other:?}"),
        })
        .collect()
}

struct ScrubbingPreparer;

impl DeliveryPreparer for ScrubbingPreparer {
    fn prepare(
        &self,
        bytes: &[u8],
        _kind: FileKind,
        _extension: &str,
        _guard: &NameGuard,
    ) -> Result<PreparedBytes, PrepareError> {
        let delivery = b"scrubbed module".to_vec();
        Ok(PreparedBytes {
            delivery_sha256: sha256_hex(&delivery),
            original_sha256: sha256_hex(bytes),
            delivery,
            audio_verified: true,
            scrub_summary_json: "{\"song_name\":true}".to_string(),
            facts: None,
        })
    }
}

struct RejectingPreparer;

impl DeliveryPreparer for RejectingPreparer {
    fn prepare(
        &self,
        _bytes: &[u8],
        _kind: FileKind,
        _extension: &str,
        _guard: &NameGuard,
    ) -> Result<PreparedBytes, PrepareError> {
        Err(PrepareError::AudioChanged)
    }
}

// scenario: Audio tags are removed before delivery
#[test]
fn a_prepared_seed_keeps_the_original_and_delivers_the_scrub() {
    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    open_test_event(&db, &store, EventSettings::default());
    for index in 0..2 {
        let user_id = user(index);
        let bytes = seed_bytes(index as u8);
        join_with_seed(
            &db,
            &store,
            &ScrubbingPreparer,
            &JoinRequest {
                event_id: EVENT,
                user_id: &user_id,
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
    lock_roster(&db, EVENT, T1).unwrap();
    generate_schedule(&db, EVENT, T2).unwrap();
    start_event(&db, EVENT, T3).unwrap();
    let round = open_round(&db, EVENT, 0, T4).unwrap();
    let offers = offers(&round.effects);
    let (user_id, assignment_id, track_code) = &offers[0];
    let claimed = claim(&db, &store, EVENT, assignment_id, user_id, T5).unwrap();
    let file_bytes = match &claimed.effects[0] {
        Effect::TrackFile { bytes, .. } => bytes.clone(),
        other => panic!("expected a file, got {other:?}"),
    };
    assert_eq!(file_bytes, b"scrubbed module");

    let files = FileRepo::list_for_track(db.conn(), EVENT, track_code).unwrap();
    assert_eq!(files.len(), 1);
    let file = &files[0];
    assert_eq!(file.sha256, sha256_hex(b"scrubbed module"));
    assert!(file.audio_verified);
    assert!(file.original_sha256.is_some());
    let original_sha = file.original_sha256.clone().unwrap();
    assert_ne!(original_sha, file.sha256);
    let original = store.read(&original_sha).unwrap();
    assert_eq!(
        original,
        seed_bytes(if user_id == &user(0) { 1 } else { 0 })
    );
}

fn tagged_audio_seed(extension: &str) -> Vec<u8> {
    let secret = b"Secret Artist Secret Title";
    match extension {
        "wav" => {
            let mut fmt = vec![1, 0, 1, 0];
            fmt.extend_from_slice(&8_000u32.to_le_bytes());
            fmt.extend_from_slice(&8_000u32.to_le_bytes());
            fmt.extend_from_slice(&[1, 0, 8, 0]);
            let mut info = b"INFOIART".to_vec();
            info.extend_from_slice(&(secret.len() as u32).to_le_bytes());
            info.extend_from_slice(secret);
            let mut body = b"WAVE".to_vec();
            for (id, chunk) in [(b"fmt ", fmt), (b"LIST", info), (b"data", vec![0x80; 64])] {
                body.extend_from_slice(id);
                body.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
                body.extend_from_slice(&chunk);
            }
            let mut bytes = b"RIFF".to_vec();
            bytes.extend_from_slice(&(body.len() as u32).to_le_bytes());
            bytes.extend_from_slice(&body);
            bytes
        }
        "flac" => {
            let mut bytes = b"fLaC\x00\x00\x00\x22".to_vec();
            bytes.extend_from_slice(&[7; 34]);
            bytes.extend_from_slice(&[0x84, 0, 0, secret.len() as u8]);
            bytes.extend_from_slice(secret);
            bytes.extend_from_slice(&[0xFF, 0xF8, 0x69, 0x08]);
            bytes.extend_from_slice(&[3; 200]);
            bytes
        }
        _ => {
            let mut bytes = b"ID3\x03\x00\x00\x00\x00\x00".to_vec();
            bytes.push(secret.len() as u8);
            bytes.extend_from_slice(secret);
            for _ in 0..3 {
                bytes.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x64]);
                bytes.extend_from_slice(&[5; 413]);
            }
            let mut id3v1 = b"TAG".to_vec();
            id3v1.extend_from_slice(secret);
            id3v1.resize(128, 0);
            bytes.extend_from_slice(&id3v1);
            bytes
        }
    }
}

// scenario: The outbound file name hides the lineage
#[test]
fn a_delivered_audio_seed_has_no_tags_and_an_opaque_name() {
    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    open_test_event(&db, &store, EventSettings::default());
    let preparer = swap_engine::OpenMptPreparer::default();
    let extensions = ["wav", "flac", "mp3"];
    for (index, extension) in extensions.iter().enumerate() {
        let user_id = user(index);
        let bytes = tagged_audio_seed(extension);
        let filename = format!("Secret Artist - Secret Title.{extension}");
        join_with_seed(
            &db,
            &store,
            &preparer,
            &JoinRequest {
                event_id: EVENT,
                user_id: &user_id,
                display_name: &format!("User {index}"),
                timezone: "Europe/Stockholm",
                max_handoffs: 20,
                filename: &filename,
                bytes: &bytes,
            },
            T0,
        )
        .unwrap();
    }
    lock_roster(&db, EVENT, T1).unwrap();
    generate_schedule(&db, EVENT, T2).unwrap();
    start_event(&db, EVENT, T3).unwrap();
    let round = open_round(&db, EVENT, 0, T4).unwrap();
    let mut delivered = 0;
    for (user_id, assignment_id, track_code) in offers(&round.effects) {
        let claimed = claim(&db, &store, EVENT, &assignment_id, &user_id, T5).unwrap();
        for effect in &claimed.effects {
            let Effect::TrackFile {
                filename,
                bytes,
                caption,
                ..
            } = effect
            else {
                continue;
            };
            let (stem, extension) = filename.split_once('.').unwrap();
            // D-113: Event-R<round>-Recipient, never the track code.
            assert!(stem.starts_with("Test-Swap-R"), "{stem}");
            assert!(!stem.contains(track_code.as_str()), "{stem}");
            assert!(extensions.contains(&extension), "{filename}");
            for text in [&bytes[..], filename.as_bytes(), caption.as_bytes()] {
                for secret in [&b"Secret Artist"[..], b"Secret Title"] {
                    assert!(
                        !text.windows(secret.len()).any(|window| window == secret),
                        "{filename} leaks {}",
                        String::from_utf8_lossy(secret)
                    );
                }
            }
            delivered += 1;
        }
    }
    assert_eq!(delivered, 3);
}
// scenario: A zip seed or edit is refused

#[test]
fn a_zip_seed_is_refused_even_when_an_old_event_allows_zip() {
    let mut settings = EventSettings::default();
    settings.allowed_extensions.push("zip".to_string());
    let fixture = Fixture::with_settings(1, 0, settings);
    let user_id = user(1);
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    writer
        .start_file("Secret Artist.it", zip::write::SimpleFileOptions::default())
        .unwrap();
    std::io::Write::write_all(&mut writer, &seed_bytes(3)).unwrap();
    let bytes = writer.finish().unwrap().into_inner();
    let error = join_with_seed(
        &fixture.db,
        &fixture.store,
        &swap_engine::OpenMptPreparer::default(),
        &JoinRequest {
            event_id: EVENT,
            user_id: &user_id,
            display_name: "User 1",
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename: "seed.zip",
            bytes: &bytes,
        },
        T0,
    )
    .unwrap_err();
    assert!(matches!(
        error,
        EngineError::Prepare(PrepareError::Scrub(swap_files::ScrubError::Unsupported(
            FileKind::Zip
        )))
    ));
    assert!(
        ParticipantRepo::get(fixture.db.conn(), EVENT, &user_id)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        TrackRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_failed_preparation_does_not_store_a_seed() {
    let fixture = Fixture::new(1, 0);
    let user_id = user(1);
    let bytes = seed_bytes(9);
    let error = join_with_seed(
        &fixture.db,
        &fixture.store,
        &RejectingPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: &user_id,
            display_name: "User 1",
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &bytes,
        },
        T0,
    )
    .unwrap_err();
    assert!(matches!(
        error,
        EngineError::Prepare(PrepareError::AudioChanged)
    ));
    assert!(
        ParticipantRepo::get(fixture.db.conn(), EVENT, &user_id)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        TrackRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .len(),
        1
    );
}

// scenario: The host triggers the reveal
// scenario: The reveal closes every open round
#[tokio::test]
async fn the_classic_loop_reaches_a_reveal() {
    let fixture = Fixture::new(4, 0);
    let lock = lock_roster(&fixture.db, EVENT, T1).unwrap();
    assert_eq!(lock.active, 4);
    assert_eq!(lock.dropped, 0);

    let schedule = generate_schedule(&fixture.db, EVENT, T2).unwrap();
    assert_eq!(schedule.version, 1);
    assert_eq!(schedule.rounds, 3);
    assert_eq!(schedule.assignments.len(), 12);

    fixture.start();
    let round_zero = fixture.open(0);
    assert_eq!(round_zero.len(), 4);

    for (user_id, assignment_id, track_code) in &round_zero {
        let outcome = claim(
            &fixture.db,
            &fixture.store,
            EVENT,
            assignment_id,
            user_id,
            T5,
        )
        .unwrap();
        assert!(
            outcome.payload.filename.starts_with("Test-Swap-R2-")
                && outcome.payload.filename.ends_with(".it")
                && !outcome.payload.filename.contains(track_code.as_str()),
            "{}",
            outcome.payload.filename
        );
        assert_eq!(outcome.effects.len(), 1);
        match &outcome.effects[0] {
            Effect::TrackFile {
                filename, bytes, ..
            } => {
                assert_eq!(filename, &outcome.payload.filename);
                assert_eq!(bytes.len(), 64);
                assert!(!filename.contains("user-"));
                assert!(!filename.contains("v1"));
            }
            other => panic!("expected a track file, got {other:?}"),
        }
        assert!(SeenRepo::has(fixture.db.conn(), EVENT, track_code, user_id).unwrap());
    }

    for (index, (user_id, _, _)) in round_zero.iter().enumerate() {
        let bytes = seed_bytes(100 + index as u8);
        let outcome = submit(
            &fixture.db,
            &fixture.store,
            &PassthroughPreparer,
            &SubmitRequest {
                event_id: EVENT,
                user_id,
                filename: "edit.it",
                bytes: &bytes,
            },
            T6,
        )
        .unwrap();
        assert_eq!(outcome.version, 2);
        assert!(matches!(outcome.effects[0], Effect::Dm { .. }));
    }

    let early = reveal(&fixture.db, EVENT, T6).unwrap_err();
    assert!(matches!(early, EngineError::PlanNotFinished { round: 1 }));

    let round_one = fixture.open(1);
    assert_eq!(round_one.len(), 4);
    for (_, assignment_id, _) in &round_one {
        expire_offer(&fixture.db, EVENT, assignment_id, T4 + 86_401).unwrap();
    }
    pass_unresolved(&fixture, 3, T4 + 86_402);

    let round_two = fixture.open(2);
    assert_eq!(round_two.len(), 4);
    let blocked = reveal_with_channel(&fixture.db, EVENT, Some("reveal-channel"), T6).unwrap_err();
    let EngineError::PendingAssignments { count, mut ids } = blocked else {
        panic!("expected pending assignments, got {blocked:?}");
    };
    let mut expected_ids = round_two
        .iter()
        .map(|(_, assignment_id, _)| assignment_id.clone())
        .collect::<Vec<_>>();
    ids.sort();
    expected_ids.sort();
    assert_eq!(count, 4);
    assert_eq!(ids, expected_ids);
    for (_, assignment_id, _) in &round_two {
        expire_offer(&fixture.db, EVENT, assignment_id, T4 + 172_801).unwrap();
    }
    pass_unresolved(&fixture, 4, T4 + 172_802);

    let original_codes = TrackRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .map(|track| track.code)
        .collect::<Vec<_>>();
    let expected_order = album_order(&original_codes, 42);
    // MSW-147: the reveal and its audit entry commit together.
    fixture
        .db
        .conn()
        .execute_batch(
            "CREATE TRIGGER inject_audit_failure BEFORE INSERT ON audit_log
             WHEN NEW.action = 'Event revealed'
             BEGIN SELECT RAISE(ABORT, 'injected audit failure'); END;",
        )
        .unwrap();
    assert!(reveal_with_channel(&fixture.db, EVENT, Some("reveal-channel"), T6).is_err());
    assert_eq!(
        EventRepo::get(fixture.db.conn(), EVENT)
            .unwrap()
            .unwrap()
            .state,
        EventState::Active
    );
    fixture
        .db
        .conn()
        .execute_batch("DROP TRIGGER inject_audit_failure")
        .unwrap();
    let revealed = reveal_with_channel(&fixture.db, EVENT, Some("reveal-channel"), T6).unwrap();
    assert_eq!(revealed.tracks.len(), 4);
    assert!(
        AuditRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .iter()
            .any(|entry| entry.action == "Event revealed")
    );
    assert_eq!(
        revealed
            .tracks
            .iter()
            .map(|track| track.track_code.clone())
            .collect::<Vec<_>>(),
        expected_order
    );
    assert!(!revealed.effects.is_empty());
    for track in &revealed.tracks {
        assert_eq!(track.entries.len(), 1);
        assert_eq!(track.entries[0].status, AssignmentStatus::Submitted);
        assert_eq!(track.entries[0].round, 0);
    }
    let status = event_status(&fixture.db, EVENT).unwrap();
    assert_eq!(status.state, EventState::Reveal);
    assert_eq!(status.rounds, 3);
    assert_eq!(status.submitted_assignments, 4);
    // D-128: the reveal closes every open round, so the event has no deadline
    // after the album and the host can delete its data.
    assert!(
        RoundRepo::open_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .is_none(),
        "the reveal leaves no open round"
    );

    let discord = swap_discord::FakeDiscord::new();
    dispatch_pending(&fixture.db, &fixture.store, &discord, T7, 100)
        .await
        .unwrap();
    let messages = discord.channel_messages();
    assert!(messages.iter().any(|message| {
        message.message.content.contains("User 0")
            && message.message.content.contains("S")
            && !message.message.content.to_lowercase().contains("sha")
    }));
    // The host can delete the event data after the reveal, because no round
    // stays open (D-128).
    let report =
        swap_db::delete::delete_event_confirmed(&fixture.db, EVENT, "Test Swap", T9).unwrap();
    assert_eq!(report.event_name, "Test Swap");
}
// scenario: Each participant gets the reveal and their own credits in a DM
// scenario: A second publish sends no second reveal DM
// scenario: A person who left gets the reveal DM

// The reveal reaches every participant in one DM. It names the tracks they
// edited with their titles and where the album is. A person who left still
// gets the DM, because the album credits them (D-107). A removal ends it. A
// second publish and a restart send nothing twice.
#[tokio::test]
async fn the_reveal_dms_each_participant_their_credits_once() {
    let fixture = Fixture::new(2, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let round = fixture.open(0);
    for (index, (user_id, assignment_id, track_code)) in round.iter().enumerate() {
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
                bytes: &seed_bytes(140 + index as u8),
            },
            T6,
        )
        .unwrap();
        set_track_title(
            &fixture.db,
            EVENT,
            track_code,
            &format!("Track title {index}"),
            user_id,
            T6 + 1,
        )
        .unwrap();
    }
    let (leaver, _, leaver_track) = &round[0];
    leave_event(&fixture.db, EVENT, leaver, LeaveActor::Participant, T6 + 2).unwrap();

    let revealed = reveal_with_channel(&fixture.db, EVENT, Some("reveal-channel"), T7).unwrap();
    let dms = revealed
        .effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::RevealDm {
                user_id, content, ..
            } => Some((user_id, content)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(dms.len(), 2, "one DM for each participant, also the leaver");
    let stayed = dms
        .iter()
        .find(|(user_id, _)| *user_id == &round[1].0)
        .map(|(_, content)| content)
        .expect("the participant who stayed gets a DM");
    assert!(stayed.contains("Track title 1"), "{stayed}");
    assert!(stayed.contains("Where your tracks went:"), "{stayed}");
    assert!(stayed.contains("<#reveal-channel>"), "{stayed}");
    assert!(!stayed.contains(leaver_track), "{stayed}");
    // D-113 item 5: the person's own seed shows with its full path.
    assert!(
        stayed.contains("• **Track title 0**: you (seed) → User 0"),
        "{stayed}"
    );
    assert!(
        stayed.contains("• **Track title 1**: User 0 (seed) → you"),
        "{stayed}"
    );
    let left_dm = dms
        .iter()
        .find(|(user_id, _)| *user_id == leaver)
        .map(|(_, content)| content)
        .expect("a person who left still gets the reveal DM");
    assert!(left_dm.contains("Track title 0"), "{left_dm}");

    let discord = swap_discord::FakeDiscord::new();
    let first = dispatch_pending(&fixture.db, &fixture.store, &discord, T7, 100)
        .await
        .unwrap();
    let reveal_dms = discord
        .sent_dms()
        .into_iter()
        .filter(|dm| dm.message.content.starts_with("Test Swap is live"))
        .collect::<Vec<_>>();
    assert_eq!(reveal_dms.len(), 2);
    assert!(
        reveal_dms
            .iter()
            .any(|dm| dm.user_id.0 == round[1].0 && dm.user_id.0 != *leaver)
    );
    assert!(first.sent > 0);

    // A second publish is refused, and the persisted outbox is not resent.
    assert!(matches!(
        reveal_with_channel(&fixture.db, EVENT, Some("reveal-channel"), T7 + 1),
        Err(EngineError::WrongEventState { .. })
    ));
    let restart = dispatch_pending(&fixture.db, &fixture.store, &discord, T7 + 2, 100)
        .await
        .unwrap();
    assert_eq!(restart.sent, 0);
    assert_eq!(
        discord
            .sent_dms()
            .into_iter()
            .filter(|dm| dm.message.content.starts_with("Test Swap is live"))
            .count(),
        2
    );
}

#[tokio::test]
async fn one_channel_holds_the_announcement_and_the_reveal() {
    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    create_event_with_secret(
        &db,
        EVENT,
        "One Channel",
        42,
        &EventSettings::default(),
        Some(SECRET),
        T0,
    )
    .unwrap();
    MetaRepo::set(db.conn(), "host.current_event", EVENT).unwrap();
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
    let opened = open_seed_round(&db, EVENT, T0 + 1_000_000, Some("one-channel"), T0).unwrap();
    let announcement = seed_post(&opened.effects);
    let deadline = T0 + 1_000_000;
    assert_eq!(
        announcement,
        format!(
            "Round 1 is open. {} Run /swap join in this server. The bot sends your starter pack in a DM. Make one track with it and send it to the bot in a DM before <t:{deadline}:F>. Pack: pack.zip.",
            swap_engine::copy::about_line(false)
        )
    );
    for index in 0..4 {
        join(&db, &store, index);
    }
    lock_roster(&db, EVENT, T1).unwrap();
    generate_schedule(&db, EVENT, T2).unwrap();
    start_event(&db, EVENT, T3).unwrap();
    for (round, expires) in [(0, T4 + 86_401), (1, T4 + 172_801), (2, T4 + 259_201)] {
        let outcome = open_round(&db, EVENT, round, T4).unwrap();
        for (_, assignment_id, _) in offers(&outcome.effects) {
            expire_offer(&db, EVENT, &assignment_id, expires).unwrap();
        }
        pass_unresolved_in(&db, EVENT, round + 2, expires + 1);
    }
    let revealed = reveal_with_channel(&db, EVENT, Some("one-channel"), T6).unwrap();
    assert!(!revealed.effects.is_empty());

    let discord = swap_discord::FakeDiscord::new();
    dispatch_pending(&db, &store, &discord, T4 + 259_400, 100)
        .await
        .unwrap();
    let messages = discord.channel_messages();
    assert!(messages.len() >= 2, "{messages:?}");
    assert!(
        messages
            .iter()
            .all(|message| message.channel_id.0 == "one-channel")
    );
    assert!(
        messages
            .iter()
            .any(|message| message.message.content == announcement)
    );
    assert!(
        messages
            .iter()
            .any(|message| message.message.content.contains("— reveal"))
    );
    assert!(
        discord
            .channel_files()
            .iter()
            .all(|file| file.channel_id.0 == "one-channel")
    );
}

// scenario: An expiry returns the track without a seen mark
#[test]
fn only_a_claim_counts_as_seen_for_an_offer() {
    let fixture = Fixture::new(4, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let round = fixture.open(0);
    assert_eq!(round.len(), 4);

    let (first_user, first_id, first_track) = &round[0];
    claim(&fixture.db, &fixture.store, EVENT, first_id, first_user, T5).unwrap();
    assert!(SeenRepo::has(fixture.db.conn(), EVENT, first_track, first_user).unwrap());
    let skipped = skip(&fixture.db, EVENT, first_user, T6).unwrap();
    assert_eq!(skipped.status, AssignmentStatus::SkippedAfterClaim);

    let (second_user, _, second_track) = &round[1];
    let skipped = skip(&fixture.db, EVENT, second_user, T6).unwrap();
    assert_eq!(skipped.status, AssignmentStatus::SkippedBeforeClaim);
    assert!(!SeenRepo::has(fixture.db.conn(), EVENT, second_track, second_user).unwrap());

    let (third_user, third_id, third_track) = &round[2];
    expire_offer(&fixture.db, EVENT, third_id, T4 + 86_401).unwrap();
    assert!(!SeenRepo::has(fixture.db.conn(), EVENT, third_track, third_user).unwrap());
}

// scenario: An expiry returns the track without a seen mark
#[test]
fn an_expiry_returns_the_track_and_blocks_a_late_claim() {
    let fixture = Fixture::new(2, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let round = fixture.open(0);
    let (user_id, assignment_id, track_code) = &round[0];

    assert!(matches!(
        expire_offer(&fixture.db, EVENT, assignment_id, T4).unwrap_err(),
        EngineError::OfferNotDue
    ));
    expire_offer(&fixture.db, EVENT, assignment_id, T4 + 172_801).unwrap();
    let track = TrackRepo::get(fixture.db.conn(), EVENT, track_code)
        .unwrap()
        .unwrap();
    assert_eq!(track.state, TrackState::AwaitingHandoff);
    let late = claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        assignment_id,
        user_id,
        T4 + 172_802,
    )
    .unwrap_err();
    assert!(matches!(
        late,
        EngineError::WrongAssignmentState(AssignmentStatus::Expired)
    ));
}

// scenario: A resubmission keeps every version
// scenario: A format change is refused
#[test]
fn a_resubmission_keeps_every_version_and_a_format_change_is_refused() {
    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let round = fixture.open(0);
    let (user_id, assignment_id, track_code) = &round[0];
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        assignment_id,
        user_id,
        T5,
    )
    .unwrap();

    let first = submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id,
            filename: "first.it",
            bytes: &seed_bytes(10),
        },
        T6,
    )
    .unwrap();
    assert_eq!(first.version, 2);
    let second = submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id,
            filename: "second.it",
            bytes: &seed_bytes(11),
        },
        T6 + 1,
    )
    .unwrap();
    assert_eq!(second.version, 3);

    let files = FileRepo::list_for_track(fixture.db.conn(), EVENT, track_code).unwrap();
    assert_eq!(files.len(), 3);
    assert_eq!(files[2].version, 3);
    assert_eq!(files[2].sha256, second.sha256);

    let change = submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id,
            filename: "changed.xm",
            bytes: &xm_bytes(),
        },
        T6 + 2,
    )
    .unwrap_err();
    assert!(matches!(
        change,
        EngineError::FormatChange { current, submitted }
            if current == "it" && submitted == "xm"
    ));

    let rejected = submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id,
            filename: "malware.exe",
            bytes: b"MZ",
        },
        T6 + 3,
    )
    .unwrap_err();
    assert!(matches!(
        rejected,
        EngineError::File(FileError::UnsupportedExtension(_))
    ));

    let (other_user, _, _) = &round[1];
    let none = submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: other_user,
            filename: "edit.it",
            bytes: &seed_bytes(12),
        },
        T6 + 4,
    )
    .unwrap_err();
    assert!(matches!(none, EngineError::NoActiveAssignment));
}

// scenario: A signup with no Round 1 track is dropped at the roster lock
#[test]
fn an_unseeded_signup_is_dropped_at_the_lock() {
    let fixture = Fixture::new(2, 1);
    let lock = lock_roster(&fixture.db, EVENT, T1).unwrap();
    assert_eq!(lock.active, 2);
    assert_eq!(lock.dropped, 1);

    assert!(
        ParticipantRepo::get(fixture.db.conn(), EVENT, &user(2))
            .unwrap()
            .is_none(),
        "the signup leaves the swap"
    );
    let told = swap_engine::copy::dropped_at_lock(false);
    assert_eq!(
        told,
        "Round 1 closed without your track, so you are not in this swap. Ask the host if you want to help."
    );
    let dms = DeliveryRepo::pending(fixture.db.conn(), 100)
        .unwrap()
        .into_iter()
        .filter(|row| String::from_utf8_lossy(&row.payload).contains(told))
        .count();
    assert_eq!(dms, 1, "the signup gets one DM");

    let assignments = generate_schedule(&fixture.db, EVENT, T2)
        .unwrap()
        .assignments;
    assert!(assignments.len() == 2);
    assert!(
        assignments
            .iter()
            .all(|assignment| assignment.participant_id != user(2))
    );
}

// scenario: A second seed replaces the first before the deadline
#[test]
fn a_second_seed_replaces_the_first_before_the_deadline() {
    let fixture = Fixture::new(2, 0);
    let user_id = user(0);
    let original = TrackRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|track| track.owner_id == user_id)
        .unwrap();
    let original_file = FileRepo::list_for_track(fixture.db.conn(), EVENT, &original.code)
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    let outcome = join_with_seed(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: &user_id,
            display_name: "User 0",
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &seed_bytes(9),
        },
        T0,
    )
    .unwrap();
    assert!(outcome.replaced);
    assert!(!outcome.held);
    assert_eq!(outcome.track_code, original.code);
    let files = FileRepo::list_for_track(fixture.db.conn(), EVENT, &original.code).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].version, 1);
    assert_eq!(files[0].sha256, sha256_hex(&seed_bytes(9)));
    let after = TrackRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    assert_eq!(after.len(), 2);
    assert_eq!(
        after
            .iter()
            .find(|track| track.code == original.code)
            .unwrap()
            .owner_id,
        user_id,
        "the replacement keeps the same owner"
    );
    assert_eq!(
        fixture.store.read(&original_file.sha256).unwrap(),
        seed_bytes(0),
        "the old seed stays in the host vault"
    );
    let entries = AuditRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let replacement = entries
        .iter()
        .find(|entry| {
            entry.action == "Seed replaced"
                && entry.subject.as_deref() == Some(original.code.as_str())
        })
        .expect("the replacement is in the audit log");
    assert_eq!(replacement.actor, "Participant");
    assert!(replacement.detail_json.contains(&user_id));
    assert!(
        replacement
            .detail_json
            .contains(&sha256_hex(&seed_bytes(9)))
    );
}

/// The queued DMs to one person that contain `needle`.
fn queued_dms(db: &Db, user_id: &str, needle: &str) -> Vec<String> {
    DeliveryRepo::pending(db.conn(), 1_000)
        .unwrap()
        .iter()
        .filter_map(|row| swap_engine::PendingDelivery::decode(&row.payload).ok())
        .filter_map(|delivery| match delivery {
            swap_engine::PendingDelivery::Dm {
                user_id: to,
                content,
                file_ask: false,
            }
            | swap_engine::PendingDelivery::ButtonDm {
                user_id: to,
                content,
                ..
            } if to == user_id => Some(content),
            _ => None,
        })
        .filter(|content| content.contains(needle))
        .collect()
}

fn seed_as(fixture: &Fixture, user_id: &str, tag: u8, now: i64) -> swap_engine::JoinOutcome {
    join_with_seed(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id,
            display_name: "Late Person",
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &seed_bytes(tag),
        },
        now,
    )
    .unwrap()
}

// R3 S3: the key of a receipt is the fix, not its text. Two fixes with the
// same file name each get a receipt.
// scenario: Every new seed file gets its own receipt
#[test]
fn two_seed_fixes_with_the_same_name_get_two_receipts() {
    let fixture = Fixture::new(2, 0);
    let user_id = user(0);
    seed_as(&fixture, &user_id, 9, T0 + 10);
    seed_as(&fixture, &user_id, 10, T0 + 20);
    assert_eq!(
        queued_dms(&fixture.db, &user_id, "It replaces your earlier file").len(),
        2
    );
}

// scenario: Every new seed file gets its own receipt
#[test]
fn a_second_late_seed_replaces_the_first_and_says_so() {
    let fixture = Fixture::new(2, 0);
    fixture
        .db
        .conn()
        .execute(
            "UPDATE event_rounds SET deadline_at = ?1 WHERE event_id = ?2 AND round_no = 1",
            rusqlite::params![T0 + 5, EVENT],
        )
        .unwrap();
    let late = "late-person";
    let first = seed_as(&fixture, late, 30, T0 + 10);
    let second = seed_as(&fixture, late, 31, T0 + 20);
    assert!(first.held && second.held);
    let receipts = queued_dms(&fixture.db, late, "The host must approve it.");
    assert_eq!(receipts.len(), 2, "{receipts:?}");
    assert!(
        !receipts[0].contains("It replaces the file you sent before."),
        "{receipts:?}"
    );
    assert!(
        receipts[1].contains("It replaces the file you sent before."),
        "{receipts:?}"
    );
    assert_eq!(
        pending_late_seeds(&fixture.db, EVENT).unwrap().len(),
        1,
        "the host decides on one file"
    );
}

// scenario: An infeasible schedule is refused
#[test]
fn a_plan_that_must_repeat_a_seen_pair_is_refused_with_the_conflict() {
    let fixture = Fixture::new(3, 0);
    let tracks = TrackRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let track_of = |index: usize| {
        tracks
            .iter()
            .find(|track| track.owner_id == user(index))
            .expect("the person seeded a track")
            .code
            .clone()
    };
    // User 0 and user 1 each worked the other's track, so R2 has two people
    // for one track and no complete round.
    for (index, other) in [(0, 1), (1, 0)] {
        SeenRepo::record(
            fixture.db.conn(),
            EVENT,
            &track_of(other),
            &user(index),
            "probe",
            "claim",
            T1,
        )
        .unwrap();
    }
    fixture.lock_roster_only();
    let error = generate_schedule(&fixture.db, EVENT, T2).unwrap_err();
    let EngineError::PlanBlocked(block) = error else {
        panic!("expected the plan conflict, got {error:?}");
    };
    assert_eq!(block.round_no, 2);
    let mut blocked_tracks = block.tracks.clone();
    blocked_tracks.sort();
    // D-113: the host list names each track by its seed owner.
    let mut expected = vec!["User 0's track".to_string(), "User 1's track".to_string()];
    expected.sort();
    assert_eq!(blocked_tracks, expected);
    let _ = (track_of(0), track_of(1));
    assert_eq!(block.eligible, vec!["User 2".to_string()]);
    let text = block.to_string();
    assert!(text.contains("can go only to User 2"), "{text}");
    assert!(text.contains("fill-in"), "{text}");
    assert!(text.contains("fewer rounds"), "{text}");
    // Nothing is stored: no plan, no assignments.
    assert!(
        PlanRepo::latest(fixture.db.conn(), EVENT)
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_seen_pair_with_an_alternative_changes_only_its_own_round() {
    // A full event gives every person every other track, so it can never skip
    // a seen pair. Three rounds leave an alternative for each person.
    let settings = EventSettings {
        rounds: Some(3),
        ..EventSettings::default()
    };
    let clean = Fixture::with_settings(6, 0, settings.clone());
    clean.lock_roster_only();
    let before = generate_schedule(&clean.db, EVENT, T2).unwrap().assignments;

    // The same event and seed, with one pair that the clean plan uses at R02.
    let first = before
        .iter()
        .find(|assignment| assignment.round == 0)
        .unwrap()
        .clone();
    let ledger = Fixture::with_settings(6, 0, settings);
    SeenRepo::record(
        ledger.db.conn(),
        EVENT,
        &first.track_code,
        &first.participant_id,
        "probe",
        "claim",
        T1,
    )
    .unwrap();
    ledger.lock_roster_only();
    let after = generate_schedule(&ledger.db, EVENT, T2)
        .unwrap()
        .assignments;

    assert_eq!(after.len(), before.len());
    assert!(
        !after.iter().any(|assignment| {
            assignment.track_code == first.track_code
                && assignment.participant_id == first.participant_id
        }),
        "the seen pair is planned"
    );
    let changed: Vec<_> = before
        .iter()
        .zip(&after)
        .filter(|(left, right)| left.participant_id != right.participant_id)
        .collect();
    assert_eq!(changed.len(), 2, "one swap in the first round");
    assert!(changed.iter().all(|(left, _)| left.round == 0));
    // Everyone else keeps the exact same work.
    for (left, right) in before.iter().zip(&after) {
        if left.round != 0 {
            assert_eq!(left, right);
        }
    }
}

#[test]
fn a_clean_event_plans_the_same_as_before_the_seen_ledger() {
    let fixture = Fixture::new(6, 0);
    fixture.lock_roster_only();
    let outcome = generate_schedule(&fixture.db, EVENT, T2).unwrap();
    let text = outcome
        .assignments
        .iter()
        .map(|assignment| {
            format!(
                "{}:{}:{}",
                assignment.round, assignment.track_code, assignment.participant_id
            )
        })
        .collect::<Vec<_>>()
        .join("|");
    assert_eq!(
        text,
        "0:S4E7YB:user-05|0:S7QJLL:user-02|0:SVFNTC:user-01|0:SVYYAB:user-03|0:SZH9NU:user-04|0:SZJT7Y:user-00|\
         1:S4E7YB:user-03|1:S7QJLL:user-04|1:SVFNTC:user-00|1:SVYYAB:user-02|1:SZH9NU:user-05|1:SZJT7Y:user-01|\
         2:S4E7YB:user-00|2:S7QJLL:user-01|2:SVFNTC:user-03|2:SVYYAB:user-05|2:SZH9NU:user-02|2:SZJT7Y:user-04|\
         3:S4E7YB:user-02|3:S7QJLL:user-05|3:SVFNTC:user-04|3:SVYYAB:user-00|3:SZH9NU:user-01|3:SZJT7Y:user-03|\
         4:S4E7YB:user-01|4:S7QJLL:user-00|4:SVFNTC:user-02|4:SVYYAB:user-04|4:SZH9NU:user-03|4:SZJT7Y:user-05"
    );
}

#[test]
fn too_many_rounds_are_refused() {
    let settings = EventSettings {
        rounds: Some(9),
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(4, 0, settings);
    lock_roster(&fixture.db, EVENT, T1).unwrap();
    let error = generate_schedule(&fixture.db, EVENT, T2).unwrap_err();
    assert!(matches!(
        error,
        EngineError::Schedule(swap_core::ScheduleError::TooManyRounds {
            requested: 9,
            max: 3
        })
    ));
}

// scenario: The host chooses a schedule strategy
#[test]
fn the_event_scheduler_setting_selects_each_strategy_and_keeps_the_plan_valid() {
    use std::collections::{BTreeMap, BTreeSet};

    fn repeated_handoffs(assignments: &[swap_db::PlanAssignmentRecord]) -> u32 {
        let mut turns: BTreeMap<&str, Vec<(u32, &str)>> = BTreeMap::new();
        for assignment in assignments {
            turns
                .entry(assignment.track_code.as_str())
                .or_default()
                .push((assignment.round, assignment.participant_id.as_str()));
        }
        let mut pairs: BTreeMap<(&str, &str), u32> = BTreeMap::new();
        for track_turns in turns.values_mut() {
            track_turns.sort_by_key(|(round, _)| *round);
            for pair in track_turns.windows(2) {
                let (left, right) = (pair[0].1, pair[1].1);
                let key = if left <= right {
                    (left, right)
                } else {
                    (right, left)
                };
                *pairs.entry(key).or_default() += 1;
            }
        }
        pairs.values().map(|count| count.saturating_sub(1)).sum()
    }

    let mut plans = Vec::new();
    for strategy in ["balanced", "random_matching", "cyclic"] {
        let settings = EventSettings {
            rounds: Some(7),
            scheduler: Some(strategy.to_string()),
            ..EventSettings::default()
        };
        let fixture = Fixture::with_settings(8, 0, settings.clone());
        fixture.lock_roster_only();
        let first = generate_schedule(&fixture.db, EVENT, T2).unwrap();
        assert_eq!(first.rounds, 7);
        let owners: BTreeMap<String, String> = TrackRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .into_iter()
            .map(|track| (track.code, track.owner_id))
            .collect();
        let mut seen: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for round in 0..7 {
            let mut people = BTreeSet::new();
            let mut tracks = BTreeSet::new();
            for assignment in first.assignments.iter().filter(|item| item.round == round) {
                assert!(people.insert(assignment.participant_id.as_str()));
                assert!(tracks.insert(assignment.track_code.as_str()));
                assert_ne!(
                    owners.get(assignment.track_code.as_str()),
                    Some(&assignment.participant_id)
                );
                assert!(
                    seen.entry(assignment.participant_id.as_str())
                        .or_default()
                        .insert(assignment.track_code.as_str())
                );
            }
            assert_eq!(people.len(), 8);
            assert_eq!(tracks.len(), 8);
        }
        let again_fixture = Fixture::with_settings(8, 0, settings);
        again_fixture.lock_roster_only();
        let again = generate_schedule(&again_fixture.db, EVENT, T2).unwrap();
        assert_eq!(first.assignments, again.assignments);
        plans.push(first.assignments);
    }
    let balanced = repeated_handoffs(&plans[0]);
    let random = repeated_handoffs(&plans[1]);
    assert!(
        balanced <= random,
        "balanced {balanced} vs random {random} repeated handoffs"
    );
}

#[test]
fn a_replacement_draft_uses_a_new_seed() {
    let fixture = Fixture::new(8, 0);
    lock_roster(&fixture.db, EVENT, T1).unwrap();
    let first = generate_schedule(&fixture.db, EVENT, T2).unwrap();
    let second = generate_schedule(&fixture.db, EVENT, T3).unwrap();
    assert_eq!(first.version, 1);
    assert_eq!(second.version, 2);
    assert_ne!(first.assignments, second.assignments);
}

#[test]
fn a_committed_plan_is_stored_and_the_state_advances() {
    let fixture = Fixture::new(4, 0);
    fixture.lock_and_schedule();
    let plan = PlanRepo::latest(fixture.db.conn(), EVENT).unwrap().unwrap();
    assert_eq!(plan.version, 1);
    assert_eq!(plan.rounds, 3);
    let assignments = PlanRepo::list_assignments(fixture.db.conn(), EVENT, plan.version).unwrap();
    assert_eq!(assignments.len(), 12);

    let status = event_status(&fixture.db, EVENT).unwrap();
    assert_eq!(status.state, EventState::ScheduleReview);
    assert!(status.committed);
    assert_eq!(status.rounds, 3);

    fixture.start();
    assert_eq!(
        event_status(&fixture.db, EVENT).unwrap().state,
        EventState::Active
    );
}

#[tokio::test]
async fn offers_and_claims_cross_the_discord_port() {
    use swap_discord::FakeDiscord;

    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let discord = FakeDiscord::new();
    let round = open_round(&fixture.db, EVENT, 0, T4).unwrap();
    let results = dispatch(&discord, &round.effects).await;
    assert_eq!(results.len(), 3);
    assert!(results.iter().all(Result::is_ok));
    assert_eq!(discord.sent_dms().len(), 3);

    let (user_id, assignment_id, track_code) = offers(&round.effects)[0].clone();
    let claimed = claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T5,
    )
    .unwrap();
    let results = dispatch(&discord, &claimed.effects).await;
    assert!(results[0].is_ok());
    let files = discord.sent_files();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].user_id.0, user_id);
    assert!(
        files[0].file.filename.starts_with("Test-Swap-R2-")
            && !files[0].file.filename.contains(&track_code),
        "{}",
        files[0].file.filename
    );
}

// scenario: The host opens at most one round at a time
#[test]
fn rounds_open_in_order_and_only_once() {
    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();

    let out_of_order = open_round(&fixture.db, EVENT, 1, T4).unwrap_err();
    assert!(matches!(
        out_of_order,
        EngineError::RoundOutOfOrder {
            expected: 0,
            requested: 1
        }
    ));

    fixture.open(0);
    let blocked = open_round(&fixture.db, EVENT, 1, T4).unwrap_err();
    assert!(matches!(
        blocked,
        EngineError::RoundNotResolved { round: 0 }
    ));
    assert!(
        blocked.to_string().contains("still has active assignments"),
        "{blocked}"
    );
    let duplicate = open_round(&fixture.db, EVENT, 0, T4).unwrap_err();
    assert!(matches!(
        duplicate,
        EngineError::RoundAlreadyOpened { round: 0 }
    ));
}

// scenario: A participant view hides the owner
#[test]
fn an_assignment_is_visible_without_an_owner_or_title() {
    let fixture = Fixture::new(3, 0);
    let assignments = fixture.lock_and_schedule();
    fixture.start();
    let round = fixture.open(0);
    let assignment = AssignmentRepo::get(fixture.db.conn(), &round[0].1)
        .unwrap()
        .unwrap();
    assert_eq!(assignment.round, 0);
    assert_eq!(assignment.status, AssignmentStatus::Offered);
    assert!(!assignments.is_empty());

    // The holder views a track that another person seeded, and that the host
    // has already named and commented on.
    let (viewer, _, track_code) = round[0].clone();
    let owner = TrackRepo::get(fixture.db.conn(), EVENT, &track_code)
        .unwrap()
        .unwrap()
        .owner_id;
    assert_ne!(owner, viewer, "no own track");
    set_track_title(&fixture.db, EVENT, &track_code, "Hidden Draft", "host", T5).unwrap();
    add_track_comment(
        &fixture.db,
        EVENT,
        &track_code,
        swap_engine::HOST_COMMENT_AUTHOR,
        "comment",
        "Hidden note",
        T5,
    )
    .unwrap();

    let view = participant_schedule(&fixture.db, EVENT, &viewer, T5).unwrap();
    assert!(!view.open);
    assert!(view.full.is_none());
    assert_eq!(view.own.len(), 1);
    assert_eq!(
        view.own[0].track_code, track_code,
        "the opaque code and the assignment are the whole view"
    );
    assert_eq!(view.own[0].status, AssignmentStatus::Offered);

    // The host package proves that the owner, the title, and the comment exist.
    let package = reveal_package(&fixture.db, EVENT).unwrap();
    let track = package
        .album
        .iter()
        .find(|track| track.track_code == track_code)
        .unwrap();
    assert_eq!(track.seed_owner_id, owner);
    assert_eq!(track.title.as_deref(), Some("Hidden Draft"));
    assert_eq!(track.comments.len(), 1);

    // The participant view carries none of them.
    let shown = format!("{view:?}");
    let owner_name = ParticipantRepo::get(fixture.db.conn(), EVENT, &owner)
        .unwrap()
        .unwrap()
        .display_name;
    assert!(!shown.contains(&owner_name), "{shown}");
    assert!(!shown.contains("Hidden Draft"), "{shown}");
    assert!(!shown.contains("Hidden note"), "{shown}");
}

#[tokio::test]
async fn the_outbox_delivers_offers_and_claimed_files() {
    use swap_discord::FakeDiscord;

    let fixture = Fixture::new(4, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    assert_eq!(DeliveryRepo::count_pending(fixture.db.conn()).unwrap(), 8);

    let discord = FakeDiscord::new();
    let report = dispatch_pending(&fixture.db, &fixture.store, &discord, T5, 100)
        .await
        .unwrap();
    assert_eq!(report.sent, 8);
    assert_eq!(DeliveryRepo::count_pending(fixture.db.conn()).unwrap(), 0);
    assert_eq!(discord.sent_dms().len(), 8);

    let (user_id, assignment_id, _) = offers[0].clone();
    let claimed = claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();
    let expected_bytes = match &claimed.effects[0] {
        Effect::TrackFile { bytes, .. } => bytes.clone(),
        other => panic!("expected a file, got {other:?}"),
    };
    // The file and the new track card (M1).
    assert_eq!(DeliveryRepo::count_pending(fixture.db.conn()).unwrap(), 2);
    let report = dispatch_pending(&fixture.db, &fixture.store, &discord, T5, 100)
        .await
        .unwrap();
    assert_eq!(report.sent, 2);
    assert_eq!(discord.sent_files().len(), 1);
    assert_eq!(discord.sent_files()[0].file.bytes, expected_bytes);
}

// scenario: A crash before a send does not lose the effect
// scenario: The host restarts during an active event
#[tokio::test]
async fn a_restart_preserves_the_event_and_pending_outbox() {
    use swap_discord::FakeDiscord;

    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("event.db");
    let store = BlobStore::new(directory.path().join("blobs"));
    let (claimed_user, claimed_track) = {
        let db = Db::open(&database).unwrap();
        open_test_event(&db, &store, EventSettings::default());
        for index in 0..3 {
            join(&db, &store, index);
        }
        lock_roster(&db, EVENT, T1).unwrap();
        generate_schedule(&db, EVENT, T2).unwrap();
        start_event(&db, EVENT, T3).unwrap();
        let opened = offers(&open_round(&db, EVENT, 0, T4).unwrap().effects);
        // A claim commits a seen pair and one more effect before the restart.
        let (claimed_user, claimed_id, claimed_track) = opened[0].clone();
        claim(&db, &store, EVENT, &claimed_id, &claimed_user, T4).unwrap();
        assert!(SeenRepo::has(db.conn(), EVENT, &claimed_track, &claimed_user).unwrap());
        // The file and the new track card (M1).
        assert_eq!(DeliveryRepo::count_pending(db.conn()).unwrap(), 8);
        assert_eq!(
            EventRepo::get(db.conn(), EVENT).unwrap().unwrap().state,
            EventState::Active
        );
        (claimed_user, claimed_track)
    };

    let db = Db::open(&database).unwrap();
    let integrity: String = db
        .conn()
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(integrity, "ok");
    assert_eq!(
        EventRepo::get(db.conn(), EVENT).unwrap().unwrap().state,
        EventState::Active
    );
    assert!(
        SeenRepo::has(db.conn(), EVENT, &claimed_track, &claimed_user).unwrap(),
        "the seen ledger is unchanged"
    );
    assert_eq!(DeliveryRepo::count_pending(db.conn()).unwrap(), 8);
    let recovered = DeliveryRepo::pending(db.conn(), 100).unwrap();
    assert_eq!(recovered.len(), 8);
    let discord = FakeDiscord::new();
    let report = dispatch_pending(&db, &store, &discord, T5, 100)
        .await
        .unwrap();
    assert_eq!(report.sent, 8);
    assert_eq!(DeliveryRepo::count_pending(db.conn()).unwrap(), 0);
    for row in &recovered {
        let row = DeliveryRepo::get(db.conn(), &row.id).unwrap().unwrap();
        assert_eq!(row.status, "sent");
        assert_eq!(row.sent_at, Some(T5));
    }
    drop(db);

    let db = Db::open(&database).unwrap();
    let report = dispatch_pending(&db, &store, &discord, T6, 100)
        .await
        .unwrap();
    assert_eq!(report.sent, 0);
    // The start DMs, the offers, and the new track card are private
    // messages; the claimed track is the one file.
    assert_eq!(discord.sent_dms().len(), 7);
    assert_eq!(discord.sent_files().len(), 1);
    assert!(
        !discord.sent_files()[0]
            .file
            .filename
            .contains(claimed_track.as_str())
    );
}

// scenario: A submission is stored before the CDN URL expires
#[tokio::test]
async fn an_attachment_is_downloaded_stored_and_processed_once() {
    use std::sync::{Arc, Mutex};

    use swap_db::ProcessedAttachmentRepo;
    use swap_discord::{
        DiscordChannelId, DiscordUserId, DmAttachment, FakeAttachmentFetcher, InboundEvent,
        MessageId,
    };
    use swap_engine::{FixedClock, InboundService};

    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    open_test_event(&db, &store, EventSettings::default());
    for index in 0..3 {
        join(&db, &store, index);
    }
    lock_roster(&db, EVENT, T1).unwrap();
    generate_schedule(&db, EVENT, T2).unwrap();
    start_event(&db, EVENT, T3).unwrap();
    let offers = open_round(&db, EVENT, 0, T4)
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
        .collect::<Vec<_>>();
    let (user_id, assignment_id, track_code) = offers[0].clone();
    claim(&db, &store, EVENT, &assignment_id, &user_id, T4).unwrap();

    let discord = Arc::new(swap_discord::FakeDiscord::new());
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    let edit = seed_bytes(99);
    let url = "https://cdn.discordapp.com/attachments/1/2/edit.it";
    fetcher.add(url, &edit);
    let db = Arc::new(Mutex::new(db));
    let service = InboundService::new(
        db.clone(),
        store.clone(),
        Arc::new(PassthroughPreparer),
        discord.clone(),
        fetcher,
        Arc::new(FixedClock(T5)),
    );
    let event = InboundEvent::DmAttachment {
        user_id: DiscordUserId::new(user_id.clone()),
        channel_id: DiscordChannelId::new("dm-1"),
        message_id: MessageId::new("m-1"),
        author_name: None,
        author_handle: None,
        attachment: DmAttachment {
            id: "a-1".to_string(),
            filename: "edit.it".to_string(),
            size: edit.len() as u64,
            url: url.to_string(),
        },
    };
    service.process(event.clone()).await.unwrap();
    service.drain_pending().await.unwrap();

    let versions = {
        let db = db.lock().unwrap();
        FileRepo::list_for_track(db.conn(), EVENT, &track_code).unwrap()
    };
    assert_eq!(versions.len(), 2);
    assert!(
        discord
            .sent_dms()
            .iter()
            .any(|sent| { sent.message.content.contains("Got your file for your") })
    );
    {
        let db = db.lock().unwrap();
        assert!(ProcessedAttachmentRepo::is_processed(db.conn(), &user_id, "m-1", "a-1").unwrap());
    }

    service.process(event).await.unwrap();
    let versions = {
        let db = db.lock().unwrap();
        FileRepo::list_for_track(db.conn(), EVENT, &track_code).unwrap()
    };
    assert_eq!(versions.len(), 2);
}

#[tokio::test]
async fn a_claim_command_delivers_the_claimed_file_from_the_outbox() {
    use std::sync::{Arc, Mutex};

    use swap_discord::{
        DiscordUserId, FakeAttachmentFetcher, InboundEvent, InteractionRef, SlashCommand,
    };
    use swap_engine::{FixedClock, InboundService};

    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    open_test_event(&db, &store, EventSettings::default());
    for index in 0..3 {
        join(&db, &store, index);
    }
    lock_roster(&db, EVENT, T1).unwrap();
    generate_schedule(&db, EVENT, T2).unwrap();
    start_event(&db, EVENT, T3).unwrap();
    let offers = open_round(&db, EVENT, 0, T4).unwrap();
    let user_id = match &offers.effects[0] {
        Effect::Offer { user_id, .. } => user_id.clone(),
        other => panic!("expected an offer, got {other:?}"),
    };

    let discord = Arc::new(swap_discord::FakeDiscord::new());
    let service = InboundService::new(
        Arc::new(Mutex::new(db)),
        store,
        Arc::new(PassthroughPreparer),
        discord.clone(),
        Arc::new(FakeAttachmentFetcher::new()),
        Arc::new(FixedClock(T5)),
    );
    service
        .process(InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i-1", "token"),
            user_id: DiscordUserId::new(user_id),
            guild_id: None,
            author_name: None,
            command: SlashCommand::Claim,
            options: Default::default(),
        })
        .await
        .unwrap();
    service.drain_pending().await.unwrap();

    assert_eq!(discord.sent_files().len(), 1);
}

#[tokio::test]
async fn backfill_recovers_a_dm_attachment_after_an_outage() {
    use std::sync::{Arc, Mutex};

    use swap_db::DmCursorRepo;
    use swap_discord::{DiscordUserId, DmAttachment, FakeAttachmentFetcher, InboundDm, MessageId};
    use swap_engine::{FixedClock, InboundService};

    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    open_test_event(&db, &store, EventSettings::default());
    for index in 0..3 {
        join(&db, &store, index);
    }
    lock_roster(&db, EVENT, T1).unwrap();
    generate_schedule(&db, EVENT, T2).unwrap();
    start_event(&db, EVENT, T3).unwrap();
    let offers = open_round(&db, EVENT, 0, T4).unwrap();
    let (user_id, assignment_id, track_code) = match &offers.effects[0] {
        Effect::Offer {
            user_id,
            assignment_id,
            track_code,
            ..
        } => (user_id.clone(), assignment_id.clone(), track_code.clone()),
        other => panic!("expected an offer, got {other:?}"),
    };
    claim(&db, &store, EVENT, &assignment_id, &user_id, T4).unwrap();
    DmCursorRepo::upsert(db.conn(), &user_id, "dm-1", None, T4).unwrap();

    let discord = Arc::new(swap_discord::FakeDiscord::new());
    let edit = seed_bytes(77);
    let url = "https://cdn.discordapp.com/attachments/1/2/backfill.it";
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    fetcher.add(url, &edit);
    discord.push_inbound(
        DiscordUserId::new(user_id.clone()),
        InboundDm {
            author_id: None,
            message_id: MessageId::new("m-backfill"),
            content: String::new(),
            attachments: vec![DmAttachment {
                id: "a-backfill".to_string(),
                filename: "backfill.it".to_string(),
                size: edit.len() as u64,
                url: url.to_string(),
            }],
        },
    );
    let db = Arc::new(Mutex::new(db));
    let service = InboundService::new(
        db.clone(),
        store.clone(),
        Arc::new(PassthroughPreparer),
        discord.clone(),
        fetcher,
        Arc::new(FixedClock(T5)),
    );
    assert_eq!(service.backfill().await.unwrap().handled, 1);
    let versions = {
        let db = db.lock().unwrap();
        FileRepo::list_for_track(db.conn(), EVENT, &track_code).unwrap()
    };
    assert_eq!(versions.len(), 2);
    let cursor = {
        let db = db.lock().unwrap();
        DmCursorRepo::get(db.conn(), &user_id).unwrap().unwrap()
    };
    assert_eq!(cursor.last_seen_message_id.as_deref(), Some("m-backfill"));
}

#[tokio::test]
async fn backfill_rereads_a_multi_file_message_at_the_cursor() {
    use std::sync::{Arc, Mutex};

    use swap_db::DmCursorRepo;
    use swap_discord::{DiscordUserId, DmAttachment, FakeAttachmentFetcher, InboundDm, MessageId};
    use swap_engine::{FixedClock, InboundService};

    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    open_test_event(&db, &store, EventSettings::default());
    for index in 0..3 {
        join(&db, &store, index);
    }
    lock_roster(&db, EVENT, T1).unwrap();
    generate_schedule(&db, EVENT, T2).unwrap();
    start_event(&db, EVENT, T3).unwrap();
    let offers = open_round(&db, EVENT, 0, T4).unwrap();
    let (user_id, assignment_id, track_code) = match &offers.effects[0] {
        Effect::Offer {
            user_id,
            assignment_id,
            track_code,
            ..
        } => (user_id.clone(), assignment_id.clone(), track_code.clone()),
        other => panic!("expected an offer, got {other:?}"),
    };
    claim(&db, &store, EVENT, &assignment_id, &user_id, T4).unwrap();
    // The first file of the message was stored, then the app stopped. The
    // cursor names the message, so the next backfill must read it again.
    swap_db::ProcessedAttachmentRepo::mark(db.conn(), &user_id, "4200", "a-1", T4).unwrap();
    DmCursorRepo::upsert(db.conn(), &user_id, "dm-1", Some("4200"), T4).unwrap();

    let discord = Arc::new(swap_discord::FakeDiscord::new());
    let edit = seed_bytes(79);
    let url = "https://cdn.discordapp.com/attachments/1/2/second.it";
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    fetcher.add(url, &edit);
    discord.push_inbound(
        DiscordUserId::new(user_id.clone()),
        InboundDm {
            author_id: None,
            message_id: MessageId::new("4200"),
            content: String::new(),
            attachments: vec![
                DmAttachment {
                    id: "a-1".to_string(),
                    filename: "first.it".to_string(),
                    size: 64,
                    url: "https://cdn.discordapp.com/attachments/1/2/first.it".to_string(),
                },
                DmAttachment {
                    id: "a-2".to_string(),
                    filename: "second.it".to_string(),
                    size: edit.len() as u64,
                    url: url.to_string(),
                },
            ],
        },
    );
    let db = Arc::new(Mutex::new(db));
    let service = InboundService::new(
        db.clone(),
        store.clone(),
        Arc::new(PassthroughPreparer),
        discord,
        fetcher,
        Arc::new(FixedClock(T5)),
    );
    service.backfill().await.unwrap();
    let versions = {
        let db = db.lock().unwrap();
        FileRepo::list_for_track(db.conn(), EVENT, &track_code).unwrap()
    };
    assert_eq!(
        versions.len(),
        2,
        "the second file of the message is stored"
    );
}

#[tokio::test]
async fn a_permanent_thread_backfill_error_does_not_retry_forever() {
    use std::sync::{Arc, Mutex};

    use swap_db::FallbackThreadRepo;
    use swap_discord::{
        DiscordChannelId, DiscordUserId, FakeAttachmentFetcher, InboundDm, MessageId,
    };
    use swap_engine::{FixedClock, InboundService};

    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    open_test_event(&db, &store, EventSettings::default());
    for index in 0..2 {
        join(&db, &store, index);
    }
    lock_roster(&db, EVENT, T1).unwrap();
    generate_schedule(&db, EVENT, T2).unwrap();
    start_event(&db, EVENT, T3).unwrap();
    let user_id = user(0);
    FallbackThreadRepo::insert(db.conn(), EVENT, &user_id, "thread-gone", T4).unwrap();
    let discord = Arc::new(swap_discord::FakeDiscord::new());
    discord.push_thread_inbound(
        DiscordChannelId::new("thread-gone"),
        InboundDm {
            author_id: Some(DiscordUserId::new(user_id.clone())),
            message_id: MessageId::new("m-gone"),
            content: String::new(),
            attachments: Vec::new(),
        },
    );
    discord.fail_next_fetch(swap_discord::DiscordError::MissingAccess);
    let db = Arc::new(Mutex::new(db));
    let service = InboundService::new(
        db,
        store,
        Arc::new(PassthroughPreparer),
        discord,
        Arc::new(FakeAttachmentFetcher::new()),
        Arc::new(FixedClock(T5)),
    );
    let report = service.backfill().await.unwrap();
    assert_eq!(report.failed, 0, "a deleted thread is not retried forever");
}

#[tokio::test]
async fn backfill_reads_a_thread_file_without_a_dm_cursor() {
    use std::sync::{Arc, Mutex};

    use swap_db::{DmCursorRepo, FallbackThreadRepo};
    use swap_discord::{
        DiscordChannelId, DiscordUserId, DmAttachment, FakeAttachmentFetcher, InboundDm, MessageId,
    };
    use swap_engine::{FixedClock, InboundService};

    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    open_test_event(&db, &store, EventSettings::default());
    for index in 0..3 {
        join(&db, &store, index);
    }
    lock_roster(&db, EVENT, T1).unwrap();
    generate_schedule(&db, EVENT, T2).unwrap();
    start_event(&db, EVENT, T3).unwrap();
    let offers = open_round(&db, EVENT, 0, T4).unwrap();
    let (user_id, assignment_id, track_code) = match &offers.effects[0] {
        Effect::Offer {
            user_id,
            assignment_id,
            track_code,
            ..
        } => (user_id.clone(), assignment_id.clone(), track_code.clone()),
        other => panic!("expected an offer, got {other:?}"),
    };
    claim(&db, &store, EVENT, &assignment_id, &user_id, T4).unwrap();
    // A closed join DM never created a cursor. The thread alone must make the
    // person part of the startup backfill.
    let thread = "thread-fallback-1";
    FallbackThreadRepo::insert(db.conn(), EVENT, &user_id, thread, T4).unwrap();

    let discord = Arc::new(swap_discord::FakeDiscord::new());
    let edit = seed_bytes(78);
    let url = "https://cdn.discordapp.com/attachments/1/2/thread-backfill.it";
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    fetcher.add(url, &edit);
    // The person's DMs are closed; the file arrives in the one thread.
    discord.close_dms(DiscordUserId::new(user_id.clone()));
    discord.push_thread_inbound(
        DiscordChannelId::new(thread.to_string()),
        InboundDm {
            author_id: Some(DiscordUserId::new(user_id.clone())),
            message_id: MessageId::new("m-thread-backfill"),
            content: String::new(),
            attachments: vec![DmAttachment {
                id: "a-thread-backfill".to_string(),
                filename: "thread-backfill.it".to_string(),
                size: edit.len() as u64,
                url: url.to_string(),
            }],
        },
    );
    // A host can post in the thread too, but only the participant's file is
    // stored as the participant's edit.
    let foreign_url = "https://cdn.discordapp.com/attachments/1/2/host.it";
    fetcher.add(foreign_url, &seed_bytes(99));
    discord.push_thread_inbound(
        DiscordChannelId::new(thread.to_string()),
        InboundDm {
            author_id: Some(DiscordUserId::new("host-1")),
            message_id: MessageId::new("m-thread-host"),
            content: String::new(),
            attachments: vec![DmAttachment {
                id: "a-thread-host".to_string(),
                filename: "host.it".to_string(),
                size: 64,
                url: foreign_url.to_string(),
            }],
        },
    );
    let db = Arc::new(Mutex::new(db));
    let service = InboundService::new(
        db.clone(),
        store.clone(),
        Arc::new(PassthroughPreparer),
        discord.clone(),
        fetcher,
        Arc::new(FixedClock(T5)),
    );
    assert_eq!(service.backfill().await.unwrap().handled, 1);
    let versions = {
        let db = db.lock().unwrap();
        FileRepo::list_for_track(db.conn(), EVENT, &track_code).unwrap()
    };
    assert_eq!(versions.len(), 2);
    // A thread message never creates or moves a DM cursor, so an older
    // unread DM is still read on the next startup.
    assert!(
        DmCursorRepo::get(db.lock().unwrap().conn(), &user_id)
            .unwrap()
            .is_none()
    );
}

// D-124: a thread message that mentions the bot and holds only a link is a
// file ask. The startup backfill reads it like the live path.
// scenario: A link in the private thread is read after a restart
#[tokio::test]
async fn backfill_reads_a_thread_link_without_a_dm_cursor() {
    use std::sync::{Arc, Mutex};

    use swap_db::{DmCursorRepo, FallbackThreadRepo};
    use swap_discord::{
        DiscordChannelId, DiscordUserId, FakeAttachmentFetcher, InboundDm, MessageId,
    };
    use swap_engine::{FixedClock, InboundService};

    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    open_test_event(&db, &store, EventSettings::default());
    for index in 0..3 {
        join(&db, &store, index);
    }
    lock_roster(&db, EVENT, T1).unwrap();
    generate_schedule(&db, EVENT, T2).unwrap();
    start_event(&db, EVENT, T3).unwrap();
    let offers = open_round(&db, EVENT, 0, T4).unwrap();
    let (user_id, assignment_id, track_code) = match &offers.effects[0] {
        Effect::Offer {
            user_id,
            assignment_id,
            track_code,
            ..
        } => (user_id.clone(), assignment_id.clone(), track_code.clone()),
        other => panic!("expected an offer, got {other:?}"),
    };
    claim(&db, &store, EVENT, &assignment_id, &user_id, T4).unwrap();
    let thread = "thread-fallback-link";
    FallbackThreadRepo::insert(db.conn(), EVENT, &user_id, thread, T4).unwrap();

    let discord = Arc::new(swap_discord::FakeDiscord::new());
    let edit = seed_bytes(79);
    let url = "https://files.example.com/thread-backfill.it";
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    fetcher.add(url, &edit);
    discord.close_dms(DiscordUserId::new(user_id.clone()));
    discord.push_thread_inbound(
        DiscordChannelId::new(thread.to_string()),
        InboundDm {
            author_id: None,
            message_id: MessageId::new("m-thread-link"),
            content: format!("<@99> {url}"),
            attachments: Vec::new(),
        },
    );
    let db = Arc::new(Mutex::new(db));
    let service = InboundService::new(
        db.clone(),
        store.clone(),
        Arc::new(PassthroughPreparer),
        discord.clone(),
        fetcher,
        Arc::new(FixedClock(T5)),
    );
    assert_eq!(service.backfill().await.unwrap().handled, 1);
    let versions = {
        let db = db.lock().unwrap();
        FileRepo::list_for_track(db.conn(), EVENT, &track_code).unwrap()
    };
    assert_eq!(versions.len(), 2, "the link is stored after the restart");
    assert!(
        DmCursorRepo::get(db.lock().unwrap().conn(), &user_id)
            .unwrap()
            .is_none(),
        "a thread message never moves the DM cursor"
    );
}

#[tokio::test]
async fn backfill_ignores_an_attachment_from_before_the_claim() {
    use std::sync::{Arc, Mutex};

    use swap_db::ProcessedAttachmentRepo;
    use swap_discord::{DiscordUserId, DmAttachment, FakeAttachmentFetcher, InboundDm, MessageId};
    use swap_engine::{FixedClock, InboundService};

    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();
    let claimed_at = 1_700_000_000_i64;
    fixture
        .db
        .conn()
        .execute(
            "UPDATE assignments SET claimed_at = ?1 WHERE id = ?2",
            (claimed_at, &assignment_id),
        )
        .unwrap();
    DmCursorRepo::upsert(fixture.db.conn(), &user_id, "dm-1", None, T4).unwrap();
    let old_message = ((((claimed_at - 3_600) * 1000) - 1_420_070_400_000) as u64) << 22;

    let discord = Arc::new(swap_discord::FakeDiscord::new());
    let url = "https://cdn.discordapp.com/attachments/1/2/old.it";
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    fetcher.add(url, &seed_bytes(88));
    discord.push_inbound(
        DiscordUserId::new(user_id.clone()),
        InboundDm {
            author_id: None,
            message_id: MessageId::new(old_message.to_string()),
            content: String::new(),
            attachments: vec![DmAttachment {
                id: "a-old".to_string(),
                filename: "old.it".to_string(),
                size: seed_bytes(88).len() as u64,
                url: url.to_string(),
            }],
        },
    );
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db.clone(),
        fixture.store.clone(),
        Arc::new(PassthroughPreparer),
        discord,
        fetcher,
        Arc::new(FixedClock(T5)),
    );
    service.backfill().await.unwrap();
    let versions = {
        let db = db.lock().unwrap();
        FileRepo::list_for_track(db.conn(), EVENT, &track_code).unwrap()
    };
    assert_eq!(versions.len(), 1);
    assert!(
        ProcessedAttachmentRepo::is_processed(
            db.lock().unwrap().conn(),
            &user_id,
            &old_message.to_string(),
            "a-old"
        )
        .unwrap()
    );
}

#[tokio::test]
async fn a_failed_backfill_is_retried_for_the_same_participant() {
    use std::sync::{Arc, Mutex};

    use swap_discord::{
        DiscordError, DiscordUserId, DmAttachment, FakeAttachmentFetcher, InboundDm, MessageId,
    };
    use swap_engine::{FixedClock, InboundService};

    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();
    DmCursorRepo::upsert(fixture.db.conn(), &user_id, "dm-1", None, T4).unwrap();

    let discord = Arc::new(swap_discord::FakeDiscord::new());
    let url = "https://cdn.discordapp.com/attachments/1/2/retry.it";
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    fetcher.add(url, &seed_bytes(93));
    discord.push_inbound(
        DiscordUserId::new(user_id.clone()),
        InboundDm {
            author_id: None,
            message_id: MessageId::new("m-retry"),
            content: String::new(),
            attachments: vec![DmAttachment {
                id: "a-retry".to_string(),
                filename: "retry.it".to_string(),
                size: seed_bytes(93).len() as u64,
                url: url.to_string(),
            }],
        },
    );
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db.clone(),
        fixture.store.clone(),
        Arc::new(PassthroughPreparer),
        discord.clone(),
        fetcher,
        Arc::new(FixedClock(T5)),
    );
    service.mark_backfill_pending();
    discord.fail_next_fetch(DiscordError::Transport("offline".to_string()));
    let report = service.backfill().await.unwrap();
    assert_eq!(report.failed, 1);
    assert_eq!(report.handled, 0);
    assert_eq!(
        FileRepo::list_for_track(db.lock().unwrap().conn(), EVENT, &track_code)
            .unwrap()
            .len(),
        1
    );
    assert!(
        AuditRepo::list_for_event(db.lock().unwrap().conn(), EVENT)
            .unwrap()
            .iter()
            .any(|entry| entry.action == "backfill.failed")
    );

    let report = service.retry_backfill().await.unwrap();
    assert_eq!(report.failed, 0);
    assert_eq!(report.handled, 1);
    assert_eq!(
        FileRepo::list_for_track(db.lock().unwrap().conn(), EVENT, &track_code)
            .unwrap()
            .len(),
        2
    );
}

#[tokio::test]
async fn a_signup_seed_attachment_creates_a_seeded_participant() {
    use std::sync::{Arc, Mutex};

    use swap_discord::{
        DiscordChannelId, DiscordUserId, DmAttachment, FakeAttachmentFetcher, InboundEvent,
        MessageId,
    };
    use swap_engine::{FixedClock, InboundService};

    let fixture = Fixture::new(0, 0);
    let discord = Arc::new(swap_discord::FakeDiscord::new());
    let url = "https://cdn.discordapp.com/attachments/1/2/seed.it";
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    fetcher.add(url, &seed_bytes(7));
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db.clone(),
        fixture.store.clone(),
        Arc::new(PassthroughPreparer),
        discord.clone(),
        fetcher,
        Arc::new(FixedClock(T5)),
    );
    service
        .process(InboundEvent::DmAttachment {
            user_id: DiscordUserId::new("user-new"),
            channel_id: DiscordChannelId::new("dm-1"),
            message_id: MessageId::new("m-seed"),
            author_name: Some("Ari".to_string()),
            author_handle: None,
            attachment: DmAttachment {
                id: "a-seed".to_string(),
                filename: "seed.it".to_string(),
                size: seed_bytes(7).len() as u64,
                url: url.to_string(),
            },
        })
        .await
        .unwrap();

    let participant = {
        let db = db.lock().unwrap();
        ParticipantRepo::get(db.conn(), EVENT, "user-new")
            .unwrap()
            .unwrap()
    };
    assert_eq!(participant.membership, Membership::Seeded);
    assert_eq!(participant.display_name, "Ari");
    let tracks = {
        let db = db.lock().unwrap();
        TrackRepo::list_for_event(db.conn(), EVENT).unwrap()
    };
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0].owner_id, "user-new");
    let cursor = {
        let db = db.lock().unwrap();
        DmCursorRepo::get(db.conn(), "user-new").unwrap().unwrap()
    };
    assert_eq!(cursor.last_seen_message_id.as_deref(), Some("m-seed"));

    service.drain_pending().await.unwrap();
    assert!(
        discord
            .sent_dms()
            .iter()
            .any(|dm| dm.message.content.contains("Your seed is in:"))
    );
}

// MSW-200 / MSW-258: the person gets the reason and the change, the host gets
// one card per refusal, and an accepted seed clears it.
#[tokio::test]
async fn a_refused_seed_names_the_reason_and_alerts_the_host_once() {
    use std::sync::{Arc, Mutex};

    use swap_discord::{
        DiscordChannelId, DiscordUserId, DmAttachment, FakeAttachmentFetcher, InboundEvent,
        MessageId,
    };
    use swap_engine::{FixedClock, InboundService};

    let fixture = Fixture::new(0, 0);
    let discord = Arc::new(swap_discord::FakeDiscord::new());
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    let big = "https://cdn.discordapp.com/attachments/1/2/R15.it";
    let good = "https://cdn.discordapp.com/attachments/1/3/seed.it";
    fetcher.add(good, &seed_bytes(9));
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db.clone(),
        fixture.store.clone(),
        Arc::new(PassthroughPreparer),
        discord.clone(),
        fetcher,
        Arc::new(FixedClock(T5)),
    );
    let refused = |message: &str, attachment: &str| InboundEvent::DmAttachment {
        user_id: DiscordUserId::new("user-dana"),
        channel_id: DiscordChannelId::new("dm-1"),
        message_id: MessageId::new(message),
        author_name: Some("Dana".to_string()),
        author_handle: None,
        attachment: DmAttachment {
            id: attachment.to_string(),
            filename: "R15.it".to_string(),
            size: 25 * 1024 * 1024,
            url: big.to_string(),
        },
    };
    service.process(refused("m-1", "a-big")).await.unwrap();
    // A retry of the same bad file is new to the person, one card to the host.
    service.process(refused("m-2", "a-big-2")).await.unwrap();
    service.drain_pending().await.unwrap();

    let sent: Vec<String> = discord
        .sent_dms()
        .iter()
        .map(|dm| dm.message.content.clone())
        .collect();
    assert!(
        sent.iter().any(|text| text.contains(
            "That file is 25 MB. This event takes up to 20 MB. Send a smaller file, or ask the host to raise the limit."
        )),
        "{sent:?}"
    );
    {
        let db = db.lock().unwrap();
        let open = SeedRefusalRepo::list_open(db.conn(), EVENT).unwrap();
        assert_eq!(open.len(), 1, "one card per participant, track, and reason");
        assert_eq!(open[0].user_id, "user-dana");
        assert_eq!(open[0].track_code, "");
        assert_eq!(open[0].display_name, "Dana");
        let refused_entries = AuditRepo::list_for_event(db.conn(), EVENT)
            .unwrap()
            .into_iter()
            .filter(|entry| entry.action == "Seed refused")
            .count();
        assert_eq!(refused_entries, 1, "the audit keeps one entry per refusal");
    }

    service
        .process(InboundEvent::DmAttachment {
            user_id: DiscordUserId::new("user-dana"),
            channel_id: DiscordChannelId::new("dm-1"),
            message_id: MessageId::new("m-3"),
            author_name: Some("Dana".to_string()),
            author_handle: None,
            attachment: DmAttachment {
                id: "a-good".to_string(),
                filename: "seed.it".to_string(),
                size: seed_bytes(9).len() as u64,
                url: good.to_string(),
            },
        })
        .await
        .unwrap();
    let db = db.lock().unwrap();
    assert!(
        SeedRefusalRepo::list_open(db.conn(), EVENT)
            .unwrap()
            .is_empty(),
        "an accepted seed clears the refusal alert"
    );
}

// scenario: A seed cancels the queued pack message
#[tokio::test]
async fn a_seed_cancels_the_queued_seed_ask() {
    use std::sync::{Arc, Mutex};

    use swap_discord::{
        DiscordChannelId, DiscordUserId, DmAttachment, FakeAttachmentFetcher, InboundEvent,
        InteractionRef, MessageId, SlashCommand,
    };
    use swap_engine::{FixedClock, InboundService};

    let fixture = Fixture::new(0, 0);
    let discord = Arc::new(swap_discord::FakeDiscord::new());
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    let url = "https://cdn.discordapp.com/attachments/1/2/seed.it";
    fetcher.add(url, &seed_bytes(7));
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db.clone(),
        fixture.store.clone(),
        Arc::new(PassthroughPreparer),
        discord.clone(),
        fetcher,
        Arc::new(FixedClock(T5)),
    );
    service
        .process(InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i-join", "token"),
            user_id: DiscordUserId::new("user-seed"),
            guild_id: None,
            author_name: Some("Sam".to_string()),
            command: SlashCommand::Join,
            options: Default::default(),
        })
        .await
        .unwrap();
    let pending = {
        let db = db.lock().unwrap();
        DeliveryRepo::pending(db.conn(), 10).unwrap()
    };
    assert!(
        pending.iter().any(|row| row.kind == "pack"),
        "the join queues the pack ask"
    );

    service
        .process(InboundEvent::DmAttachment {
            user_id: DiscordUserId::new("user-seed"),
            channel_id: DiscordChannelId::new("dm-1"),
            message_id: MessageId::new("m-seed"),
            author_name: Some("Sam".to_string()),
            author_handle: None,
            attachment: DmAttachment {
                id: "a-seed".to_string(),
                filename: "seed.it".to_string(),
                size: seed_bytes(7).len() as u64,
                url: url.to_string(),
            },
        })
        .await
        .unwrap();
    let pending = {
        let db = db.lock().unwrap();
        DeliveryRepo::pending(db.conn(), 10).unwrap()
    };
    // D-127: the seed replaces the pack ask, but the person still gets the
    // starter pack once. The cancelled row is re-queued with the after-file
    // caption instead of swallowing the new pack under the same key.
    let pack = pending
        .iter()
        .find(|row| row.kind == "pack")
        .expect("the after-file pack");
    match swap_engine::PendingDelivery::decode(&pack.payload).unwrap() {
        swap_engine::PendingDelivery::Pack { caption, .. } => assert!(
            caption.contains("Send the file here, not the zip"),
            "{caption}"
        ),
        other => panic!("expected a pack, got {other:?}"),
    }

    service.drain_pending().await.unwrap();
    assert!(
        discord
            .sent_dms()
            .iter()
            .any(|dm| dm.message.content.contains("Your seed is in:"))
    );
    assert!(
        !discord
            .sent_dms()
            .iter()
            .any(|dm| dm.message.content.contains("Send one track file")),
        "the bot never asks for a seed that arrived"
    );
}

/// Send one seed DM from a newcomer through the inbound service.
type Newcomer = (
    std::sync::Arc<std::sync::Mutex<Db>>,
    std::sync::Arc<swap_discord::FakeDiscord>,
    tempfile::TempDir,
);

async fn newcomer_seed(fixture: Fixture) -> Newcomer {
    use std::sync::{Arc, Mutex};

    use swap_discord::{
        DiscordChannelId, DiscordUserId, DmAttachment, FakeAttachmentFetcher, InboundEvent,
        MessageId,
    };
    use swap_engine::{FixedClock, InboundService};

    let url = "https://cdn.discordapp.com/attachments/1/2/late.it";
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    fetcher.add(url, &seed_bytes(77));
    let Fixture {
        db,
        store,
        _directory,
    } = fixture;
    let db = Arc::new(Mutex::new(db));
    let discord = Arc::new(swap_discord::FakeDiscord::new());
    let service = InboundService::new(
        db.clone(),
        store,
        Arc::new(PassthroughPreparer),
        discord.clone(),
        fetcher,
        Arc::new(FixedClock(T5)),
    );
    service
        .process(InboundEvent::DmAttachment {
            user_id: DiscordUserId::new("user-late"),
            channel_id: DiscordChannelId::new("dm-late"),
            message_id: MessageId::new("m-late"),
            author_name: Some("Lou".to_string()),
            author_handle: None,
            attachment: DmAttachment {
                id: "a-late".to_string(),
                filename: "late.it".to_string(),
                size: seed_bytes(77).len() as u64,
                url: url.to_string(),
            },
        })
        .await
        .unwrap();
    service.drain_pending().await.unwrap();
    (db, discord, _directory)
}

// scenario: A running queue event takes no new seeds
#[tokio::test]
async fn a_seed_dm_to_an_queue_event_without_late_seeds_is_refused() {
    let fixture = queue_fixture(EventSettings {
        mode: Mode::Queue,
        ..EventSettings::default()
    });
    let (db, discord, _directory) = newcomer_seed(fixture).await;
    let db = db.lock().unwrap();
    assert!(pending_late_seeds(&db, EVENT).unwrap().is_empty());
    assert!(
        ParticipantRepo::get(db.conn(), EVENT, "user-late")
            .unwrap()
            .is_none()
    );
    assert_eq!(
        TrackRepo::list_for_event(db.conn(), EVENT).unwrap().len(),
        3
    );
    assert!(discord.sent_dms().iter().any(|dm| {
        dm.user_id.0 == "user-late"
            && dm
                .message
                .content
                .contains("This event takes no new seeds.")
            && dm.message.content.contains("Ask the host to add you.")
    }));
}

#[tokio::test]
async fn an_active_assignment_wins_over_a_new_signup_event() {
    use std::sync::{Arc, Mutex};

    use swap_discord::{
        DiscordChannelId, DiscordUserId, DmAttachment, FakeAttachmentFetcher, InboundEvent,
        InteractionRef, MessageId, SlashCommand,
    };
    use swap_engine::{FixedClock, InboundService};

    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();
    create_event(
        &fixture.db,
        "evt-2",
        "Next Swap",
        7,
        &EventSettings::default(),
        T5,
    )
    .unwrap();
    open_named_event(&fixture.db, &fixture.store, "evt-2");
    MetaRepo::set(fixture.db.conn(), "host.current_event", "evt-2").unwrap();

    let discord = Arc::new(swap_discord::FakeDiscord::new());
    let url = "https://cdn.discordapp.com/attachments/1/2/edit.it";
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    fetcher.add(url, &seed_bytes(99));
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db.clone(),
        fixture.store.clone(),
        Arc::new(PassthroughPreparer),
        discord.clone(),
        fetcher,
        Arc::new(FixedClock(T5)),
    );
    service
        .process(InboundEvent::DmAttachment {
            user_id: DiscordUserId::new(user_id.clone()),
            channel_id: DiscordChannelId::new("dm-1"),
            message_id: MessageId::new("m-edit"),
            author_name: None,
            author_handle: None,
            attachment: DmAttachment {
                id: "a-edit".to_string(),
                filename: "edit.it".to_string(),
                size: seed_bytes(99).len() as u64,
                url: url.to_string(),
            },
        })
        .await
        .unwrap();
    let active_versions = {
        let db = db.lock().unwrap();
        FileRepo::list_for_track(db.conn(), EVENT, &track_code).unwrap()
    };
    assert_eq!(active_versions.len(), 2);
    let next_tracks = {
        let db = db.lock().unwrap();
        TrackRepo::list_for_event(db.conn(), "evt-2").unwrap()
    };
    assert!(next_tracks.is_empty());
    service
        .process(InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i-join", "token"),
            user_id: DiscordUserId::new(user_id.clone()),
            guild_id: None,
            author_name: None,
            command: SlashCommand::Join,
            options: Default::default(),
        })
        .await
        .unwrap();
    assert!(
        ParticipantRepo::get(db.lock().unwrap().conn(), "evt-2", &user_id)
            .unwrap()
            .is_none()
    );
    service.drain_pending().await.unwrap();
    assert!(
        discord
            .sent_dms()
            .iter()
            .any(|dm| dm.message.content.contains("already in an active event"))
    );
}

#[tokio::test]
async fn a_join_is_refused_while_another_event_is_not_started() {
    use std::sync::{Arc, Mutex};

    use swap_discord::{
        DiscordUserId, FakeAttachmentFetcher, InboundEvent, InteractionRef, SlashCommand,
    };
    use swap_engine::{FixedClock, InboundService};

    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    create_event(
        &fixture.db,
        "evt-2",
        "Next Swap",
        7,
        &EventSettings::default(),
        T5,
    )
    .unwrap();
    open_named_event(&fixture.db, &fixture.store, "evt-2");
    MetaRepo::set(fixture.db.conn(), "host.current_event", "evt-2").unwrap();
    let discord = Arc::new(swap_discord::FakeDiscord::new());
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db.clone(),
        fixture.store.clone(),
        Arc::new(PassthroughPreparer),
        discord.clone(),
        Arc::new(FakeAttachmentFetcher::new()),
        Arc::new(FixedClock(T5)),
    );
    service
        .process(InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i-join", "token"),
            user_id: DiscordUserId::new(user(0)),
            guild_id: None,
            author_name: None,
            command: SlashCommand::Join,
            options: Default::default(),
        })
        .await
        .unwrap();
    assert!(
        ParticipantRepo::get(db.lock().unwrap().conn(), "evt-2", &user(0))
            .unwrap()
            .is_none()
    );
    // The refusal is a durable outbox row, not a direct send.
    assert!(
        DeliveryRepo::pending(db.lock().unwrap().conn(), 100)
            .unwrap()
            .iter()
            .any(|row| row.kind == "dm"
                && row
                    .payload
                    .windows(b"has not started".len())
                    .any(|window| window == b"has not started"))
    );
    service.drain_pending().await.unwrap();
    assert!(
        discord
            .sent_dms()
            .iter()
            .any(|dm| dm.message.content.contains("has not started"))
    );
}

// MSW-151: a seedless join stores the Discord name, not the user ID.
// scenario: A signup without a seed stores the Discord name
// scenario: A signup without a Discord name gets a unique neutral name
#[tokio::test]
async fn a_seedless_join_stores_the_discord_name_not_the_user_id() {
    use std::sync::{Arc, Mutex};

    use swap_discord::{
        DiscordUserId, FakeAttachmentFetcher, InboundEvent, InteractionRef, SlashCommand,
    };
    use swap_engine::{FixedClock, InboundService};

    let fixture = Fixture::new(0, 0);
    let discord = Arc::new(swap_discord::FakeDiscord::new());
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db.clone(),
        fixture.store.clone(),
        Arc::new(PassthroughPreparer),
        discord,
        Arc::new(FakeAttachmentFetcher::new()),
        Arc::new(FixedClock(T1)),
    );
    let join = |user_id: &str, author_name: Option<&str>| InboundEvent::SlashCommand {
        interaction: InteractionRef::new("i-join", "token"),
        user_id: DiscordUserId::new(user_id),
        guild_id: None,
        author_name: author_name.map(str::to_string),
        command: SlashCommand::Join,
        options: Default::default(),
    };
    service
        .process(join("111111111111111111", Some("Mira")))
        .await
        .unwrap();
    service
        .process(join("222222222222222222", None))
        .await
        .unwrap();
    service
        .process(join("333333333333333333", None))
        .await
        .unwrap();
    let name = |user_id: &str| {
        ParticipantRepo::get(db.lock().unwrap().conn(), EVENT, user_id)
            .unwrap()
            .expect("the join must store the participant")
            .display_name
    };
    assert_eq!(name("111111111111111111"), "Mira");
    assert_eq!(name("222222222222222222"), "Unnamed participant 1");
    assert_eq!(name("333333333333333333"), "Unnamed participant 2");
    for user_id in [
        "111111111111111111",
        "222222222222222222",
        "333333333333333333",
    ] {
        assert!(!name(user_id).contains(user_id));
    }
}

// scenario: A soft deadline does not move a track
#[tokio::test]
async fn the_deadline_tick_is_idempotent_and_marks_overdue_without_moving_the_track() {
    use swap_engine::{DeadlineReport, tick_deadlines};

    let base = T4;
    let settings = EventSettings {
        round_window_secs: 100,
        final_round_window_secs: Some(100),
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(3, 0, settings);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        base,
    )
    .unwrap();
    // The other people claim too, so the only reminders are edit steps
    // (unclaimed offers get their own claim ladder, R4 participant M1).
    let others = claim_others(&fixture, &offers, base);
    let discord = swap_discord::FakeDiscord::new();

    let early: DeadlineReport = tick_deadlines(&fixture.db, base + 40).unwrap();
    assert_eq!(early.reminders, 0);
    assert_eq!(early.overdue, 0);

    let half = tick_deadlines(&fixture.db, base + 50).unwrap();
    assert_eq!(half.reminders, 1 + others);
    dispatch_pending(&fixture.db, &fixture.store, &discord, base + 50, 100)
        .await
        .unwrap();
    let sent_before = discord.sent_dms().len();
    // D-113: the reminder names the turn, never the code.
    assert!(discord.sent_dms().iter().any(|dm| {
        dm.message.content.contains("Your Round 2 track is due")
            && !dm.message.content.contains(&track_code)
    }));
    assert_eq!(tick_deadlines(&fixture.db, base + 51).unwrap().reminders, 0);
    assert_eq!(discord.sent_dms().len(), sent_before);

    assert_eq!(
        tick_deadlines(&fixture.db, base + 80).unwrap().reminders,
        1 + others
    );
    assert_eq!(
        tick_deadlines(&fixture.db, base + 95).unwrap().reminders,
        1 + others
    );
    let overdue = tick_deadlines(&fixture.db, base + 100).unwrap();
    assert_eq!(overdue.overdue, 1 + others);
    let assignment = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(assignment.status, AssignmentStatus::Overdue);
    let track = TrackRepo::get(fixture.db.conn(), EVENT, &track_code)
        .unwrap()
        .unwrap();
    assert_eq!(track.state, TrackState::InCustody);
    assert!(
        !fixture
            .db
            .conn()
            .query_row::<i64, _, _>(
                "SELECT COUNT(*) FROM host_decisions WHERE assignment_id = ?1 AND status = 'open'",
                [&assignment_id],
                |row| row.get(0),
            )
            .unwrap()
            .eq(&0)
    );
}
// scenario: A progress reminder names the action
// scenario: A clock jump delivers each missed reminder once
// scenario: Reminders follow the percentage ladder

// scenario: Reminders follow the percentage ladder
#[tokio::test]
async fn the_reminder_ladder_sends_each_step_once_in_order() {
    use swap_engine::tick_deadlines;

    let base = T4;
    let settings = EventSettings {
        round_window_secs: 100,
        final_round_window_secs: Some(100),
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(3, 0, settings);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        base,
    )
    .unwrap();
    // The other people claim too, so the only reminders are edit steps
    // (unclaimed offers get their own claim ladder, R4 participant M1).
    let others = claim_others(&fixture, &offers, base);

    assert_eq!(tick_deadlines(&fixture.db, base + 10).unwrap().reminders, 0);
    // One step per threshold, each once, in order. A late tick never sends
    // two steps in the same minute.
    assert_eq!(
        tick_deadlines(&fixture.db, base + 50).unwrap().reminders,
        1 + others
    );
    assert_eq!(
        tick_deadlines(&fixture.db, base + 80).unwrap().reminders,
        1 + others
    );
    assert_eq!(
        tick_deadlines(&fixture.db, base + 96).unwrap().reminders,
        1 + others
    );
    let discord = swap_discord::FakeDiscord::new();
    dispatch_pending(&fixture.db, &fixture.store, &discord, base + 96, 100)
        .await
        .unwrap();
    let steps: Vec<String> = discord
        .sent_dms()
        .into_iter()
        .filter(|dm| dm.user_id.0 == user_id)
        .map(|dm| dm.message.content)
        .filter(|text| text.contains("Send your edited file here."))
        .collect();
    assert_eq!(steps.len(), 3, "{steps:?}");
    // S5: each step names the time in both forms and the one action.
    assert!(steps.iter().all(|text| {
        text.contains(":F> (<t:")
            && text.contains("Send your edited file here.")
            && !text.contains(&track_code)
    }));
    assert_eq!(tick_deadlines(&fixture.db, base + 97).unwrap().reminders, 0);

    let deadline = tick_deadlines(&fixture.db, base + 100).unwrap();
    assert_eq!(deadline.reminders, 1 + others);
    dispatch_pending(&fixture.db, &fixture.store, &discord, base + 100, 100)
        .await
        .unwrap();
    let timeline: Vec<String> = discord
        .sent_dms()
        .into_iter()
        .filter(|dm| dm.user_id.0 == user_id)
        .map(|dm| dm.message.content)
        .filter(|text| text.contains("Your Round 2 track") || text.contains("your Round 2 track"))
        .collect();
    assert_eq!(
        timeline
            .iter()
            .filter(|text| text.contains("Send your edited file here."))
            .count(),
        3,
        "{timeline:?}"
    );
    assert_eq!(
        timeline
            .iter()
            .filter(|text| text.contains("has passed"))
            .count(),
        1,
        "{timeline:?}"
    );
    let last = timeline.last().unwrap();
    assert!(last.contains("has passed"), "{last}");
    assert!(last.contains("Send your file here"), "{last}");
    assert!(last.contains("press Extend for more time"), "{last}");
    assert!(!last.contains("time button"), "{last}");
}

#[tokio::test]
async fn a_late_tick_sends_only_the_latest_reminder() {
    use swap_engine::tick_deadlines;

    let base = T4;
    let settings = EventSettings {
        round_window_secs: 100,
        final_round_window_secs: Some(100),
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(3, 0, settings);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        base,
    )
    .unwrap();
    // The other people claim too, so the only reminders are edit steps
    // (unclaimed offers get their own claim ladder, R4 participant M1).
    let others = claim_others(&fixture, &offers, base);
    // A late tick finds all three steps due.
    assert_eq!(
        tick_deadlines(&fixture.db, base + 96).unwrap().reminders,
        1 + others
    );
    let discord = swap_discord::FakeDiscord::new();
    dispatch_pending(&fixture.db, &fixture.store, &discord, base + 96, 100)
        .await
        .unwrap();
    let steps: Vec<String> = discord
        .sent_dms()
        .into_iter()
        .filter(|dm| dm.user_id.0 == user_id)
        .map(|dm| dm.message.content)
        .filter(|text| text.contains("Send your edited file here."))
        .collect();
    assert_eq!(steps.len(), 1, "{steps:?}");
    assert!(!steps[0].contains(&track_code), "{}", steps[0]);
    assert_eq!(tick_deadlines(&fixture.db, base + 97).unwrap().reminders, 0);
}

// scenario: A manual edit swaps the two people in the round
#[test]
fn a_manual_edit_swaps_two_assignments_and_validates_the_plan() {
    use swap_engine::{edit_plan_assignment, plan_edit_candidates};

    let fixture = Fixture::with_settings(
        5,
        0,
        EventSettings {
            rounds: Some(2),
            ..EventSettings::default()
        },
    );
    let schedule = fixture.lock_and_schedule();
    let target = schedule
        .iter()
        .find(|assignment| assignment.round == 0)
        .unwrap()
        .clone();
    let owner = TrackRepo::get(fixture.db.conn(), EVENT, &target.track_code)
        .unwrap()
        .unwrap()
        .owner_id;
    let displaced = target.participant_id.clone();
    let candidates = plan_edit_candidates(&fixture.db, EVENT, 0, &target.track_code).unwrap();
    assert!(!candidates.is_empty());
    let candidate = candidates
        .iter()
        .find(|item| item.participant_id != owner)
        .unwrap();
    let candidate_participant = candidate.participant_id.clone();
    let candidate_old_track = candidate.current_track.clone();
    assert!(
        candidates
            .iter()
            .all(|item| item.participant_id != target.participant_id)
    );

    assert!(matches!(
        edit_plan_assignment(&fixture.db, EVENT, 0, &target.track_code, &owner, 1, T4),
        Err(EngineError::PlanOwnTrack { .. })
    ));
    assert!(matches!(
        edit_plan_assignment(
            &fixture.db,
            EVENT,
            0,
            &target.track_code,
            &target.participant_id,
            1,
            T4
        ),
        Err(EngineError::PlanNoChange)
    ));
    let target_track = &target.track_code;
    let holders = schedule
        .iter()
        .filter(|assignment| &assignment.track_code == target_track)
        .collect::<Vec<_>>();
    let repeat_candidate = holders[0];
    let repeat_target = holders[1];
    assert!(matches!(
        edit_plan_assignment(
            &fixture.db,
            EVENT,
            repeat_target.round,
            target_track,
            &repeat_candidate.participant_id,
            1,
            T4
        ),
        Err(EngineError::PlanRepeat { .. })
    ));

    let outcome = edit_plan_assignment(
        &fixture.db,
        EVENT,
        0,
        &target.track_code,
        &candidate_participant,
        1,
        T4,
    )
    .unwrap();
    assert_eq!(outcome.version, 2);
    let after = PlanRepo::list_assignments(fixture.db.conn(), EVENT, 2).unwrap();
    assert_eq!(after.len(), schedule.len());
    let stored = PlanRepo::latest(fixture.db.conn(), EVENT).unwrap().unwrap();
    assert_eq!(stored.version, 2);
    assert_eq!(
        PlanRepo::list_assignments(fixture.db.conn(), EVENT, 1)
            .unwrap()
            .len(),
        schedule.len()
    );
    assert!(
        AuditRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .iter()
            .any(|entry| entry.action == "Schedule edited"
                && entry.detail_json.contains(&displaced)
                && entry.detail_json.contains(&candidate.participant_id))
    );
    assert_eq!(
        after
            .iter()
            .find(|assignment| {
                assignment.round == 0 && assignment.track_code == target.track_code
            })
            .unwrap()
            .participant_id,
        candidate.participant_id
    );
    assert_eq!(
        after
            .iter()
            .find(|assignment| {
                assignment.round == 0 && assignment.track_code == candidate_old_track
            })
            .unwrap()
            .participant_id,
        displaced
    );
    let mut seen = std::collections::BTreeSet::new();
    for assignment in &after {
        assert!(seen.insert((
            assignment.participant_id.clone(),
            assignment.track_code.clone()
        )));
        assert_ne!(
            TrackRepo::get(fixture.db.conn(), EVENT, &assignment.track_code)
                .unwrap()
                .unwrap()
                .owner_id,
            assignment.participant_id
        );
    }
}

// scenario: A complete schedule has no valid single-cell swap
#[test]
fn a_complete_schedule_has_no_valid_single_cell_swap() {
    use swap_engine::{edit_plan_assignment, plan_edit_candidates};

    let fixture = Fixture::new(4, 0);
    let schedule = fixture.lock_and_schedule();
    let target = schedule
        .iter()
        .find(|assignment| assignment.round == 0)
        .unwrap()
        .clone();
    assert!(
        plan_edit_candidates(&fixture.db, EVENT, 0, &target.track_code)
            .unwrap()
            .is_empty()
    );
    let candidates = schedule
        .iter()
        .filter(|assignment| {
            assignment.round == 0 && assignment.participant_id != target.participant_id
        })
        .collect::<Vec<_>>();
    assert!(!candidates.is_empty());
    for candidate in candidates {
        let result = edit_plan_assignment(
            &fixture.db,
            EVENT,
            0,
            &target.track_code,
            &candidate.participant_id,
            1,
            T4,
        );
        assert!(
            result.is_err(),
            "a complete schedule must reject every single-cell swap"
        );
    }
    assert_eq!(
        PlanRepo::latest(fixture.db.conn(), EVENT)
            .unwrap()
            .unwrap()
            .version,
        1
    );
}

// scenario: The host previews and edits the schedule
#[test]
fn every_single_cell_edit_is_valid_or_rejected_without_writing() {
    use swap_engine::edit_plan_assignment;

    let fixture = Fixture::with_settings(
        5,
        0,
        EventSettings {
            rounds: Some(2),
            ..EventSettings::default()
        },
    );
    let schedule = fixture.lock_and_schedule();
    let cells = schedule
        .iter()
        .map(|assignment| (assignment.round, assignment.track_code.clone()))
        .collect::<std::collections::BTreeSet<_>>();
    let people = schedule
        .iter()
        .map(|assignment| assignment.participant_id.clone())
        .collect::<std::collections::BTreeSet<_>>();
    let mut version = PlanRepo::latest(fixture.db.conn(), EVENT)
        .unwrap()
        .unwrap()
        .version;
    for (round, track) in cells {
        for participant in &people {
            let result =
                edit_plan_assignment(&fixture.db, EVENT, round, &track, participant, version, T4);
            match result {
                Ok(outcome) => {
                    assert_eq!(outcome.version, version + 1);
                    version = outcome.version;
                    let assignments =
                        PlanRepo::list_assignments(fixture.db.conn(), EVENT, version).unwrap();
                    let mut pairs = std::collections::BTreeSet::new();
                    let mut round_people = std::collections::BTreeSet::new();
                    let mut round_tracks = std::collections::BTreeSet::new();
                    for assignment in assignments {
                        assert!(pairs.insert((
                            assignment.participant_id.clone(),
                            assignment.track_code.clone()
                        )));
                        assert!(
                            round_people
                                .insert((assignment.round, assignment.participant_id.clone()))
                        );
                        assert!(
                            round_tracks.insert((assignment.round, assignment.track_code.clone()))
                        );
                        assert_ne!(
                            TrackRepo::get(fixture.db.conn(), EVENT, &assignment.track_code)
                                .unwrap()
                                .unwrap()
                                .owner_id,
                            assignment.participant_id
                        );
                    }
                }
                Err(error) => {
                    assert!(
                        matches!(
                            error,
                            EngineError::PlanOwnTrack { .. }
                                | EngineError::PlanRepeat { .. }
                                | EngineError::PlanNoChange
                                | EngineError::PlanParticipantNotInRound
                                | EngineError::PlanCellNotFound { .. }
                                | EngineError::PlanChanged
                                | EngineError::PlanInvalid(_)
                        ),
                        "unexpected error: {error:?}"
                    );
                    assert_eq!(
                        PlanRepo::latest(fixture.db.conn(), EVENT)
                            .unwrap()
                            .unwrap()
                            .version,
                        version
                    );
                }
            }
        }
    }
}

#[test]
fn manual_edit_rejects_a_stale_plan_version_after_start_or_with_paused_people() {
    use swap_engine::edit_plan_assignment;

    let fixture = Fixture::with_settings(
        5,
        0,
        EventSettings {
            rounds: Some(2),
            ..EventSettings::default()
        },
    );
    let schedule = fixture.lock_and_schedule();
    let target = schedule
        .iter()
        .find(|assignment| assignment.round == 0)
        .unwrap()
        .clone();
    let candidate = schedule
        .iter()
        .find(|assignment| {
            assignment.round == 0 && assignment.participant_id != target.participant_id
        })
        .unwrap()
        .clone();
    assert!(matches!(
        edit_plan_assignment(
            &fixture.db,
            EVENT,
            0,
            &target.track_code,
            &candidate.participant_id,
            0,
            T4
        ),
        Err(EngineError::PlanChanged)
    ));
    let mut paused = ParticipantRepo::get(fixture.db.conn(), EVENT, &target.participant_id)
        .unwrap()
        .unwrap();
    paused.readiness = Readiness::Paused;
    ParticipantRepo::upsert(fixture.db.conn(), &paused).unwrap();
    assert!(matches!(
        edit_plan_assignment(
            &fixture.db,
            EVENT,
            0,
            &target.track_code,
            &candidate.participant_id,
            1,
            T4
        ),
        Err(EngineError::PlanInvalid(_))
    ));
}

#[test]
fn manual_edit_rejects_an_incomplete_plan_and_a_started_event() {
    use swap_engine::edit_plan_assignment;

    let fixture = Fixture::with_settings(
        5,
        0,
        EventSettings {
            rounds: Some(2),
            ..EventSettings::default()
        },
    );
    let schedule = fixture.lock_and_schedule();
    let target = schedule
        .iter()
        .find(|assignment| assignment.round == 0)
        .unwrap()
        .clone();
    let candidate = schedule
        .iter()
        .find(|assignment| {
            assignment.round == 0 && assignment.participant_id != target.participant_id
        })
        .unwrap()
        .clone();
    PrivacyRepo::delete_plan_after(fixture.db.conn(), EVENT, &candidate.participant_id, -1)
        .unwrap();
    assert!(matches!(
        edit_plan_assignment(
            &fixture.db,
            EVENT,
            0,
            &target.track_code,
            &candidate.participant_id,
            1,
            T4
        ),
        Err(EngineError::PlanInvalid(_))
    ));

    let started = Fixture::with_settings(
        5,
        0,
        EventSettings {
            rounds: Some(2),
            ..EventSettings::default()
        },
    );
    let schedule = started.lock_and_schedule();
    started.start();
    let target = schedule
        .iter()
        .find(|assignment| assignment.round == 0)
        .unwrap()
        .clone();
    let candidate = schedule
        .iter()
        .find(|assignment| {
            assignment.round == 0 && assignment.participant_id != target.participant_id
        })
        .unwrap()
        .clone();
    assert!(matches!(
        edit_plan_assignment(
            &started.db,
            EVENT,
            0,
            &target.track_code,
            &candidate.participant_id,
            1,
            T4
        ),
        Err(EngineError::WrongEventState { .. })
    ));
}

// scenario: Participants rotate between groups
#[test]
fn group_events_rotate_participants_and_keep_tracks() {
    use std::collections::{BTreeMap, HashSet};

    let settings = EventSettings {
        group_mode: Some("Lookup".to_string()),
        group_count: Some(2),
        group_size: Some(5),
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(10, 0, settings);
    let assignments = fixture.lock_and_schedule();
    assert_eq!(assignments.len(), 90);

    let owners: BTreeMap<String, String> = TrackRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .map(|track| (track.code, track.owner_id))
        .collect();
    let person_group = |user_id: &str| user_id[5..].parse::<usize>().unwrap() / 5;
    let track_group =
        |track_code: &str| person_group(owners.get(track_code).expect("the track has an owner"));
    let mut seen = HashSet::new();
    for assignment in &assignments {
        let owner = owners
            .get(&assignment.track_code)
            .expect("the track has an owner");
        assert_ne!(owner, &assignment.participant_id);
        assert!(
            seen.insert((
                assignment.participant_id.clone(),
                assignment.track_code.clone()
            )),
            "repeat for {} on {}",
            assignment.participant_id,
            assignment.track_code
        );
        if assignment.round < 8 {
            let phase = (assignment.round / 2) as usize;
            let expected = (track_group(&assignment.track_code) + 2 - (phase % 2)) % 2;
            assert_eq!(
                person_group(&assignment.participant_id),
                expected,
                "round {}",
                assignment.round
            );
        }
    }
    for round in 0..9 {
        let people: HashSet<&str> = assignments
            .iter()
            .filter(|assignment| assignment.round == round)
            .map(|assignment| assignment.participant_id.as_str())
            .collect();
        let tracks: HashSet<&str> = assignments
            .iter()
            .filter(|assignment| assignment.round == round)
            .map(|assignment| assignment.track_code.as_str())
            .collect();
        assert_eq!(people.len(), 10);
        assert_eq!(tracks.len(), 10);
    }
}

// scenario: Merge and re-split changes group membership
#[test]
fn the_rotation_setting_reaches_the_group_planner() {
    use std::collections::BTreeMap;

    let settings = EventSettings {
        group_mode: Some("Lookup".to_string()),
        group_count: Some(2),
        group_size: Some(5),
        rotation: Some("Merge/re-split".to_string()),
        // Six rounds keep every phase inside the groups. A longer event can
        // exhaust a group and use the global pool (D-012).
        rounds: Some(6),
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(10, 0, settings);
    let assignments = fixture.lock_and_schedule();
    let owners: BTreeMap<String, String> = TrackRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .map(|track| (track.code, track.owner_id))
        .collect();
    let group = |user_id: &str| user_id[5..].parse::<usize>().unwrap() / 5;
    let mut seen = std::collections::HashSet::new();
    for assignment in &assignments {
        assert_ne!(owners[&assignment.track_code], assignment.participant_id);
        assert!(seen.insert((&assignment.participant_id, &assignment.track_code)));
    }
    // In each base-group or participants-rotation phase, every pair is either
    // inside the base groups or across them. A re-split mixes both kinds.
    let rounds = assignments.iter().map(|a| a.round).max().unwrap() + 1;
    let cadence = swap_core::default_cadence(rounds);
    let phases = rounds.div_ceil(cadence);
    assert!(phases > 1);
    for phase in 1..phases {
        let kinds: std::collections::HashSet<bool> = assignments
            .iter()
            .filter(|assignment| assignment.round / cadence == phase)
            .map(|assignment| {
                group(&assignment.participant_id) == group(&owners[&assignment.track_code])
            })
            .collect();
        assert_eq!(kinds.len(), 2, "phase {phase} did not split again");
    }
}

// scenario: Merge is a repair, not a routine phase
#[test]
fn group_repair_merges_an_underfilled_group_only_when_needed() {
    use swap_engine::repair_group_schedule;

    let settings = EventSettings {
        rounds: Some(4),
        group_mode: Some("Manual".to_string()),
        group_count: Some(2),
        group_size: Some(4),
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(10, 0, settings);
    fixture.lock_and_schedule();
    let before = PlanRepo::latest(fixture.db.conn(), EVENT).unwrap().unwrap();
    let before_settings: EventSettings = serde_json::from_str(&before.settings_json).unwrap();
    // The default rotation does not merge: the plan keeps all 3 groups.
    assert_eq!(
        before_settings.rotation(),
        swap_core::GroupRotation::Participants
    );
    assert_eq!(before_settings.group_count, Some(3));

    let repair = repair_group_schedule(&fixture.db, EVENT, T4).unwrap();
    assert_eq!(repair.version, 2);
    assert_eq!(repair.previous_sizes, vec![4, 4, 2]);
    assert_eq!(repair.sizes, vec![5, 5]);
    let after = PlanRepo::latest(fixture.db.conn(), EVENT).unwrap().unwrap();
    assert_eq!(after.version, 2);
    assert_eq!(after.reason.as_deref(), Some("group repair"));
    let after_settings: EventSettings = serde_json::from_str(&after.settings_json).unwrap();
    assert_eq!(after_settings.group_count, Some(2));
    assert_eq!(after_settings.group_size, Some(5));
    assert_eq!(
        PlanRepo::list_assignments(fixture.db.conn(), EVENT, 2)
            .unwrap()
            .len(),
        40
    );
    assert!(matches!(
        repair_group_schedule(&fixture.db, EVENT, T5),
        Err(EngineError::GroupRepairNotNeeded)
    ));
}

// scenario: The bot reminds the participant to claim
// scenario: An expiry returns the track without a seen mark
#[test]
fn queue_dispatch_offers_without_files_and_expiry_pauses_without_seen() {
    let settings = EventSettings {
        mode: Mode::Queue,
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(4, 0, settings);
    lock_roster(&fixture.db, EVENT, T1).unwrap();
    // The start dispatches the first wave (MSW-279).
    let wave = start_queue_event(&fixture.db, EVENT, T2).unwrap();
    assert_eq!(wave.offers, 4);
    assert_eq!(
        SeenRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .len(),
        0
    );
    let offers: Vec<(String, String, String)> = wave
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
    assert_eq!(offers.len(), 4);
    let (claimed_user, claimed_assignment, _) = &offers[0];
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        claimed_assignment,
        claimed_user,
        T4,
    )
    .unwrap();
    assert_eq!(
        SeenRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .len(),
        1
    );

    let reminder = tick_deadlines(&fixture.db, T2 + 12 * 60 * 60 + 1).unwrap();
    assert_eq!(reminder.reminders, 3);
    let second = tick_deadlines(&fixture.db, T2 + 12 * 60 * 60 + 1).unwrap();
    assert_eq!(second.reminders, 0);

    let expiry = tick_deadlines(&fixture.db, T2 + 24 * 60 * 60 + 1).unwrap();
    assert_eq!(expiry.expired_offers, 3);
    let expired = offers
        .iter()
        .find(|(user, _, _)| user != claimed_user)
        .unwrap();
    let mut participant = ParticipantRepo::get(fixture.db.conn(), EVENT, &expired.0)
        .unwrap()
        .unwrap();
    assert_eq!(participant.readiness, Readiness::Ready);
    // D-118: an expiry is counted for the fill-in order, with no cooldown.
    let state = ExpiryStateRepo::get(fixture.db.conn(), EVENT, &expired.0)
        .unwrap()
        .expect("the expiry is counted");
    assert_eq!(state.expiries, 1);
    participant.updated_at = T2 + 48 * 60 * 60 + 3;
    ParticipantRepo::upsert(fixture.db.conn(), &participant).unwrap();

    let next = dispatch_queue_wave(&fixture.db, EVENT, T2 + 48 * 60 * 60 + 3).unwrap();
    assert!(next.offers >= 1);
    let assignments = AssignmentRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    assert!(!assignments.iter().any(|assignment| {
        assignment.participant_id == expired.0
            && assignment.track_code == expired.2
            && assignment.status != AssignmentStatus::Expired
    }));
}

// scenario: Strict participation requires a high enough claim cap
#[test]
fn strict_participation_refuses_a_low_claim_cap_and_the_host_can_raise_it() {
    let fixture = Fixture::new(5, 0);
    let user_id = user(0);
    // The participant sets a cap below the exchange count before the lock.
    swap_engine::preferences::set_participant_tracks(&fixture.db, EVENT, &user_id, 3, T1).unwrap();
    fixture.lock_roster_only();
    // A participant cannot change the cap after the signups close.
    assert!(
        swap_engine::preferences::set_participant_tracks(&fixture.db, EVENT, &user_id, 4, T2)
            .is_err()
    );
    let error = generate_schedule(&fixture.db, EVENT, T2).unwrap_err();
    match error {
        EngineError::InsufficientHandoffs {
            participant,
            allowed,
            required,
        } => {
            assert_eq!(participant, "User 0");
            assert_eq!(allowed, 3);
            assert_eq!(required, 4);
        }
        other => panic!("expected a claim cap refusal, got {other:?}"),
    }
    // The host raises the cap during schedule review and the plan fits.
    let cap = swap_engine::preferences::set_claim_cap_by_host(&fixture.db, EVENT, &user_id, 4, T2)
        .unwrap();
    assert_eq!(cap, 4);
    assert!(generate_schedule(&fixture.db, EVENT, T3).is_ok());
    let entries = AuditRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let entry = entries
        .iter()
        .find(|entry| entry.action == "Claim cap set")
        .unwrap();
    assert_eq!(entry.actor, "Host");
}

// scenario: By default every extension request asks the host
#[test]
fn by_default_the_first_small_extension_asks_the_host() {
    use swap_engine::{ExtensionStatus, open_decisions, request_extension};

    let settings = EventSettings {
        round_window_secs: 100,
        final_round_window_secs: Some(100),
        ..EventSettings::default()
    };
    assert_eq!(
        settings.extension_policy,
        swap_engine::ExtensionPolicy::AskHost
    );
    let fixture = Fixture::with_settings(2, 0, settings);
    fixture.lock_and_schedule();
    fixture.start();
    let (user_id, assignment_id, _) = fixture.open(0)[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();
    let first = request_extension(&fixture.db, EVENT, &user_id, 6, T4 + 10, true).unwrap();
    assert_eq!(first.status, ExtensionStatus::PendingHost);
    assert_eq!(open_decisions(&fixture.db, EVENT).unwrap().len(), 1);
}

// scenario: The first extension auto-approves up to 6 hours
#[test]
fn the_first_small_extension_is_automatic_and_the_third_is_refused() {
    use swap_engine::{ExtensionStatus, decide_extension, open_decisions, request_extension};

    let settings = EventSettings {
        round_window_secs: 100,
        final_round_window_secs: Some(100),
        extension_policy: swap_engine::ExtensionPolicy::AutoFirstSixHours,
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(2, 0, settings);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();
    let original_due = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();

    assert!(matches!(
        request_extension(&fixture.db, EVENT, &user_id, 2, T4 + 5, true),
        Err(EngineError::InvalidExtensionHours)
    ));
    let first = request_extension(&fixture.db, EVENT, &user_id, 6, T4 + 10, true).unwrap();
    assert_eq!(first.status, ExtensionStatus::Approved);
    assert_eq!(first.due_at, Some(original_due + 6 * 3_600));
    let assignment = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(assignment.status, AssignmentStatus::Claimed);
    assert_eq!(
        TrackRepo::get(fixture.db.conn(), EVENT, &track_code)
            .unwrap()
            .unwrap()
            .state,
        TrackState::InCustody
    );

    let second = request_extension(&fixture.db, EVENT, &user_id, 6, T4 + 20, true).unwrap();
    assert_eq!(second.status, ExtensionStatus::PendingHost);
    let decisions = open_decisions(&fixture.db, EVENT).unwrap();
    assert_eq!(decisions.len(), 1);
    let decision_id = decisions[0].id.clone();
    let approved =
        decide_extension(&fixture.db, &decision_id, true, "extra time", T4 + 30).unwrap();
    assert_eq!(approved.status, ExtensionStatus::Approved);

    let third = request_extension(&fixture.db, EVENT, &user_id, 6, T4 + 40, true).unwrap();
    assert_eq!(third.status, ExtensionStatus::Refused);
    assert_eq!(
        TrackRepo::get(fixture.db.conn(), EVENT, &track_code)
            .unwrap()
            .unwrap()
            .state,
        TrackState::InCustody
    );

    // The log says who acted: the participant asked, the bot auto-approved,
    // and the host approved the later request.
    let entries = AuditRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let requested = entries
        .iter()
        .find(|entry| entry.action == "Extension requested")
        .unwrap();
    assert_eq!(requested.actor, user_id);
    let automatic = entries
        .iter()
        .find(|entry| entry.action == "Extension approved" && entry.at == T4 + 10)
        .unwrap();
    assert_eq!(automatic.actor, "worker");
    assert!(automatic.detail_json.contains("The bot approved"));
    let by_host = entries
        .iter()
        .find(|entry| entry.action == "Extension approved" && entry.at == T4 + 30)
        .unwrap();
    assert_eq!(by_host.actor, "Host");
    assert!(by_host.detail_json.contains("The host approved"));
}

// scenario: Comments are published with attribution
// scenario: The reveal order does not follow submission time
// scenario: The schedule is disclosed at the reveal
#[test]
fn the_reveal_package_carries_titles_comments_and_credits() {
    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let round_zero = fixture.open(0);
    let (user_id, assignment_id, track_code) = round_zero[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T5,
    )
    .unwrap();
    let bytes = seed_bytes(101);
    submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &user_id,
            filename: "edit.it",
            bytes: &bytes,
        },
        T6,
    )
    .unwrap();

    let other_user = &round_zero[1].0;
    assert!(matches!(
        set_track_title(&fixture.db, EVENT, &track_code, "Stolen", other_user, T6),
        Err(EngineError::NotTitleHolder)
    ));
    set_track_title(
        &fixture.db,
        EVENT,
        &track_code,
        "  Midnight Draft  ",
        "host",
        T6,
    )
    .unwrap();
    let owner = TrackRepo::get(fixture.db.conn(), EVENT, &track_code)
        .unwrap()
        .unwrap()
        .owner_id;
    let outsider = round_zero
        .iter()
        .map(|(candidate, _, _)| candidate)
        .find(|candidate| **candidate != user_id && **candidate != owner)
        .unwrap();
    assert!(matches!(
        add_track_comment(
            &fixture.db,
            EVENT,
            &track_code,
            outsider,
            "comment",
            "Not my track",
            T6,
        ),
        Err(EngineError::NotTrackContributor)
    ));
    add_track_comment(
        &fixture.db,
        EVENT,
        &track_code,
        &user_id,
        "comment",
        "  A great bassline.  ",
        T6,
    )
    .unwrap();
    let entries = AuditRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let comment = entries
        .iter()
        .find(|entry| entry.action == "Track comment added")
        .unwrap();
    assert_eq!(comment.actor, user_id);
    let redacted = add_track_comment(
        &fixture.db,
        EVENT,
        &track_code,
        &user_id,
        "questionnaire",
        "I used the seed melody.",
        T6,
    )
    .unwrap();
    redact_track_comment(&fixture.db, &redacted.id, T6).unwrap();
    // The host can add a note that belongs to the host, not to a participant.
    add_track_comment(
        &fixture.db,
        EVENT,
        &track_code,
        swap_engine::HOST_COMMENT_AUTHOR,
        "comment",
        "Thank you for a generous night.",
        T6,
    )
    .unwrap();

    let package = reveal_package(&fixture.db, EVENT).unwrap();
    assert!(!package.published);
    assert_eq!(package.event_state, EventState::Active);
    assert_eq!(package.album.len(), 3);
    assert_eq!(
        package
            .album
            .iter()
            .map(|track| track.position)
            .collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    let codes = package
        .album
        .iter()
        .map(|track| track.track_code.clone())
        .collect::<Vec<_>>();
    assert_eq!(codes, album_order(&codes, 42));
    let track = package
        .album
        .iter()
        .find(|track| track.track_code == track_code)
        .unwrap();
    assert_eq!(track.title.as_deref(), Some("Midnight Draft"));
    assert_eq!(
        track
            .credits
            .iter()
            .filter(|entry| entry.status == AssignmentStatus::Submitted)
            .count(),
        1
    );
    assert_eq!(track.comments.len(), 2);
    assert_eq!(track.comments[0].body, "A great bassline.");
    assert_eq!(
        track.comments[0].author_name,
        ParticipantRepo::get(fixture.db.conn(), EVENT, &user_id)
            .unwrap()
            .unwrap()
            .display_name
    );
    assert_eq!(track.comments[1].body, "Thank you for a generous night.");
    assert_eq!(track.comments[1].participant_id, "host");
    assert_eq!(track.comments[1].author_name, "Host");
    // The host previews the exact channel post before the publish.
    assert_eq!(package.posts.len(), 1);
    let post = &package.posts[0];
    assert!(post.starts_with(&format!("{} — reveal", package.event_name)));
    assert!(post.contains("**Midnight Draft**"));
    assert!(post.contains("A great bassline."));
    assert!(post.contains("Host: Thank you for a generous night."));
    // The schedule is public at the reveal: each track names its seed owner
    // and every editor with the round of the edit.
    for album_track in &package.album {
        assert!(
            post.contains(&format!("Started by {}", album_track.seed_owner_name)),
            "{post}"
        );
        for credit in album_track
            .credits
            .iter()
            .filter(|entry| entry.status == AssignmentStatus::Submitted)
        {
            assert!(
                post.contains(&format!("R{} {}", credit.round + 2, credit.display_name)),
                "{post}"
            );
        }
    }
    assert!(track.versions.iter().any(|version| {
        version.version == 2
            && version.final_version
            && version.holder_id == user_id
            && version.playable
    }));
    assert!(track.versions.iter().any(|version| {
        version.version == 1 && version.role == swap_engine::RevealVersionRole::Seed
    }));
}

// scenario: The last holder names the final track
#[test]
fn the_final_holder_is_asked_for_a_title_once() {
    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let first_round = fixture.open(0);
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
        let bytes = seed_bytes(110 + index as u8);
        submit(
            &fixture.db,
            &fixture.store,
            &PassthroughPreparer,
            &SubmitRequest {
                event_id: EVENT,
                user_id,
                filename: "edit.it",
                bytes: &bytes,
            },
            T6,
        )
        .unwrap();
    }
    let final_offers = fixture.open(1);
    let (user_id, assignment_id, _track_code) = final_offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T5,
    )
    .unwrap();
    let bytes = seed_bytes(200);
    let first = submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &user_id,
            filename: "edit.it",
            bytes: &bytes,
        },
        T6,
    )
    .unwrap();
    // The receipt and the title ask. D-124: only the final editor is asked;
    // the seed owner gets no progress DM before the reveal (D-113).
    assert_eq!(first.effects.len(), 2);
    assert!(first.effects.iter().any(|effect| {
        matches!(effect, Effect::Prompt { content, action: Some(_), .. } if content.contains("Name the track"))
    }));
    assert!(!first.effects.iter().any(|effect| {
        matches!(effect, Effect::Prompt { content, .. } if content.contains("If nobody names it"))
    }));
    assert!(set_track_title_for_user(&fixture.db, EVENT, &user_id, "Final Name", T7).is_ok());
    let early_user = &first_round[0].0;
    assert!(matches!(
        set_track_title_for_user(&fixture.db, EVENT, early_user, "Too Early", T7),
        Err(EngineError::NotTitleHolder)
    ));

    let second_bytes = seed_bytes(201);
    let second = submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &user_id,
            filename: "edit.it",
            bytes: &second_bytes,
        },
        T7,
    )
    .unwrap();
    assert_eq!(second.effects.len(), 1);
}

// scenario: Only the final editor is asked to name the track
#[test]
fn the_previous_submitter_is_not_asked_or_allowed_to_name_the_final_track() {
    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let first_round = fixture.open(0);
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
        let bytes = seed_bytes(120 + index as u8);
        submit(
            &fixture.db,
            &fixture.store,
            &PassthroughPreparer,
            &SubmitRequest {
                event_id: EVENT,
                user_id,
                filename: "edit.it",
                bytes: &bytes,
            },
            T6,
        )
        .unwrap();
    }
    let final_offers = fixture.open(1);
    let (final_user, final_assignment, final_track) = final_offers[0].clone();
    let previous = first_round
        .iter()
        .find(|(_, _, track_code)| track_code == &final_track)
        .map(|(user_id, _, _)| user_id.clone())
        .unwrap();
    assert_ne!(previous, final_user);

    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &final_assignment,
        &final_user,
        T5,
    )
    .unwrap();
    let final_submit = submit(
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
    // D-124: the previous editor gets no simultaneous title prompt.
    assert!(
        !final_submit.effects.iter().any(|effect| matches!(
            effect,
            Effect::Prompt { user_id, .. } if user_id == &previous
        )),
        "{:?}",
        final_submit.effects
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
        Err(EngineError::NotTitleHolder)
    ));

    let untitled = reveal_package(&fixture.db, EVENT).unwrap();
    let untitled_track = untitled
        .album
        .iter()
        .find(|track| track.track_code == final_track)
        .unwrap();
    assert_eq!(untitled_track.title, None);

    // The host can name an untitled track before the reveal (D-124).
    let record =
        set_track_title(&fixture.db, EVENT, &final_track, "Host Name", "host", T7).unwrap();
    assert_eq!(record.title, "Host Name");
    assert_eq!(record.set_by, "host");
}

// scenario: A classic claimed deadline miss counts as seen
#[test]
fn a_missed_deadline_decision_records_seen_and_returns_the_track() {
    use swap_engine::{decide_deadline, open_decisions, tick_deadlines};

    let settings = EventSettings {
        round_window_secs: 100,
        final_round_window_secs: Some(100),
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(2, 0, settings);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();
    // The other turn resolves normally, so the event can report its gaps.
    let (other_user, other_id, _) = offers[1].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &other_id,
        &other_user,
        T4,
    )
    .unwrap();
    submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &other_user,
            filename: "edit.it",
            bytes: &seed_bytes(151),
        },
        T4 + 1,
    )
    .unwrap();
    let due = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    tick_deadlines(&fixture.db, due).unwrap();
    assert_eq!(open_decisions(&fixture.db, EVENT).unwrap().len(), 1);

    decide_deadline(
        &fixture.db,
        &assignment_id,
        "missed",
        0,
        "no submission",
        due + 1,
    )
    .unwrap();
    let assignment = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(assignment.status, AssignmentStatus::SkippedAfterClaim);
    assert_eq!(
        TrackRepo::get(fixture.db.conn(), EVENT, &track_code)
            .unwrap()
            .unwrap()
            .state,
        TrackState::AwaitingHandoff
    );
    assert!(SeenRepo::has(fixture.db.conn(), EVENT, &track_code, &user_id).unwrap());
    assert!(open_decisions(&fixture.db, EVENT).unwrap().is_empty());
    // MSW-121: in classic the track goes on unchanged or to a fill-in; the DM
    // must not say that it returns to a pool.
    let missed = DeliveryRepo::pending(fixture.db.conn(), 1_000)
        .unwrap()
        .into_iter()
        .map(|row| String::from_utf8_lossy(&row.payload).into_owned())
        .find(|payload| payload.contains("as missed"))
        .expect("the missed-turn DM is queued");
    assert!(!missed.contains("pool"), "{missed}");
    // The default fill-in flow is host-appoints: the track becomes an empty
    // spot, so the DM must not promise a next person.
    assert!(
        missed.contains("The host chooses who takes the track next"),
        "{missed}"
    );

    // The reveal is the app's gap report: the missed edit stays a named gap.
    let package = reveal_package(&fixture.db, EVENT).unwrap();
    let track = package
        .album
        .iter()
        .find(|track| track.track_code == track_code)
        .unwrap();
    assert_eq!(track.stats.skips, 1, "the missed edit is a reported gap");
    assert!(track.credits.iter().any(|entry| {
        entry.status == AssignmentStatus::SkippedAfterClaim && entry.display_name == "No edit"
    }));
}

#[test]
fn a_deadline_that_passes_after_an_extension_opens_a_fresh_decision() {
    use swap_engine::{decide_deadline, open_decisions, tick_deadlines};

    let settings = EventSettings {
        round_window_secs: 100,
        final_round_window_secs: Some(100),
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(3, 0, settings);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (user_id, assignment_id, _) = offers[0].clone();
    for (index, (other_user, other_id, _)) in offers[1..].iter().enumerate() {
        claim(&fixture.db, &fixture.store, EVENT, other_id, other_user, T4).unwrap();
        let bytes = seed_bytes(150 + index as u8);
        submit(
            &fixture.db,
            &fixture.store,
            &PassthroughPreparer,
            &SubmitRequest {
                event_id: EVENT,
                user_id: other_user,
                filename: "edit.it",
                bytes: &bytes,
            },
            T4 + 1,
        )
        .unwrap();
    }
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();
    let due = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    tick_deadlines(&fixture.db, due).unwrap();
    assert_eq!(open_decisions(&fixture.db, EVENT).unwrap().len(), 1);
    let round_before = RoundRepo::get(fixture.db.conn(), EVENT, 2)
        .unwrap()
        .unwrap()
        .deadline_at;
    let extended = decide_deadline(
        &fixture.db,
        &assignment_id,
        "extend",
        1,
        "One more hour.",
        due + 1,
    )
    .unwrap();
    let new_due = extended.due_at.expect("the extension moves the deadline");
    assert!(new_due > due);
    // A per-turn extension moves only that turn. The round clock is derived
    // from the latest open turn, so the row must not claim a new round end.
    assert_eq!(
        RoundRepo::get(fixture.db.conn(), EVENT, 2)
            .unwrap()
            .unwrap()
            .deadline_at,
        round_before
    );
    assert!(open_decisions(&fixture.db, EVENT).unwrap().is_empty());
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &assignment_id)
            .unwrap()
            .unwrap()
            .status,
        AssignmentStatus::Claimed
    );

    // The new deadline passes with the participant still silent. A closed
    // decision never means a resolved turn: a fresh decision must exist.
    let report = tick_deadlines(&fixture.db, new_due).unwrap();
    assert_eq!(report.decisions, 1);
    let open = open_decisions(&fixture.db, EVENT).unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].kind, "overdue");
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &assignment_id)
            .unwrap()
            .unwrap()
            .status,
        AssignmentStatus::Overdue
    );

    // The host resolves the turn, and the round can then close.
    decide_deadline(
        &fixture.db,
        &assignment_id,
        "missed",
        0,
        "No file after the extension.",
        new_due + 2,
    )
    .unwrap();
    assert!(open_decisions(&fixture.db, EVENT).unwrap().is_empty());
    assert!(open_round(&fixture.db, EVENT, 1, new_due + 3).is_ok());
}
/// One claimed turn whose deadline passes at the returned time. The other
/// turns of the round are submitted.
fn one_late_turn(settings: EventSettings) -> (Fixture, String, String, i64) {
    let fixture = Fixture::with_settings(3, 0, settings);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (user_id, assignment_id, _) = offers[0].clone();
    finish_round(&fixture, &offers[1..], T4);
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();
    let due = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    (fixture, user_id, assignment_id, due)
}

// D-123: a late file that arrives before the round moves on counts. The
// receipt says so, and the host sees the turn marked late.
// scenario: A late file counts and the host sees it marked late
#[test]
fn a_late_file_counts_and_is_marked_late_for_the_host() {
    let (fixture, user_id, assignment_id, due) = one_late_turn(EventSettings::default());
    tick_deadlines(&fixture.db, due + 1).unwrap();
    let outcome = submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &user_id,
            filename: "edit.it",
            bytes: &seed_bytes(91),
        },
        due + 660,
    )
    .unwrap();
    let receipt = outcome
        .effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Dm { content, .. } => Some(content.clone()),
            _ => None,
        })
        .expect("a receipt");
    assert!(
        receipt.ends_with("It arrived late but counts."),
        "{receipt}"
    );
    assert!(!receipt.contains("the host decides"), "{receipt}");
    assert_eq!(
        AssignmentRepo::late_ids(fixture.db.conn(), EVENT).unwrap(),
        vec![assignment_id]
    );
}

// R5 participant S7: a host clock a few minutes behind Discord must not mark
// a file sent on time as late.
// scenario: A file sent within the clock skew is not late
#[test]
fn a_file_sent_within_the_clock_skew_is_not_late() {
    let (fixture, user_id, assignment_id, due) = one_late_turn(EventSettings::default());
    tick_deadlines(&fixture.db, due + 1).unwrap();
    let outcome = submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &user_id,
            filename: "edit.it",
            bytes: &seed_bytes(92),
        },
        due + 120,
    )
    .unwrap();
    let receipt = outcome
        .effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Dm { content, .. } => Some(content.clone()),
            _ => None,
        })
        .expect("a receipt");
    assert!(!receipt.contains("late"), "{receipt}");
    assert!(
        AssignmentRepo::late_ids(fixture.db.conn(), EVENT)
            .unwrap()
            .is_empty(),
        "the turn is not marked late"
    );
    assert!(AssignmentRepo::get(fixture.db.conn(), &assignment_id).is_ok());
}

fn deadline_prompts(fixture: &Fixture, user_id: &str) -> Vec<String> {
    DeliveryRepo::pending(fixture.db.conn(), 1_000)
        .unwrap()
        .iter()
        .filter_map(|row| swap_engine::PendingDelivery::decode(&row.payload).ok())
        .filter_map(|delivery| match delivery {
            swap_engine::PendingDelivery::Prompt {
                user_id: to,
                content,
                ..
            }
            | swap_engine::PendingDelivery::ActionPrompt {
                user_id: to,
                content,
                ..
            } if to == user_id => Some(content),
            _ => None,
        })
        .filter(|content| content.contains("has passed"))
        .collect()
}

// R3 M2: an extension that the host approves resets the reminders, so the
// new deadline gets its own prompt and its own auto-skip time.
// scenario: An approved extension warns again at the new deadline
#[test]
fn an_approved_participant_extension_warns_again_at_the_new_deadline() {
    use swap_engine::{decide_extension, request_extension, tick_deadlines};

    let settings = EventSettings {
        round_window_secs: 100,
        final_round_window_secs: Some(100),
        auto_skip_grace_hours: Some(2),
        ..EventSettings::default()
    };
    let (fixture, user_id, _assignment_id, due) = one_late_turn(settings);
    tick_deadlines(&fixture.db, due).unwrap();
    assert_eq!(deadline_prompts(&fixture, &user_id).len(), 1);
    let asked = request_extension(&fixture.db, EVENT, &user_id, 6, due + 1, true).unwrap();
    let decision = asked.decision_id.expect("the host decides");
    let approved = decide_extension(&fixture.db, &decision, true, "ok", due + 2).unwrap();
    let new_due = approved.due_at.unwrap();
    tick_deadlines(&fixture.db, new_due).unwrap();
    let prompts = deadline_prompts(&fixture, &user_id);
    assert_eq!(prompts.len(), 2, "{prompts:?}");
    let skip_at = new_due + 2 * 3_600;
    assert!(
        prompts[1].contains(&format!("<t:{skip_at}:F>")),
        "{prompts:?}"
    );
}

// R3 host #3: auto-skip that the host turns on mid-event acts only on the
// deadlines that pass after the change. A turn that was overdue before
// stays with the host.
// scenario: Auto-skip turned on mid-event spares a turn that is already overdue
#[test]
fn auto_skip_turned_on_mid_event_spares_an_overdue_turn() {
    use swap_engine::tick_deadlines;

    let settings = EventSettings {
        round_window_secs: 100,
        final_round_window_secs: Some(100),
        ..EventSettings::default()
    };
    let (fixture, user_id, assignment_id, due) = one_late_turn(settings.clone());
    tick_deadlines(&fixture.db, due).unwrap();
    let on = EventSettings {
        auto_skip_grace_hours: Some(1),
        ..settings
    };
    swap_engine::update_event_settings(
        &fixture.db,
        EVENT,
        "Test Swap",
        &on,
        "Host",
        swap_engine::RoundLengthReason::Other,
        due + 10,
    )
    .unwrap();
    tick_deadlines(&fixture.db, due + 10 + 5 * 3_600).unwrap();
    let row = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(row.status, AssignmentStatus::Overdue, "the host decides");
    assert!(
        deadline_prompts(&fixture, &user_id)
            .iter()
            .all(|prompt| !prompt.contains("skips")),
        "no skip time is promised"
    );
}

// R5 participant S5: the persistent card closes when the bot skips the turn.
// scenario: An auto-skip closes the participant's card
#[test]
fn an_auto_skip_closes_the_participants_track_card() {
    use swap_engine::tick_deadlines;

    let settings = EventSettings {
        round_window_secs: 100,
        final_round_window_secs: Some(100),
        auto_skip_grace_hours: Some(1),
        ..EventSettings::default()
    };
    let (fixture, user_id, assignment_id, due) = one_late_turn(settings);
    tick_deadlines(&fixture.db, due + 3_600).unwrap();
    let closed = DeliveryRepo::pending(fixture.db.conn(), 1_000)
        .unwrap()
        .into_iter()
        .filter_map(|row| swap_engine::PendingDelivery::decode(&row.payload).ok())
        .filter(|delivery| {
            matches!(
                delivery,
                swap_engine::PendingDelivery::TurnCard {
                    user_id: card_user,
                    assignment_id: card_turn,
                    ..
                } if card_user == &user_id && card_turn == &assignment_id
            )
        })
        .filter_map(|delivery| match delivery {
            swap_engine::PendingDelivery::TurnCard {
                content, buttons, ..
            } => Some((content, buttons)),
            _ => None,
        })
        .filter(|(content, _)| content.contains("is no longer yours."))
        .collect::<Vec<_>>();
    assert_eq!(closed.len(), 1, "one closed card is queued");
    assert!(closed[0].1.is_empty(), "the closed card has no buttons");
}

// scenario: A round with an unresolved turn does not close

#[test]
fn a_round_with_an_expired_turn_does_not_close_until_the_host_passes_it() {
    use swap_engine::{pass_fill_in_unchanged, tick_deadlines};

    let settings = EventSettings {
        rounds: Some(2),
        round_window_secs: 100,
        final_round_window_secs: Some(100),
        ..EventSettings::default()
    };
    // Four people and two rounds leave one person free for a fill-in on the
    // expired track, so this turn has a candidate.
    let fixture = Fixture::with_settings(4, 0, settings);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (expired_user, expired_id, expired_track) = offers[0].clone();
    for (index, (user_id, assignment_id, _)) in offers[1..].iter().enumerate() {
        claim(
            &fixture.db,
            &fixture.store,
            EVENT,
            assignment_id,
            user_id,
            T4,
        )
        .unwrap();
        let bytes = seed_bytes(160 + index as u8);
        submit(
            &fixture.db,
            &fixture.store,
            &PassthroughPreparer,
            &SubmitRequest {
                event_id: EVENT,
                user_id,
                filename: "edit.it",
                bytes: &bytes,
            },
            T4 + 1,
        )
        .unwrap();
    }
    let due = AssignmentRepo::get(fixture.db.conn(), &expired_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    tick_deadlines(&fixture.db, due).unwrap();
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &expired_id)
            .unwrap()
            .unwrap()
            .status,
        AssignmentStatus::Expired
    );

    // An expired turn is not a resolution. The next round is the one control
    // that closes this round, and it refuses while the turn is unresolved.
    let blocked = open_round(&fixture.db, EVENT, 1, due + 1).unwrap_err();
    let EngineError::TurnUnresolved { round, track } = blocked else {
        panic!("expected an unresolved turn, got {blocked:?}");
    };
    assert_eq!(round, 2);
    assert_eq!(track, expired_track);
    assert!(
        !swap_engine::unresolved_turns(&fixture.db, EVENT, 0)
            .unwrap()
            .is_empty()
    );

    // The host explicitly passes the track unchanged. The turn is resolved
    // and the round closes.
    pass_fill_in_unchanged(&fixture.db, EVENT, &expired_track, 2, due + 2).unwrap();
    assert!(
        swap_engine::unresolved_turns(&fixture.db, EVENT, 0)
            .unwrap()
            .is_empty()
    );
    assert!(open_round(&fixture.db, EVENT, 1, due + 3).is_ok());
    let _ = expired_user;
}

#[test]
fn a_round_with_only_stranded_turns_opens_and_passes_them() {
    let settings = EventSettings {
        round_window_secs: 100,
        final_round_window_secs: Some(100),
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(3, 0, settings);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    // Nobody claims, so no offer has an owner and no person finished a turn.
    // No person can take an empty track: every turn is stranded.
    let deadline = offers
        .iter()
        .map(|(_, assignment_id, _)| {
            AssignmentRepo::get(fixture.db.conn(), assignment_id)
                .unwrap()
                .unwrap()
                .claim_deadline_at
                .unwrap_or(T4)
        })
        .max()
        .unwrap();
    tick_deadlines(&fixture.db, deadline).unwrap();
    assert_eq!(
        swap_engine::unresolved_turns(&fixture.db, EVENT, 0)
            .unwrap()
            .len(),
        3
    );
    for (_, assignment_id, _) in &offers {
        let assignment = AssignmentRepo::get(fixture.db.conn(), assignment_id)
            .unwrap()
            .unwrap();
        assert!(
            swap_engine::fill_in_candidates(
                &fixture.db,
                EVENT,
                &assignment.track_code,
                2,
                deadline
            )
            .unwrap()
            .is_empty(),
            "no person can take a stranded track"
        );
    }

    // The next round is one host action. It passes each stranded track
    // unchanged and opens, so the host never meets a dead end (MSW-253).
    assert!(open_round(&fixture.db, EVENT, 1, deadline + 1).is_ok());
    assert!(
        swap_engine::unresolved_turns(&fixture.db, EVENT, 0)
            .unwrap()
            .is_empty()
    );
    let passes = AuditRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .filter(|entry| entry.action == "Fill-in passed unchanged")
        .count();
    assert_eq!(passes, 3, "one audit row per passed track");
}

#[test]
fn deadline_flags_and_decisions_survive_a_restart() {
    use swap_engine::tick_deadlines;

    let directory = tempfile::tempdir().unwrap();
    let database = directory.path().join("deadlines.db");
    let store = BlobStore::new(directory.path().join("blobs"));
    let (user_id, assignment_id) = {
        let db = Db::open(&database).unwrap();
        open_test_event(&db, &store, EventSettings::default());
        MetaRepo::set(db.conn(), "host.current_event", EVENT).unwrap();
        for index in 0..3 {
            join(&db, &store, index);
        }
        lock_roster(&db, EVENT, T1).unwrap();
        generate_schedule(&db, EVENT, T2).unwrap();
        start_event(&db, EVENT, T3).unwrap();
        let offers = offers(&open_round(&db, EVENT, 0, T4).unwrap().effects);
        let (user_id, assignment_id, _) = offers[0].clone();
        claim(&db, &store, EVENT, &assignment_id, &user_id, T4).unwrap();
        tick_deadlines(&db, T4 + 43_200).unwrap();
        let deadline = DeadlineRepo::get(db.conn(), &assignment_id)
            .unwrap()
            .unwrap();
        assert!(deadline.reminded_50);
        tick_deadlines(&db, T4 + 86_400).unwrap();
        assert_eq!(
            HostDecisionRepo::list_open(db.conn(), EVENT).unwrap().len(),
            1
        );
        (user_id, assignment_id)
    };

    let db = Db::open(&database).unwrap();
    let report = tick_deadlines(&db, T4 + 86_401).unwrap();
    assert_eq!(report.reminders, 0);
    let deadline = DeadlineRepo::get(db.conn(), &assignment_id)
        .unwrap()
        .unwrap();
    assert!(deadline.reminded_50);
    assert_eq!(
        HostDecisionRepo::list_open(db.conn(), EVENT).unwrap().len(),
        1
    );
    assert_eq!(
        AssignmentRepo::get(db.conn(), &assignment_id)
            .unwrap()
            .unwrap()
            .participant_id,
        user_id
    );
}

#[test]
fn a_signup_after_the_roster_lock_is_refused() {
    let fixture = Fixture::new(2, 0);
    lock_roster(&fixture.db, EVENT, T1).unwrap();
    let error = signup(&fixture.db, EVENT, "late-user", "Late", "UTC", 3, T2).unwrap_err();
    assert!(matches!(error, EngineError::WrongEventState { .. }));
    assert!(
        ParticipantRepo::get(fixture.db.conn(), EVENT, "late-user")
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn stopping_queues_releases_events_waiting_for_backfill() {
    use std::sync::{Arc, Mutex};

    use swap_discord::{
        DiscordChannelId, DiscordError, DiscordUserId, DmAttachment, FakeAttachmentFetcher,
        InboundEvent, InboundHandler, MessageId,
    };
    use swap_engine::{FixedClock, InboundService};

    let fixture = Fixture::new(1, 0);
    DmCursorRepo::upsert(fixture.db.conn(), &user(0), "dm", None, T4).unwrap();
    let discord = Arc::new(swap_discord::FakeDiscord::new());
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db,
        fixture.store.clone(),
        Arc::new(PassthroughPreparer),
        discord.clone(),
        Arc::new(FakeAttachmentFetcher::new()),
        Arc::new(FixedClock(T5)),
    );
    service.mark_backfill_pending();
    discord.fail_next_fetch(DiscordError::Transport("offline".to_string()));
    let report = service.backfill().await.unwrap();
    assert_eq!(report.failed, 1);
    service
        .handle(InboundEvent::DmAttachment {
            user_id: DiscordUserId::new(user(0)),
            channel_id: DiscordChannelId::new("dm"),
            message_id: MessageId::new("m-wait"),
            author_name: None,
            author_handle: None,
            attachment: DmAttachment {
                id: "a-wait".to_string(),
                filename: "wait.it".to_string(),
                size: 4,
                url: "https://cdn.discordapp.com/attachments/1/2/wait.it".to_string(),
            },
        })
        .await
        .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(1), service.stop_queues())
        .await
        .expect("stop_queues must not wait for a pending backfill");
}

#[tokio::test]
async fn a_join_command_creates_a_signed_up_participant() {
    use std::sync::{Arc, Mutex};

    use swap_discord::{
        DiscordUserId, FakeAttachmentFetcher, InboundEvent, InteractionRef, SlashCommand,
    };
    use swap_engine::{FixedClock, InboundService};

    let fixture = Fixture::new(0, 0);
    let discord = Arc::new(swap_discord::FakeDiscord::new());
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db.clone(),
        fixture.store.clone(),
        Arc::new(PassthroughPreparer),
        discord.clone(),
        Arc::new(FakeAttachmentFetcher::new()),
        Arc::new(FixedClock(T5)),
    );
    service
        .process(InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i-join", "token"),
            user_id: DiscordUserId::new("user-join"),
            guild_id: None,
            author_name: None,
            command: SlashCommand::Join,
            // D-086: an option from an old client is ignored. Buttons set
            // the track count and the timezone after the join.
            options: [
                ("timezone".to_string(), "Europe/Stockholm".to_string()),
                ("tracks".to_string(), "6".to_string()),
            ]
            .into_iter()
            .collect(),
        })
        .await
        .unwrap();
    let participant = {
        let db = db.lock().unwrap();
        ParticipantRepo::get(db.conn(), EVENT, "user-join")
            .unwrap()
            .unwrap()
    };
    assert_eq!(participant.membership, Membership::SignedUp);
    assert_eq!(participant.timezone, "UTC");
    assert_eq!(participant.max_handoffs, 20);
    // R7 participant M2: the join DM is in the durable outbox, not sent
    // outside it. The worker delivers it and sets the DM cursor.
    swap_engine::DeliveryWorker::new(db.clone(), fixture.store.clone())
        .drain(discord.as_ref(), T5 + 1, 100)
        .await
        .unwrap();
    let cursor = {
        let db = db.lock().unwrap();
        DmCursorRepo::get(db.conn(), "user-join").unwrap().unwrap()
    };
    // D-127: the join DM must not seed the inbound cursor. A seed that the
    // person sent before it stays unread and is found by the backfill.
    assert!(cursor.last_seen_message_id.is_none());
    assert!(cursor.last_sent_message_id.is_some());
    service
        .process(InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i-join-2", "token"),
            user_id: DiscordUserId::new("user-join"),
            guild_id: None,
            author_name: None,
            command: SlashCommand::Join,
            options: Default::default(),
        })
        .await
        .unwrap();
    let participant = {
        let db = db.lock().unwrap();
        ParticipantRepo::get(db.conn(), EVENT, "user-join")
            .unwrap()
            .unwrap()
    };
    assert_eq!(participant.timezone, "UTC");
    assert_eq!(participant.max_handoffs, 20);
    assert!(discord.sent_dms().iter().any(|dm| {
        dm.message.content.starts_with("Test Swap: You're in.")
            && dm
                .message
                .content
                .contains("Your starter pack is in a separate message in this chat")
    }));
}

#[tokio::test]
async fn a_seed_sent_before_the_join_dm_is_read_at_backfill() {
    use std::sync::{Arc, Mutex};

    use swap_discord::{
        DiscordUserId, DmAttachment, FakeAttachmentFetcher, InboundDm, InboundEvent,
        InteractionRef, MessageId, SlashCommand,
    };
    use swap_engine::{FixedClock, InboundService};

    let fixture = Fixture::new(0, 0);
    let discord = Arc::new(swap_discord::FakeDiscord::new());
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db.clone(),
        fixture.store.clone(),
        Arc::new(PassthroughPreparer),
        discord.clone(),
        fetcher.clone(),
        Arc::new(FixedClock(T5)),
    );
    service
        .process(InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i-join", "token"),
            user_id: DiscordUserId::new("user-join"),
            guild_id: None,
            author_name: None,
            command: SlashCommand::Join,
            options: Default::default(),
        })
        .await
        .unwrap();
    // The app was off when the person sent the seed. It arrived before the
    // join DM that the outbox sends now.
    let bytes = seed_bytes(7);
    let url = "https://cdn.discordapp.com/attachments/1/2/seed.it";
    fetcher.add(url, &bytes);
    discord.push_inbound(
        DiscordUserId::new("user-join"),
        InboundDm {
            author_id: None,
            message_id: MessageId::new("m-seed"),
            content: String::new(),
            attachments: vec![DmAttachment {
                id: "a-seed".to_string(),
                filename: "seed.it".to_string(),
                size: bytes.len() as u64,
                url: url.to_string(),
            }],
        },
    );
    // The join DM sends after the seed. It must not move the seen cursor.
    swap_engine::DeliveryWorker::new(db.clone(), fixture.store.clone())
        .drain(discord.as_ref(), T5 + 1, 100)
        .await
        .unwrap();
    let report = service.backfill().await.unwrap();
    assert_eq!(report.handled, 1, "the seed is read once");
    let db = db.lock().unwrap();
    let cursor = DmCursorRepo::get(db.conn(), "user-join").unwrap().unwrap();
    assert_eq!(cursor.last_seen_message_id.as_deref(), Some("m-seed"));
    assert!(
        TrackRepo::list_for_event(db.conn(), EVENT)
            .unwrap()
            .iter()
            .any(|track| track.owner_id == "user-join")
    );
}

#[tokio::test]
async fn queued_attachments_keep_their_message_order() {
    use std::sync::{Arc, Mutex};

    use swap_discord::{
        DiscordChannelId, DiscordUserId, DmAttachment, FakeAttachmentFetcher, InboundEvent,
        InboundHandler, MessageId,
    };
    use swap_engine::{FixedClock, InboundService};

    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();

    let discord = Arc::new(swap_discord::FakeDiscord::new());
    let fetcher = Arc::new(FakeAttachmentFetcher::new());
    let first = seed_bytes(91);
    let second = seed_bytes(92);
    let first_url = "https://cdn.discordapp.com/attachments/1/2/first.it";
    let second_url = "https://cdn.discordapp.com/attachments/1/2/second.it";
    fetcher.add(first_url, &first);
    fetcher.add(second_url, &second);
    let db = Arc::new(Mutex::new(fixture.db));
    let service = InboundService::new(
        db.clone(),
        fixture.store.clone(),
        Arc::new(PassthroughPreparer),
        discord,
        fetcher,
        Arc::new(FixedClock(T5)),
    );
    for (message_id, url, bytes) in [("m-1", first_url, &first), ("m-2", second_url, &second)] {
        service
            .handle(InboundEvent::DmAttachment {
                user_id: DiscordUserId::new(user_id.clone()),
                channel_id: DiscordChannelId::new("dm-1"),
                message_id: MessageId::new(message_id),
                author_name: None,
                author_handle: None,
                attachment: DmAttachment {
                    id: format!("a-{message_id}"),
                    filename: "edit.it".to_string(),
                    size: bytes.len() as u64,
                    url: url.to_string(),
                },
            })
            .await
            .unwrap();
    }
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            let count = {
                let db = db.lock().unwrap();
                FileRepo::list_for_track(db.conn(), EVENT, &track_code)
                    .unwrap()
                    .len()
            };
            if count >= 3 {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let versions = {
        let db = db.lock().unwrap();
        FileRepo::list_for_track(db.conn(), EVENT, &track_code).unwrap()
    };
    assert_eq!(versions.len(), 3);
    assert_eq!(versions[2].sha256, sha256_hex(&second));
}

#[tokio::test]
async fn stopped_queues_reject_new_events() {
    use std::sync::{Arc, Mutex};

    use swap_discord::{
        DiscordChannelId, DiscordUserId, DmAttachment, FakeAttachmentFetcher, InboundEvent,
        InboundHandler, MessageId,
    };
    use swap_engine::{FixedClock, InboundService};

    let directory = tempfile::tempdir().unwrap();
    let db = Arc::new(Mutex::new(Db::open_in_memory().unwrap()));
    let service = InboundService::new(
        db,
        BlobStore::new(directory.path().join("blobs")),
        Arc::new(PassthroughPreparer),
        Arc::new(swap_discord::FakeDiscord::new()),
        Arc::new(FakeAttachmentFetcher::new()),
        Arc::new(FixedClock(T5)),
    );
    service.stop_queues().await;
    let error = service
        .handle(InboundEvent::DmAttachment {
            user_id: DiscordUserId::new("u-1"),
            channel_id: DiscordChannelId::new("dm-1"),
            message_id: MessageId::new("m-1"),
            author_name: None,
            author_handle: None,
            attachment: DmAttachment {
                id: "a-1".to_string(),
                filename: "late.it".to_string(),
                size: 4,
                url: "https://cdn.discordapp.com/attachments/1/2/late.it".to_string(),
            },
        })
        .await;
    assert!(error.is_err());
    service.stop_queues().await;
}

// scenario: A participant with no assignment cannot submit
#[tokio::test]
async fn an_offer_holder_cannot_submit_before_a_claim() {
    use std::sync::{Arc, Mutex};

    use swap_discord::{
        DiscordChannelId, DiscordUserId, DmAttachment, FakeAttachmentFetcher, InboundEvent,
        MessageId,
    };
    use swap_engine::{FixedClock, InboundService};

    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    open_test_event(&db, &store, EventSettings::default());
    for index in 0..3 {
        join(&db, &store, index);
    }
    lock_roster(&db, EVENT, T1).unwrap();
    generate_schedule(&db, EVENT, T2).unwrap();
    start_event(&db, EVENT, T3).unwrap();
    let offers = open_round(&db, EVENT, 0, T4).unwrap();
    let user_id = match &offers.effects[0] {
        Effect::Offer { user_id, .. } => user_id.clone(),
        other => panic!("expected an offer, got {other:?}"),
    };
    let discord = Arc::new(swap_discord::FakeDiscord::new());
    let service = InboundService::new(
        Arc::new(Mutex::new(db)),
        store,
        Arc::new(PassthroughPreparer),
        discord.clone(),
        Arc::new(FakeAttachmentFetcher::new()),
        Arc::new(FixedClock(T5)),
    );
    service
        .process(InboundEvent::DmAttachment {
            user_id: DiscordUserId::new(user_id),
            channel_id: DiscordChannelId::new("dm-1"),
            message_id: MessageId::new("m-1"),
            author_name: None,
            author_handle: None,
            attachment: DmAttachment {
                id: "a-1".to_string(),
                filename: "edit.it".to_string(),
                size: 10,
                url: "https://cdn.discordapp.com/attachments/1/2/edit.it".to_string(),
            },
        })
        .await
        .unwrap();
    assert_eq!(discord.sent_files().len(), 0);
    service.drain_pending().await.unwrap();
    assert!(
        discord
            .sent_dms()
            .iter()
            .any(|sent| sent.message.content.contains("no active track"))
    );
}

#[test]
fn an_attachment_source_is_marked_in_the_submit_transaction() {
    let fixture = Fixture::new(3, 0);
    let assignments = fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();
    let bytes = seed_bytes(55);
    let request = SubmitRequest {
        event_id: EVENT,
        user_id: &user_id,
        filename: "edit.it",
        bytes: &bytes,
    };
    let source = swap_engine::SubmissionSource {
        message_id: "m-1",
        attachment_id: "a-1",
        sender_names: &[],
    };
    swap_engine::submit_attachment(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &request,
        source,
        T5,
    )
    .unwrap();
    let error = swap_engine::submit_attachment(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &request,
        source,
        T5,
    )
    .unwrap_err();
    assert!(matches!(error, EngineError::AttachmentAlreadyProcessed));
    let versions = FileRepo::list_for_track(fixture.db.conn(), EVENT, &track_code).unwrap();
    assert_eq!(versions.len(), 2);
    assert!(!assignments.is_empty());
}

// scenario: The host cannot lock fewer than two seeds
#[test]
fn seed_round_open_requires_two_seeds() {
    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    create_event_with_secret(
        &db,
        EVENT,
        "Seed Gate",
        42,
        &EventSettings::default(),
        Some(SECRET),
        T0,
    )
    .unwrap();

    let blob = store.store(b"IMPMseed-gate-pack").unwrap();
    PackRepo::insert(
        db.conn(),
        &PackRecord {
            id: "seed-gate-pack".to_string(),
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
    open_seed_round(&db, EVENT, T0 + 100_000, None, T0).unwrap();
    assert_eq!(
        EventRepo::get(db.conn(), EVENT).unwrap().unwrap().state,
        EventState::Signup
    );

    join(&db, &store, 0);
    assert!(matches!(
        lock_roster(&db, EVENT, T1),
        Err(EngineError::SeedMinimum {
            seeds: 1,
            minimum: 2
        })
    ));
    join(&db, &store, 1);
    let locked = lock_roster(&db, EVENT, T1).unwrap();
    assert_eq!(locked.active, 2);
    let round = RoundRepo::get(db.conn(), EVENT, 1).unwrap().unwrap();
    assert_eq!(round.status, swap_core::RoundStatus::Closed);
    assert!(
        EventRepo::seed_round_closed_at(db.conn(), EVENT)
            .unwrap()
            .is_some()
    );
}

fn seed_post(effects: &[Effect]) -> String {
    effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Channel { content, .. } => Some(content.clone()),
            _ => None,
        })
        .expect("the seed round posts instructions")
}
// scenario: A no-pack event opens without a pack
#[test]
fn a_no_pack_event_opens_without_a_pack() {
    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    // D-118: no uploaded pack means no pack.
    let settings = EventSettings::default();
    create_event_with_secret(&db, EVENT, "No Pack", 42, &settings, Some(SECRET), T0).unwrap();
    let opened = open_seed_round(&db, EVENT, T0 + 100_000, Some("seed-channel"), T0).unwrap();
    assert_eq!(opened.pack_id, None);
    assert_eq!(
        EventRepo::get(db.conn(), EVENT).unwrap().unwrap().state,
        EventState::Signup
    );
    let post = seed_post(&opened.effects);
    assert!(
        post.contains("Run /swap join in this server. Make one track and send it"),
        "{post}"
    );
    assert!(!post.contains("starter pack"), "{post}");
    join(&db, &store, 0);
    join(&db, &store, 1);
    lock_roster(&db, EVENT, T1).unwrap();
    generate_schedule(&db, EVENT, T2).unwrap();
}

// scenario: A late seed waits for host approval
#[test]
fn a_late_seed_is_held_and_the_host_can_accept_it() {
    let fixture = Fixture::new(2, 0);
    let user_id = user(2);
    let outcome = join_with_seed(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: &user_id,
            display_name: "Late Person",
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &seed_bytes(22),
        },
        T0 + 2_000_000,
    )
    .unwrap();
    assert!(outcome.held);
    let held_dm = outcome
        .effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Dm { content, .. } => Some(content.clone()),
            _ => None,
        })
        .expect("the held seed sends one DM");
    assert!(held_dm.contains("arrived after the deadline"), "{held_dm}");
    assert!(held_dm.contains("The host must approve it"), "{held_dm}");
    let held = pending_late_seeds(&fixture.db, EVENT).unwrap();
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].user_id, user_id);

    // The host can also reject a late seed before the close.
    let rejected = join_with_seed(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: &user(3),
            display_name: "Later Person",
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &seed_bytes(23),
        },
        T0 + 2_000_000,
    )
    .unwrap();
    assert!(rejected.held);
    reject_late_seed(
        &fixture.db,
        EVENT,
        rejected.late_seed_id.as_deref().unwrap(),
        "the roster is full",
        T0 + 2_000_001,
    )
    .unwrap();

    accept_late_seed(&fixture.db, EVENT, &held[0].id, T0 + 2_000_001).unwrap();
    assert!(pending_late_seeds(&fixture.db, EVENT).unwrap().is_empty());
    let locked = lock_roster(&fixture.db, EVENT, T1).unwrap();
    assert_eq!(locked.active, 3);
}

// D-126: a paused signup keeps taking seeds, so its held seeds stay
// reviewable. R8-1 finding 9.
#[test]
fn a_held_late_seed_is_accepted_while_the_signup_is_paused() {
    let fixture = Fixture::new(2, 0);
    let user_id = user(2);
    let outcome = join_with_seed(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: &user_id,
            display_name: "Late Person",
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &seed_bytes(24),
        },
        T0 + 2_000_000,
    )
    .unwrap();
    assert!(outcome.held);
    let held = pending_late_seeds(&fixture.db, EVENT).unwrap();
    assert_eq!(held.len(), 1);

    swap_engine::pause_event(&fixture.db, EVENT, T0 + 2_000_001).unwrap();

    let feasibility =
        swap_engine::late_seed_feasibility(&fixture.db, EVENT, &held[0].id, T0 + 2_000_002)
            .unwrap();
    assert!(feasibility.allowed, "{feasibility:?}");
    accept_late_seed(&fixture.db, EVENT, &held[0].id, T0 + 2_000_003).unwrap();
    assert!(pending_late_seeds(&fixture.db, EVENT).unwrap().is_empty());
    let participant = ParticipantRepo::get(fixture.db.conn(), EVENT, &user_id)
        .unwrap()
        .unwrap();
    assert_eq!(participant.membership, Membership::Seeded);
}

// R5 participant S1: a queue has no rounds, so a rejected late seed says
// that joining closes, not Round 1.
// scenario: A queue late-seed refusal names joining
#[test]
fn a_queue_late_seed_refusal_names_joining() {
    let fixture = Fixture::with_settings(
        2,
        0,
        EventSettings {
            mode: Mode::Queue,
            ..EventSettings::default()
        },
    );
    let late = join_with_seed(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: "user-late",
            display_name: "Late Person",
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &seed_bytes(24),
        },
        T0 + 2_000_000,
    )
    .unwrap();
    assert!(late.held);
    reject_late_seed(
        &fixture.db,
        EVENT,
        late.late_seed_id.as_deref().unwrap(),
        "the roster is full",
        T0 + 2_000_001,
    )
    .unwrap();
    let text = DeliveryRepo::pending(fixture.db.conn(), 1_000)
        .unwrap()
        .into_iter()
        .filter_map(|row| swap_engine::PendingDelivery::decode(&row.payload).ok())
        .find_map(|delivery| match delivery {
            swap_engine::PendingDelivery::Dm { content, .. }
                if content.contains("did not add your seed") =>
            {
                Some(content)
            }
            _ => None,
        })
        .expect("the refusal reaches the person");
    assert!(text.contains("joining closes"), "{text}");
    assert!(!text.contains("Round 1"), "{text}");
}

// scenario: One classic round has one shared deadline
// scenario: The final exchange round uses the final duration
#[test]
fn a_classic_round_has_one_shared_deadline_and_the_final_round_follows_it() {
    let fixture = Fixture::new(4, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let first = fixture.open(0);
    let due = AssignmentRepo::get(fixture.db.conn(), &first[0].1)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    assert_eq!(due, T4 + 86_400);
    for (_, assignment_id, _) in &first {
        assert_eq!(
            AssignmentRepo::get(fixture.db.conn(), assignment_id)
                .unwrap()
                .unwrap()
                .due_at,
            Some(due),
            "every offer in the round shares one deadline"
        );
    }
    let round = RoundRepo::get(fixture.db.conn(), EVENT, 2)
        .unwrap()
        .unwrap();
    assert_eq!(round.deadline_at, Some(T4 + 86_400));

    // A claim before the deadline uses the same edit deadline.
    let (claimed_user, claimed_id, _) = &first[0];
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        claimed_id,
        claimed_user,
        T4 + 1,
    )
    .unwrap();
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), claimed_id)
            .unwrap()
            .unwrap()
            .due_at,
        Some(due)
    );

    // The bot states that deadline as a Discord timestamp.
    let discord = swap_discord::FakeDiscord::new();
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(dispatch_pending(
            &fixture.db,
            &fixture.store,
            &discord,
            T4,
            100,
        ))
        .unwrap();
    assert!(
        discord
            .sent_dms()
            .iter()
            .any(|dm| dm.message.content.contains(&format!("<t:{due}:F>"))),
        "the offer names the shared deadline"
    );

    for (user_id, assignment_id, _) in &first {
        skip(&fixture.db, EVENT, user_id, T4 + 10).unwrap();
        let _ = assignment_id;
    }

    let middle = fixture.open(1);
    assert_eq!(
        RoundRepo::get(fixture.db.conn(), EVENT, 3)
            .unwrap()
            .unwrap()
            .deadline_at,
        Some(T4 + 86_400)
    );
    for (user_id, _, _) in &middle {
        skip(&fixture.db, EVENT, user_id, T4 + 10).unwrap();
    }

    // No final round length: the final round uses the round window.
    let final_round = fixture.open(2);
    assert_eq!(final_round.len(), 4);
    assert_eq!(
        RoundRepo::get(fixture.db.conn(), EVENT, 4)
            .unwrap()
            .unwrap()
            .deadline_at,
        Some(T4 + 86_400)
    );
}

#[test]
fn moving_a_round_deadline_shifts_planned_rounds_and_the_reveal() {
    let fixture = Fixture::new(4, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (user_id, assignment_id, _) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();
    let reveal_before = EventRepo::reveal_at(fixture.db.conn(), EVENT)
        .unwrap()
        .unwrap();
    let planned_before = RoundRepo::get(fixture.db.conn(), EVENT, 3)
        .unwrap()
        .unwrap()
        .deadline_at
        .unwrap();
    let new_deadline = T4 + 2 * 86_400;
    let moved = move_round_deadline(
        &fixture.db,
        EVENT,
        2,
        new_deadline,
        "server outage",
        T4 + 100,
    )
    .unwrap();
    assert_eq!(moved.moved, 4);
    assert!(moved.effects.iter().any(|effect| matches!(
        effect,
        Effect::Dm { content, .. } if content.contains(&format!("now due <t:{new_deadline}:f>"))
    )));
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &assignment_id)
            .unwrap()
            .unwrap()
            .due_at,
        Some(new_deadline)
    );
    assert_eq!(
        RoundRepo::get(fixture.db.conn(), EVENT, 3)
            .unwrap()
            .unwrap()
            .deadline_at,
        Some(planned_before + 86_400)
    );
    assert_eq!(
        EventRepo::reveal_at(fixture.db.conn(), EVENT).unwrap(),
        Some(reveal_before + 86_400)
    );
}

#[test]
fn moving_a_round_deadline_keeps_unclaimed_offers_claimable() {
    let fixture = Fixture::new(4, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    assert_eq!(offers.len(), 4);
    let old_deadline = T4 + 86_400;
    let new_deadline = T4 + 2 * 86_400;
    let moved = move_round_deadline(
        &fixture.db,
        EVENT,
        2,
        new_deadline,
        "host moved the round",
        T4 + 100,
    )
    .unwrap();
    // An unclaimed offer has no file to send; it asks for a claim or skip.
    let offered_dm = moved
        .effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Dm {
                user_id, content, ..
            } if user_id == &offers[0].0 => Some(content),
            _ => None,
        })
        .expect("the offered person hears the new time");
    assert!(offered_dm.contains("Claim it or skip it"), "{offered_dm}");
    assert!(!offered_dm.contains("Send the file"), "{offered_dm}");

    tick_deadlines(&fixture.db, old_deadline + 1).unwrap();
    for (user_id, assignment_id, _) in &offers {
        let assignment = AssignmentRepo::get(fixture.db.conn(), assignment_id)
            .unwrap()
            .unwrap();
        assert_eq!(
            assignment.status,
            AssignmentStatus::Offered,
            "{user_id} must still have a claimable offer"
        );
        assert_eq!(assignment.claim_deadline_at, Some(new_deadline));
    }
    let (user_id, assignment_id, _) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        old_deadline + 60,
    )
    .expect("the moved deadline must allow the claim");
}

/// Claim every offer except the first at `now`; returns how many.
fn claim_others(fixture: &Fixture, offers: &[(String, String, String)], now: i64) -> usize {
    for (user_id, assignment_id, _) in &offers[1..] {
        claim(
            &fixture.db,
            &fixture.store,
            EVENT,
            assignment_id,
            user_id,
            now,
        )
        .unwrap();
    }
    offers.len() - 1
}

/// The claim reminders queued for one assignment, in queue order.
fn queued_claim_reminders(db: &Db, assignment: &str) -> Vec<String> {
    DeliveryRepo::pending(db.conn(), 1_000)
        .unwrap()
        .iter()
        .filter_map(|row| swap_engine::PendingDelivery::decode(&row.payload).ok())
        .filter_map(|delivery| match delivery {
            swap_engine::PendingDelivery::ClaimReminder {
                assignment_id,
                content,
                ..
            } if assignment_id == assignment => Some(content),
            _ => None,
        })
        .collect()
}

// R4 participant M1: an unclaimed rounds-mode offer gets the 50/80/95%
// reminders with Claim and Skip, not silence until it expires.
// scenario: An unclaimed round offer gets the deadline reminders
#[test]
fn an_unclaimed_round_offer_gets_the_ladder_reminders() {
    let fixture = Fixture::new(4, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (_, assignment_id, _) = offers[0].clone();
    let offered_at = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap()
        .offered_at;
    let deadline = T4 + 86_400;
    let span = deadline - offered_at;
    tick_deadlines(&fixture.db, offered_at + span * 40 / 100).unwrap();
    assert!(queued_claim_reminders(&fixture.db, &assignment_id).is_empty());
    for percent in [51, 81, 96] {
        tick_deadlines(&fixture.db, offered_at + span * percent / 100).unwrap();
    }
    // A second tick in the same step sends nothing new.
    tick_deadlines(&fixture.db, offered_at + span * 97 / 100).unwrap();
    let reminders = queued_claim_reminders(&fixture.db, &assignment_id);
    assert_eq!(reminders.len(), 3, "{reminders:?}");
    for reminder in &reminders {
        assert!(
            reminder.starts_with("Your offer is still unclaimed. Press Claim to get the file."),
            "{reminder}"
        );
        assert!(
            reminder.contains(&format!("<t:{deadline}:R>")),
            "{reminder}"
        );
    }
}

// R5 host M4: the offer ladder and the edit ladder share the reminder marks,
// so a claim after an offer reminder must reset them. Otherwise the claimed
// turn gets no edit reminder.
// scenario: A claim after an offer reminder starts its own edit ladder
#[test]
fn a_claim_after_an_offer_reminder_starts_the_edit_ladder() {
    let fixture = Fixture::new(4, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (user_id, assignment_id, _) = offers[0].clone();
    let offered_at = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap()
        .offered_at;
    let deadline = T4 + 86_400;
    let span = deadline - offered_at;

    tick_deadlines(&fixture.db, offered_at + span * 50 / 100).unwrap();
    assert_eq!(queued_claim_reminders(&fixture.db, &assignment_id).len(), 1);

    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        offered_at + span * 60 / 100,
    )
    .unwrap();

    tick_deadlines(&fixture.db, offered_at + span * 61 / 100).unwrap();
    let edit_reminders = DeliveryRepo::pending(fixture.db.conn(), 1_000)
        .unwrap()
        .into_iter()
        .filter_map(|row| swap_engine::PendingDelivery::decode(&row.payload).ok())
        .filter_map(|delivery| match delivery {
            swap_engine::PendingDelivery::Prompt {
                user_id: to,
                content,
                ..
            }
            | swap_engine::PendingDelivery::ActionPrompt {
                user_id: to,
                content,
                ..
            } if to == user_id => Some(content),
            _ => None,
        })
        .filter(|content| content.contains("is due <t:"))
        .count();
    assert_eq!(
        edit_reminders, 1,
        "the claimed turn gets its 50% edit reminder"
    );
}

// D-124: a reopen with a draft plan is allowed and reports the plan it voids.
// scenario: Reopen Round 1 reports the draft plan it voids
#[test]
fn reopen_reports_the_draft_plan_it_voids() {
    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    let plan = PlanRepo::latest(fixture.db.conn(), EVENT)
        .unwrap()
        .expect("a draft plan exists");
    let outcome = reopen_seed_round(&fixture.db, EVENT, T4 + 10_000, T4).unwrap();
    assert_eq!(outcome.voided_plan, Some(plan.version));
    assert!(
        PlanRepo::latest(fixture.db.conn(), EVENT)
            .unwrap()
            .is_none(),
        "the draft plan is set aside"
    );
}

#[test]
fn strict_participation_refuses_a_low_handoff_cap() {
    let fixture = Fixture::new(5, 0);
    let mut participant = ParticipantRepo::get(fixture.db.conn(), EVENT, &user(0))
        .unwrap()
        .unwrap();
    participant.max_handoffs = 2;
    ParticipantRepo::upsert(fixture.db.conn(), &participant).unwrap();
    lock_roster(&fixture.db, EVENT, T1).unwrap();
    let error = generate_schedule(&fixture.db, EVENT, T2).unwrap_err();
    assert!(matches!(
        error,
        EngineError::InsufficientHandoffs {
            allowed: 2,
            required: 4,
            ..
        }
    ));
}

// scenario: Flexible participation honors each claim cap
#[test]
fn flexible_participation_keeps_earliest_rounds_and_reports_gaps() {
    let settings = EventSettings {
        rounds: Some(4),
        handoff_policy: Some("Flexible".to_string()),
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(5, 0, settings);
    let mut participant = ParticipantRepo::get(fixture.db.conn(), EVENT, &user(0))
        .unwrap()
        .unwrap();
    participant.max_handoffs = 2;
    ParticipantRepo::upsert(fixture.db.conn(), &participant).unwrap();
    lock_roster(&fixture.db, EVENT, T1).unwrap();
    let schedule = generate_schedule(&fixture.db, EVENT, T2).unwrap();
    assert_eq!(schedule.gaps, 2);
    let rounds: Vec<u32> = schedule
        .assignments
        .iter()
        .filter(|assignment| assignment.participant_id == user(0))
        .map(|assignment| assignment.round)
        .collect();
    assert_eq!(rounds, vec![0, 1]);
    // MSW-217: the lock refuses the empty cells. The host must confirm them.
    let block = plan_lock_check(&fixture.db, EVENT)
        .unwrap()
        .expect("the empty cells block the lock");
    assert_eq!(block.holes.len(), 2);
    assert!(matches!(
        start_event(&fixture.db, EVENT, T3),
        Err(EngineError::PlanBlocked(_))
    ));
    start_event_accepting_gaps(&fixture.db, EVENT, None, T3).unwrap();
    assert_eq!(
        EventRepo::get(fixture.db.conn(), EVENT)
            .unwrap()
            .unwrap()
            .state,
        EventState::Active
    );
}
// scenario: The host confirms the empty cells before the lock
// scenario: A claim cap below the plan is not silent

/// MSW-217: a gap names the round and the track, and the default lock refuses
/// it. The host can accept the empty cells with one explicit confirmation.
#[test]
fn a_gap_names_its_cells_and_the_host_can_accept_them() {
    let settings = EventSettings {
        rounds: Some(4),
        handoff_policy: Some("Flexible".to_string()),
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(5, 0, settings);
    let mut participant = ParticipantRepo::get(fixture.db.conn(), EVENT, &user(0))
        .unwrap()
        .unwrap();
    participant.max_handoffs = 2;
    ParticipantRepo::upsert(fixture.db.conn(), &participant).unwrap();
    lock_roster(&fixture.db, EVENT, T1).unwrap();
    let schedule = generate_schedule(&fixture.db, EVENT, T2).unwrap();
    // The planner removes cells to honour the cap instead of failing in
    // silence: the plan carries two gaps and the capped person keeps two turns.
    assert_eq!(schedule.gaps, 2);
    assert_eq!(
        schedule
            .assignments
            .iter()
            .filter(|assignment| assignment.participant_id == user(0))
            .count(),
        2,
        "the cap of two claims holds"
    );

    let block = plan_lock_check(&fixture.db, EVENT)
        .unwrap()
        .expect("the two empty cells block the lock");
    assert_eq!(block.round_no, 4);
    assert_eq!(block.holes.len(), 2);
    let rounds: Vec<u32> = block.holes.iter().map(|hole| hole.round_no).collect();
    assert_eq!(rounds, vec![4, 5]);
    let message = block.to_string();
    assert!(message.contains("2 cells are empty"), "{message}");
    assert!(message.contains("R04"), "{message}");
    assert!(message.contains("R05"), "{message}");
    assert!(
        message.contains("confirm that they stay empty"),
        "{message}"
    );
    assert_eq!(
        EventRepo::get(fixture.db.conn(), EVENT)
            .unwrap()
            .unwrap()
            .state,
        EventState::ScheduleReview
    );

    start_event_accepting_gaps(&fixture.db, EVENT, None, T3).unwrap();
    let entry = AuditRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|entry| entry.action == "Event started")
        .unwrap();
    assert!(entry.detail_json.contains("acceptedHoles"), "{entry:?}");
}

#[test]
fn a_complete_plan_locks_with_no_override() {
    let fixture = Fixture::new(5, 0);
    fixture.lock_and_schedule();
    assert_eq!(plan_lock_check(&fixture.db, EVENT).unwrap(), None);
    start_event(&fixture.db, EVENT, T3).unwrap();
}

// scenario: An away range creates a planned gap
#[test]
fn availability_blocks_strict_and_creates_a_flexible_gap() {
    let settings = EventSettings {
        rounds: Some(4),
        handoff_policy: Some("Flexible".to_string()),
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(5, 0, settings);
    add_availability(
        &fixture.db,
        EVENT,
        &user(0),
        T2 + 2 * 86_400,
        T2 + 3 * 86_400,
        Some("trip"),
        T1,
    )
    .unwrap();
    lock_roster(&fixture.db, EVENT, T1).unwrap();
    let schedule = generate_schedule(&fixture.db, EVENT, T2).unwrap();
    assert_eq!(schedule.gaps, 1);
    let rounds: Vec<u32> = schedule
        .assignments
        .iter()
        .filter(|assignment| assignment.participant_id == user(0))
        .map(|assignment| assignment.round)
        .collect();
    assert_eq!(rounds, vec![0, 1, 3]);

    let strict = Fixture::new(5, 0);
    add_availability(
        &strict.db,
        EVENT,
        &user(0),
        T2 + 2 * 86_400,
        T2 + 3 * 86_400,
        None,
        T1,
    )
    .unwrap();
    lock_roster(&strict.db, EVENT, T1).unwrap();
    assert!(matches!(
        generate_schedule(&strict.db, EVENT, T2),
        Err(EngineError::AvailabilityBlocksStrict { .. })
    ));
}

// R3 M4 (D-117): the away DM states the plan rule, and the start names the
// rounds without a turn.
// scenario: The away dates name the rounds that the person gives up
#[test]
fn the_start_names_the_rounds_that_the_away_dates_take() {
    let settings = EventSettings {
        rounds: Some(4),
        handoff_policy: Some("Flexible".to_string()),
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(5, 0, settings);
    add_availability(
        &fixture.db,
        EVENT,
        &user(0),
        T2 + 2 * 86_400,
        T2 + 3 * 86_400,
        None,
        T1,
    )
    .unwrap();
    let away = queued_dms(&fixture.db, &user(0), "marked you away");
    assert_eq!(away.len(), 1);
    assert!(
        away[0].contains("You get no turn in a round that overlaps these dates."),
        "{away:?}"
    );
    lock_roster(&fixture.db, EVENT, T1).unwrap();
    generate_schedule(&fixture.db, EVENT, T2).unwrap();
    start_event_accepting_gaps(&fixture.db, EVENT, None, T3).unwrap();
    assert_eq!(
        queued_dms(&fixture.db, &user(0), "The schedule has started."),
        vec![
            "The schedule has started. You have no turn in Round 4, so no track arrives for you in that round."
                .to_string()
        ]
    );
    assert!(queued_dms(&fixture.db, &user(1), "The schedule has started.").is_empty());
}

// D-126: after the lock the engine refuses away dates. Pause offers is
// the tool then.
// scenario: Away dates are refused after the lock
#[test]
fn away_dates_are_refused_after_the_lock() {
    let fixture = Fixture::new(4, 0);
    fixture.lock_and_schedule();
    let refused = add_availability(
        &fixture.db,
        EVENT,
        &user(0),
        T2,
        T2 + 10 * 86_400,
        None,
        T2 + 1,
    )
    .unwrap_err();
    assert!(
        matches!(
            refused,
            EngineError::WrongEventState {
                expected: "draft or signup",
                ..
            }
        ),
        "{refused:?}"
    );
    assert!(
        swap_db::AvailabilityRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .is_empty(),
        "no away range is stored"
    );
    assert!(queued_dms(&fixture.db, &user(0), "marked you away").is_empty());
}

// R3 M4: the queue reads no away dates, so the app does not take them.
// scenario: Queue mode has no away dates
#[test]
fn a_queue_event_refuses_away_dates() {
    let fixture = Fixture::with_settings(
        3,
        0,
        EventSettings {
            mode: Mode::Queue,
            ..EventSettings::default()
        },
    );
    let refused = add_availability(&fixture.db, EVENT, &user(0), T2, T3, None, T1).unwrap_err();
    assert!(matches!(refused, EngineError::AwayInQueue), "{refused:?}");
    assert!(queued_dms(&fixture.db, &user(0), "away").is_empty());
}

/// Claims and submits every offer of one opened round.
fn finish_round(fixture: &Fixture, round: &[(String, String, String)], now: i64) {
    for (index, (person, assignment, _)) in round.iter().enumerate() {
        claim(&fixture.db, &fixture.store, EVENT, assignment, person, now).unwrap();
        submit(
            &fixture.db,
            &fixture.store,
            &PassthroughPreparer,
            &SubmitRequest {
                event_id: EVENT,
                user_id: person,
                filename: "edit.it",
                bytes: &seed_bytes(100 + index as u8),
            },
            now + 1,
        )
        .unwrap();
    }
}

// R3 M1: in rounds mode a person with a gap still holds a submitted turn as
// the latest one. Once the next round gives the track to another person,
// the earlier file cannot be replaced (D-121 amendment).
// scenario: A submitted turn cannot take a newer file after the track goes on
#[test]
fn a_submitted_round_turn_refuses_a_file_after_the_track_moved() {
    let settings = EventSettings {
        rounds: Some(4),
        handoff_policy: Some("Flexible".to_string()),
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(5, 0, settings);
    add_availability(
        &fixture.db,
        EVENT,
        &user(0),
        T2 + 2 * 86_400,
        T2 + 3 * 86_400,
        None,
        T1,
    )
    .unwrap();
    lock_roster(&fixture.db, EVENT, T1).unwrap();
    generate_schedule(&fixture.db, EVENT, T2).unwrap();
    start_event_accepting_gaps(&fixture.db, EVENT, None, T3).unwrap();
    let first = fixture.open(0);
    finish_round(&fixture, &first, T5);
    let second = fixture.open_at(1, T6);
    finish_round(&fixture, &second, T7);
    let held = second
        .iter()
        .find(|offer| offer.0 == user(0))
        .map(|offer| offer.2.clone())
        .unwrap();
    let third = fixture.open_at(2, T8);
    assert!(
        third.iter().all(|offer| offer.0 != user(0)),
        "user 0 is away"
    );
    let (next, next_assignment, _) = third
        .iter()
        .find(|offer| offer.2 == held)
        .cloned()
        .expect("the round gives the track to another person");
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &next_assignment,
        &next,
        T9,
    )
    .unwrap();
    let refused = submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &user(0),
            filename: "fix.it",
            bytes: &seed_bytes(120),
        },
        T9 + 1,
    )
    .unwrap_err();
    assert!(
        matches!(refused, EngineError::TurnMovedOn(_)),
        "{refused:?}"
    );
    assert_eq!(
        TrackRepo::get(fixture.db.conn(), EVENT, &held)
            .unwrap()
            .unwrap()
            .state,
        TrackState::InCustody
    );
}

// scenario: Participation keeps the own-assignments schedule by default
// scenario: The default schedule shows only the caller's assignments
#[test]
fn participant_schedule_redacts_by_default_and_opens_on_request() {
    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();
    fixture.open(0);
    let own = participant_schedule(&fixture.db, EVENT, &user(0), T4).unwrap();
    assert!(!own.open);
    assert!(own.full.is_none());
    assert_eq!(own.own.len(), 1);

    let open_fixture = Fixture::with_settings(
        3,
        0,
        EventSettings {
            schedule_visibility: Some("Open".to_string()),
            ..EventSettings::default()
        },
    );
    open_fixture.lock_and_schedule();
    open_fixture.start();
    open_fixture.open(0);
    let open = participant_schedule(&open_fixture.db, EVENT, &user(0), T4).unwrap();
    assert!(open.open);
    let full = open.full.clone().unwrap();
    assert_eq!(full.len(), 6);
    assert!(full.iter().all(|cell| cell.round_no >= 2));
}

fn queue_fixture(settings: EventSettings) -> Fixture {
    let fixture = Fixture::with_settings(3, 0, settings);
    let mut event = EventRepo::get(fixture.db.conn(), EVENT).unwrap().unwrap();
    event.settings_json = serde_json::to_string(&EventSettings {
        mode: Mode::Queue,
        ..serde_json::from_str(&event.settings_json).unwrap()
    })
    .unwrap();
    fixture
        .db
        .conn()
        .execute(
            "UPDATE events SET settings_json = ?2 WHERE id = ?1",
            [EVENT, &event.settings_json],
        )
        .unwrap();
    fixture.lock_roster_only();
    // The start now dispatches the first wave (MSW-279). These tests send
    // their own waves, so the start finds nobody ready.
    for index in 0..3 {
        set_readiness(&fixture.db, &user(index), Readiness::Paused);
    }
    start_queue_event(&fixture.db, EVENT, T3).unwrap();
    for index in 0..3 {
        set_readiness(&fixture.db, &user(index), Readiness::Ready);
    }
    fixture
}

/// Set one participant's readiness without the open-event rule. The tests
/// below prep a queue before the start.
fn set_readiness(db: &Db, user_id: &str, readiness: Readiness) {
    let mut participant = ParticipantRepo::get(db.conn(), EVENT, user_id)
        .unwrap()
        .unwrap();
    participant.readiness = readiness;
    ParticipantRepo::upsert(db.conn(), &participant).unwrap();
}

fn late_join(
    fixture: &Fixture,
    index: usize,
    now: i64,
) -> Result<swap_engine::JoinOutcome, EngineError> {
    let user_id = user(index);
    join_with_seed(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: &user_id,
            display_name: "Late Person",
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &seed_bytes(40 + index as u8),
        },
        now,
    )
}

#[test]
fn an_active_queue_event_refuses_a_seed_when_late_seeds_are_off() {
    let fixture = queue_fixture(EventSettings {
        mode: Mode::Queue,
        ..EventSettings::default()
    });
    assert!(matches!(
        late_join(&fixture, 3, T4),
        Err(EngineError::WrongEventState { .. })
    ));
    assert!(pending_late_seeds(&fixture.db, EVENT).unwrap().is_empty());
}

// scenario: Two late seeds never share a track code
// scenario: The roster lock waits for late seed decisions
#[test]
fn late_seeds_get_distinct_codes_and_block_the_roster_lock() {
    let fixture = Fixture::new(2, 0);
    let first = late_join(&fixture, 2, T0 + 2_000_000).unwrap();
    let second = late_join(&fixture, 3, T0 + 2_000_000).unwrap();
    assert!(first.held && second.held);
    assert_ne!(first.track_code, second.track_code);
    assert_eq!(pending_late_seeds(&fixture.db, EVENT).unwrap().len(), 2);
    let refused = lock_roster(&fixture.db, EVENT, T1).unwrap_err();
    assert!(matches!(
        refused,
        EngineError::LateSeedsPending { count: 2 }
    ));
    assert!(
        refused
            .to_string()
            .contains("Accept or decline each late seed first")
    );
    assert_eq!(
        EventRepo::get(fixture.db.conn(), EVENT)
            .unwrap()
            .unwrap()
            .state,
        EventState::Signup
    );
    for seed in pending_late_seeds(&fixture.db, EVENT).unwrap() {
        accept_late_seed(&fixture.db, EVENT, &seed.id, T0 + 2_000_001).unwrap();
    }
    assert_eq!(lock_roster(&fixture.db, EVENT, T1).unwrap().active, 4);
}

#[test]
fn queue_coverage_reports_exposed_pairs_and_expired_gaps() {
    let fixture = queue_fixture(EventSettings {
        mode: Mode::Queue,
        claim_window_secs: 100,
        claim_reminder_secs: None,
        round_window_secs: 86_400,
        ..EventSettings::default()
    });
    let offers = dispatch_queue_wave(&fixture.db, EVENT, T4).unwrap();
    assert_eq!(offers.offers, 3);
    let (user_id, assignment_id, track_code) = offers
        .effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Offer {
                user_id,
                assignment_id,
                track_code,
                ..
            } => Some((user_id.clone(), assignment_id.clone(), track_code.clone())),
            _ => None,
        })
        .unwrap();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4 + 10,
    )
    .unwrap();
    tick_deadlines(&fixture.db, T4 + 101).unwrap();
    let coverage = queue_coverage(&fixture.db, EVENT).unwrap();
    assert_eq!(coverage.participants, 3);
    assert_eq!(coverage.tracks, 3);
    assert_eq!(coverage.exposed_pairs, 1);
    assert_eq!(coverage.offered_pairs, 0, "every offer expired");
    assert!(coverage.gaps.iter().any(|gap| gap.reason == "expired"));
    assert!(coverage.gaps.iter().any(|gap| gap.track_code == track_code));
    assert_eq!(
        coverage.exposed_pairs + coverage.offered_pairs + coverage.gaps.len(),
        coverage.possible_pairs,
        "the screen adds exposed, offered, and waiting; they cover every pair"
    );
}

#[test]
fn queue_coverage_counts_open_offers() {
    let fixture = queue_fixture(EventSettings {
        mode: Mode::Queue,
        ..EventSettings::default()
    });
    let offers = dispatch_queue_wave(&fixture.db, EVENT, T4).unwrap();
    assert!(offers.offers > 0);
    let coverage = queue_coverage(&fixture.db, EVENT).unwrap();
    assert_eq!(
        coverage.offered_pairs, offers.offers,
        "an open offer is an offered pair"
    );
    assert_eq!(
        coverage.exposed_pairs + coverage.offered_pairs + coverage.gaps.len(),
        coverage.possible_pairs
    );
}

// scenario: The event facts name both wave times
#[test]
fn queue_release_fact_shows_both_wave_times_from_one_setting() {
    let settings = EventSettings {
        mode: Mode::Queue,
        queue_release_time: Some("18:00".to_string()),
        ..EventSettings::default()
    };
    assert_eq!(
        queue_release_wall_times(&settings),
        ("18:00".to_string(), "20:00".to_string())
    );
    let late = EventSettings {
        mode: Mode::Queue,
        queue_release_time: Some("23:30".to_string()),
        ..EventSettings::default()
    };
    assert_eq!(
        queue_release_wall_times(&late),
        ("23:30".to_string(), "01:30".to_string()),
        "the second wave wraps past midnight"
    );
}

#[test]
fn an_queue_wave_does_not_abort_on_a_pre_existing_seen_pair() {
    let fixture = queue_fixture(EventSettings {
        mode: Mode::Queue,
        ..EventSettings::default()
    });
    let tracks = TrackRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let track = tracks
        .iter()
        .find(|track| track.owner_id != user(0))
        .unwrap()
        .code
        .clone();
    SeenRepo::record(
        fixture.db.conn(),
        EVENT,
        &track,
        &user(0),
        "upgrade-probe",
        "claim",
        T3,
    )
    .unwrap();
    let wave = dispatch_queue_wave(&fixture.db, EVENT, T4).unwrap();
    assert!(wave.offers > 0, "the wave still offers other pairs");
    assert!(
        AssignmentRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .iter()
            .all(
                |assignment| assignment.participant_id != user(0) || assignment.track_code != track
            )
    );
}

#[test]
fn queue_release_waves_are_daily_and_deduplicated() {
    let fixture = queue_fixture(EventSettings {
        mode: Mode::Queue,
        queue_release_time: Some("00:00".to_string()),
        ..EventSettings::default()
    });
    let day = 40 * 86_400;
    let first = dispatch_queue_release(&fixture.db, EVENT, day).unwrap();
    assert_eq!(first.offers, 3);
    let again = dispatch_queue_release(&fixture.db, EVENT, day + 60).unwrap();
    assert_eq!(again.offers, 0);
    let next = next_queue_release(&fixture.db, EVENT, day + 60).unwrap();
    assert_eq!(next.next_wave, 2);
    assert_eq!(next.next_at, day + 7_200);
}

#[test]
fn a_paused_participant_gets_no_offer_until_ready() {
    let fixture = queue_fixture(EventSettings {
        mode: Mode::Queue,
        ..EventSettings::default()
    });
    set_participant_ready(&fixture.db, EVENT, &user(0), false, T4).unwrap();
    let offered = dispatch_queue_wave(&fixture.db, EVENT, T4).unwrap();
    assert!(
        offered.effects.iter().all(|effect| {
            !matches!(effect, Effect::Offer { user_id, .. } if user_id == &user(0))
        })
    );
    set_participant_ready(&fixture.db, EVENT, &user(0), true, T4 + 10).unwrap();
    let again = dispatch_queue_wave(&fixture.db, EVENT, T4 + 10).unwrap();
    assert!(
        again.effects.iter().any(|effect| {
            matches!(effect, Effect::Offer { user_id, .. } if user_id == &user(0))
        })
    );
}

#[test]
fn a_fill_in_covers_a_stranded_track_and_keeps_the_invariants() {
    let fixture = Fixture::new(4, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (first_user, _, track_code) = offers[0].clone();
    skip(&fixture.db, EVENT, &first_user, T4).unwrap();
    ParticipantRepo::upsert(
        fixture.db.conn(),
        &swap_db::ParticipantRecord {
            event_id: EVENT.to_string(),
            user_id: "user-fill".to_string(),
            display_name: "Fill In".to_string(),
            role: swap_core::Role::FillIn,
            membership: Membership::Active,
            readiness: Readiness::Ready,
            timezone: "Europe/Stockholm".to_string(),
            max_handoffs: 20,
            created_at: T4,
            updated_at: T4,
        },
    )
    .unwrap();
    let candidates = fill_in_candidates(&fixture.db, EVENT, &track_code, 2, T4).unwrap();
    assert!(candidates.iter().any(|c| c.participant_id == "user-fill"));
    let candidate = candidates
        .iter()
        .find(|candidate| candidate.participant_id == "user-fill")
        .unwrap();
    let outcome = assign_fill_in(
        &fixture.db,
        EVENT,
        &track_code,
        2,
        &candidate.participant_id,
        None,
        T4 + 10,
    )
    .unwrap();
    let assignment = AssignmentRepo::get(fixture.db.conn(), &outcome.assignment_id)
        .unwrap()
        .unwrap_or_else(|| panic!("missing assignment {:?}", outcome));
    assert_eq!(assignment.status, AssignmentStatus::Offered);
    assert_eq!(assignment.track_code, track_code);
    assert_ne!(assignment.participant_id, first_user);
    assert!(
        !SeenRepo::has(
            fixture.db.conn(),
            EVENT,
            &track_code,
            &assignment.participant_id
        )
        .unwrap()
    );
    assert!(matches!(
        assign_fill_in(
            &fixture.db,
            EVENT,
            &track_code,
            2,
            &candidate.participant_id,
            None,
            T4 + 11
        ),
        Err(EngineError::FillInNotEligible(_))
    ));
}
// scenario: The reveal ZIP names the file and says where it saved it
// scenario: An untitled track reads as the owner's track on the cover
// scenario: The classic album credits keep the real round numbers

#[test]
fn the_reveal_zip_carries_the_tracks_and_credits() {
    let fixture = Fixture::new(2, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let round = fixture.open(0);
    for (index, (user_id, assignment_id, _)) in round.iter().enumerate() {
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
    reveal(&fixture.db, EVENT, T7).unwrap();
    let bytes = reveal_zip(&fixture.db, &fixture.store, EVENT).unwrap();
    assert!(!bytes.is_empty());
    assert!(bytes.windows(12).any(|window| window == b"credits.json"));
    // REQ-REVEAL-004: the ZIP opens with a cover made from the title and the
    // credits (MSW-282).
    let cover = zip_entry(&bytes, "cover.svg").expect("the ZIP carries a cover");
    let cover = String::from_utf8(cover).unwrap();
    assert!(cover.starts_with("<svg"), "{cover}");
    assert!(cover.contains("Test Swap"), "{cover}");
    assert!(cover.contains("User 0"), "{cover}");
    assert!(cover.contains("Seed: User 0"), "{cover}");
    // D-113/D-125: an untitled track reads as "<owner>'s track" on the cover,
    // never as its internal code.
    let package = reveal_package(&fixture.db, EVENT).unwrap();
    assert!(
        cover.contains("track</text>"),
        "the cover names the owner's track: {cover}"
    );
    for track in &package.album {
        assert!(
            !cover.contains(&track.track_code),
            "the cover must not show the track code {}: {cover}",
            track.track_code
        );
    }
    // D-116: the classic credits name the same round as the reveal post.
    let credits: serde_json::Value =
        serde_json::from_slice(&zip_entry(&bytes, "credits.json").unwrap()).unwrap();
    let first = credits
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|track| track["credits"].as_array().unwrap())
        .map(|credit| credit["round"].as_u64().unwrap())
        .min()
        .unwrap();
    assert_eq!(first, 2, "the first exchange round is Round 2: {credits}");
}

#[test]
fn the_reveal_dismisses_a_414_day_old_fill_in_card() {
    let fixture = Fixture::new(2, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let round = fixture.open(0);
    for (index, (user_id, assignment_id, _)) in round.iter().enumerate() {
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
    HostDecisionRepo::insert(
        fixture.db.conn(),
        &swap_db::HostDecisionRecord {
            id: "d-stale-fill-in".to_string(),
            event_id: EVENT.to_string(),
            assignment_id: None,
            kind: "fill_in".to_string(),
            status: "open".to_string(),
            requested_hours: None,
            created_at: T6 - 414 * 86_400,
            decided_at: None,
            reason: None,
        },
    )
    .unwrap();
    reveal(&fixture.db, EVENT, T7).unwrap();
    assert!(
        HostDecisionRepo::list_open(fixture.db.conn(), EVENT)
            .unwrap()
            .is_empty(),
        "the reveal closes a card from an earlier phase"
    );
    let audit = AuditRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    assert!(
        audit.iter().any(|entry| {
            entry.action == "Earlier-phase card closed"
                && entry.detail_json.contains("earlier phase")
        }),
        "the audit log explains the hidden card"
    );
}

#[test]
fn the_queue_reveal_zip_uses_wave_language() {
    let settings = EventSettings {
        mode: Mode::Queue,
        queue_claims_per_participant: Some(2),
        ..EventSettings::default()
    };
    let fixture = queue_fixture(settings);
    let wave = dispatch_queue_wave(&fixture.db, EVENT, T4).unwrap();
    assert_eq!(wave.offers, 3);
    for effect in &wave.effects {
        if let Effect::Offer {
            user_id,
            assignment_id,
            ..
        } = effect
        {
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
                    bytes: &seed_bytes(140),
                },
                T6,
            )
            .unwrap();
        }
    }
    // D-124: the host stops the queue before the reveal.
    stop_queue_event(&fixture.db, EVENT, T7).unwrap();
    reveal(&fixture.db, EVENT, T7).unwrap();
    let bytes = reveal_zip(&fixture.db, &fixture.store, EVENT).unwrap();
    let credits = String::from_utf8(zip_entry(&bytes, "credits.json").unwrap()).unwrap();
    assert!(!credits.to_lowercase().contains("round"), "{credits}");
    assert!(credits.contains("\"wave\": 1"), "{credits}");
}

/// Read one file from the reveal ZIP.
fn zip_entry(bytes: &[u8], name: &str) -> Option<Vec<u8>> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut file = archive.by_name(name).ok()?;
    let mut body = Vec::new();
    std::io::Read::read_to_end(&mut file, &mut body).unwrap();
    Some(body)
}

// scenario: A swap command gets one ephemeral answer before the DM
// scenario: A Claim, Skip, or extension button gets one ephemeral answer before the DM
#[tokio::test]
async fn every_participant_interaction_gets_one_private_answer() {
    use std::sync::{Arc, Mutex};

    use swap_discord::{
        Action, CustomId, DiscordUserId, FakeAttachmentFetcher, InboundEvent, InteractionRef,
        SlashCommand,
    };
    use swap_engine::{FixedClock, InboundService};

    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    open_test_event(&db, &store, EventSettings::default());
    for index in 0..3 {
        join(&db, &store, index);
    }
    lock_roster(&db, EVENT, T1).unwrap();
    generate_schedule(&db, EVENT, T2).unwrap();
    start_event(&db, EVENT, T3).unwrap();
    let offers = open_round(&db, EVENT, 0, T4).unwrap();
    let user_id = match &offers.effects[0] {
        Effect::Offer { user_id, .. } => user_id.clone(),
        other => panic!("expected an offer, got {other:?}"),
    };
    let discord = Arc::new(swap_discord::FakeDiscord::new());
    let service = InboundService::new(
        Arc::new(Mutex::new(db)),
        store,
        Arc::new(PassthroughPreparer),
        discord.clone(),
        Arc::new(FakeAttachmentFetcher::new()),
        Arc::new(FixedClock(T5)),
    );

    let commands = [
        SlashCommand::Status,
        SlashCommand::Help,
        SlashCommand::StepIn,
        SlashCommand::Title,
        SlashCommand::Pause,
        SlashCommand::Resume,
        SlashCommand::Extend,
        SlashCommand::Skip,
        SlashCommand::Claim,
    ];
    for (index, command) in commands.into_iter().enumerate() {
        let before = discord.ephemeral_replies().len();
        let _ = service
            .process(InboundEvent::SlashCommand {
                interaction: InteractionRef::new(format!("cmd-{index}"), "token"),
                user_id: DiscordUserId::new(user_id.clone()),
                guild_id: None,
                author_name: None,
                command,
                options: Default::default(),
            })
            .await;
        assert_eq!(
            discord.ephemeral_replies().len(),
            before + 1,
            "/swap {command:?} must answer the interaction once"
        );
    }
    for (index, action) in [Action::Claim, Action::Skip].into_iter().enumerate() {
        let before_edits = discord.updates().len();
        let before_ephemeral = discord.ephemeral_replies().len();
        let _ = service
            .process(InboundEvent::Button {
                interaction: InteractionRef::new(format!("btn-{index}"), "token"),
                user_id: DiscordUserId::new(user_id.clone()),
                guild_id: None,
                custom_id: CustomId::new(EVENT, action, None).unwrap(),
            })
            .await;
        // A button in a DM edits the message that carries it; a fallback
        // ephemeral is allowed when the message is too old to edit.
        assert!(
            discord.updates().len() == before_edits + 1
                || discord.ephemeral_replies().len() == before_ephemeral + 1,
            "the {action:?} button must answer the interaction once"
        );
    }
    // An extension button edits the reminder that carries it instead of
    // adding another ephemeral message.
    let before = discord.updates().len();
    let _ = service
        .process(InboundEvent::Button {
            interaction: InteractionRef::new("btn-extend", "token"),
            user_id: DiscordUserId::new(user_id.clone()),
            guild_id: None,
            custom_id: CustomId::new(EVENT, Action::Extend, None).unwrap(),
        })
        .await;
    assert_eq!(
        discord.updates().len(),
        before + 1,
        "the extension button must edit the reminder in place"
    );
}

/// MSW-107: the independent plan checker runs before the lock. A plan with an
/// incomplete strict round is refused with its round, and the planner view
/// reads the same block.
// scenario: The plan check refuses a lock with an invalid round
#[test]
fn the_plan_check_refuses_a_lock_with_an_incomplete_round() {
    let fixture = Fixture::new(3, 0);
    let plan = fixture.lock_and_schedule();
    assert_eq!(plan_lock_check(&fixture.db, EVENT).unwrap(), None);
    let removed = plan.iter().find(|row| row.round == 1).unwrap();
    fixture
        .db
        .conn()
        .execute(
            &format!(
                "DELETE FROM plan_assignments WHERE event_id = '{EVENT}' AND round = 1 AND track_code = '{}'",
                removed.track_code
            ),
            [],
        )
        .unwrap();
    let block = plan_lock_check(&fixture.db, EVENT)
        .unwrap()
        .expect("blocked");
    assert_eq!(block.round_no, 3);
    match start_event(&fixture.db, EVENT, T3) {
        Err(EngineError::PlanBlocked(refused)) => {
            assert_eq!(refused, block);
            let message = refused.to_string();
            assert!(message.starts_with("R03 cannot be locked"), "{message}");
            assert!(message.contains("1 cell is empty"), "{message}");
            assert!(
                message.contains("confirm that they stay empty"),
                "{message}"
            );
        }
        other => panic!("expected a plan block, got {other:?}"),
    }
    assert_eq!(
        EventRepo::get(fixture.db.conn(), EVENT)
            .unwrap()
            .unwrap()
            .state,
        EventState::ScheduleReview
    );
}

fn overdue_fixture() -> (Fixture, String, String) {
    let settings = EventSettings {
        round_window_secs: 100,
        final_round_window_secs: Some(100),
        extension_policy: swap_engine::ExtensionPolicy::AutoFirstSixHours,
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(3, 0, settings);
    fixture.lock_and_schedule();
    fixture.start();
    let (user_id, assignment_id, track_code) = fixture.open(0)[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();
    (fixture, user_id, track_code)
}

/// A claimed classic turn with a short edit window and the given auto-skip.
fn claimed_with_grace(grace: Option<u32>) -> (Fixture, String, String, i64) {
    let settings = EventSettings {
        round_window_secs: 100,
        final_round_window_secs: Some(100),
        auto_skip_grace_hours: grace,
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(3, 0, settings);
    fixture.lock_and_schedule();
    fixture.start();
    let (user_id, assignment_id, _) = fixture.open(0)[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();
    let due = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    (fixture, user_id, assignment_id, due)
}

// scenario: By default a missed turn waits for the host
#[test]
fn without_a_grace_a_missed_turn_is_never_skipped() {
    let (fixture, _, assignment_id, due) = claimed_with_grace(None);
    tick_deadlines(&fixture.db, due + 30 * 86_400).unwrap();
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &assignment_id)
            .unwrap()
            .unwrap()
            .status,
        AssignmentStatus::Overdue
    );
}

// scenario: The host can choose to skip a missed turn after a grace period
#[test]
fn a_missed_turn_is_skipped_after_the_host_grace() {
    let (fixture, user_id, assignment_id, due) = claimed_with_grace(Some(2));
    tick_deadlines(&fixture.db, due + 1).unwrap();
    let turn = |id: &str| AssignmentRepo::get(fixture.db.conn(), id).unwrap().unwrap();
    assert_eq!(turn(&assignment_id).status, AssignmentStatus::Overdue);
    tick_deadlines(&fixture.db, due + 2 * 3_600 - 1).unwrap();
    assert_eq!(turn(&assignment_id).status, AssignmentStatus::Overdue);

    tick_deadlines(&fixture.db, due + 2 * 3_600).unwrap();
    let skipped = turn(&assignment_id);
    assert_eq!(skipped.status, AssignmentStatus::SkippedAfterClaim);
    // It counts as seen, like a skip after a claim.
    assert!(SeenRepo::has(fixture.db.conn(), EVENT, &skipped.track_code, &user_id).unwrap());
    assert_eq!(
        TrackRepo::get(fixture.db.conn(), EVENT, &skipped.track_code)
            .unwrap()
            .unwrap()
            .state,
        TrackState::AwaitingHandoff
    );
    let payloads: Vec<String> = DeliveryRepo::pending(fixture.db.conn(), 200)
        .unwrap()
        .into_iter()
        .map(|row| String::from_utf8_lossy(&row.payload).into_owned())
        .collect();
    assert_eq!(
        payloads
            .iter()
            .filter(|payload| payload.contains("as your auto-skip setting says"))
            .count(),
        1,
        "the host gets one notice"
    );
    assert_eq!(
        payloads
            .iter()
            .filter(|payload| payload.contains("so the bot skipped it"))
            .count(),
        1,
        "the person gets one DM"
    );
    assert!(
        AuditRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .iter()
            .any(|entry| entry.action == "Missed turn auto-skipped")
    );
    // A later tick does nothing more.
    tick_deadlines(&fixture.db, due + 3 * 3_600).unwrap();
    assert_eq!(
        turn(&assignment_id).status,
        AssignmentStatus::SkippedAfterClaim
    );
}

// scenario: The deadline prompt offers a way to finish the turn
#[tokio::test]
async fn the_deadline_prompt_offers_the_file_and_extension_buttons() {
    let (fixture, user_id, track_code) = overdue_fixture();
    let now = T4 + 1_000;
    assert!(tick_deadlines(&fixture.db, now).unwrap().overdue >= 1);
    let discord = swap_discord::FakeDiscord::new();
    dispatch_pending(&fixture.db, &fixture.store, &discord, now, 100)
        .await
        .unwrap();
    let prompt = discord
        .sent_dms()
        .into_iter()
        .find(|dm| dm.user_id.0 == user_id && dm.message.content.contains("has passed"))
        .expect("the bot sends the deadline prompt");
    assert!(!prompt.message.content.contains(&track_code));
    assert!(prompt.message.content.contains("your Round 2 track"));
    assert!(prompt.message.content.contains("Send your file here"));
    assert!(
        !prompt.message.content.contains("/swap"),
        "D-086: buttons, not a slash command"
    );
    let labels: Vec<&str> = prompt
        .message
        .buttons
        .iter()
        .map(|button| button.label.as_str())
        .collect();
    assert_eq!(labels, ["Extend", "Leave event"]);
    // Extend carries the turn and its current deadline, so a late press is
    // answered instead of extending a newer deadline.
    let token = swap_discord::CustomId::parse(&prompt.message.buttons[0].custom_id)
        .unwrap()
        .token()
        .unwrap()
        .to_string();
    let (assignment_id, due_at) = swap_engine::preferences::parse_extend_ask_token(&token).unwrap();
    let assignment = AssignmentRepo::latest_for_participant(fixture.db.conn(), EVENT, &user_id)
        .unwrap()
        .unwrap();
    assert_eq!(assignment_id, assignment.id);
    assert_eq!(Some(due_at), assignment.due_at);
}

// scenario: An extension message says to send the edited file
#[tokio::test]
async fn an_extension_message_says_to_send_the_edited_file() {
    use swap_engine::{ExtensionStatus, request_extension};

    let (fixture, user_id, track_code) = overdue_fixture();
    let outcome = request_extension(&fixture.db, EVENT, &user_id, 6, T4 + 10, true).unwrap();
    assert_eq!(outcome.status, ExtensionStatus::Approved);
    let due = outcome.due_at.unwrap();
    let discord = swap_discord::FakeDiscord::new();
    dispatch_pending(&fixture.db, &fixture.store, &discord, T4 + 10, 100)
        .await
        .unwrap();
    let message = discord
        .sent_dms()
        .into_iter()
        .find(|dm| dm.user_id.0 == user_id && dm.message.content.contains("more hours"))
        .expect("the bot sends the new deadline");
    assert!(!message.message.content.contains(&track_code));
    assert!(message.message.content.contains("your Round 2 track"));
    assert!(message.message.content.contains(&format!("<t:{due}:f>")));
    assert!(
        message
            .message
            .content
            .contains("Send the edited file here before then.")
    );
}

/// The verification file (feat/ports-75) must not reach a channel before the
/// reveal. This branch has no verification file yet; the guard checks that
/// no queued message posts any file to a channel while the event is active.
// TODO(feat/ports-75): map "The verification file stays private until the
// reveal" here when the verification file exists, and remove its @pending.
#[tokio::test]
async fn no_file_reaches_a_channel_before_the_reveal() {
    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    start_event_with_channel(&fixture.db, EVENT, Some("chan-announce"), T3).unwrap();
    let offers = fixture.open(0);
    let (user_id, assignment_id, _) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T5,
    )
    .unwrap();
    let discord = swap_discord::FakeDiscord::new();
    dispatch_pending(&fixture.db, &fixture.store, &discord, T6, 1_000)
        .await
        .unwrap();
    assert_eq!(
        DeliveryRepo::count_pending(fixture.db.conn()).unwrap(),
        0,
        "every queued message is sent"
    );
    assert!(
        !discord
            .channel_messages()
            .iter()
            .any(|message| message.message.content.contains("Proof code")),
        "D-117: the start post has no proof code"
    );
    assert!(discord.channel_files().is_empty(), "no file in any channel");
}

// The host adds a file for a participant who cannot send it (MSW-201).
// Proposed scenario (MSW-201, not mapped until the Gherkin is approved):
// A request that arrived after the deadline belongs to the turn. Marking the
// turn missed closes it, so its buttons cannot fail on the next press.
#[test]
fn marking_a_turn_missed_closes_its_extension_request() {
    use swap_engine::{decide_deadline, request_extension};

    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (user_id, assignment_id, _) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();
    let due = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    tick_deadlines(&fixture.db, due + 1).unwrap();
    let extension = request_extension(&fixture.db, EVENT, &user_id, 6, due + 10, true)
        .expect("an overdue turn can still ask for more time");
    assert!(
        swap_db::HostDecisionRepo::open_for_assignment(
            fixture.db.conn(),
            &assignment_id,
            "extension",
        )
        .unwrap()
        .is_some()
    );
    decide_deadline(
        &fixture.db,
        &assignment_id,
        "missed",
        0,
        "Host decision",
        due + 20,
    )
    .unwrap();
    assert!(
        swap_db::HostDecisionRepo::open_for_assignment(
            fixture.db.conn(),
            &assignment_id,
            "extension",
        )
        .unwrap()
        .is_none(),
        "the extension request closes with the turn"
    );
    let _ = extension;
}

// The host adds a file for a participant after the deadline
#[test]
fn the_host_adds_a_file_after_the_deadline_and_the_round_can_continue() {
    use swap_engine::{DeadlineReport, submit_for_participant, tick_deadlines};

    let settings = EventSettings {
        round_window_secs: 100,
        final_round_window_secs: Some(100),
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(3, 0, settings);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open_at(0, T4);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();
    let due_at = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    assert_eq!(due_at, T4 + 100);

    let report: DeadlineReport = tick_deadlines(&fixture.db, T4 + 200).unwrap();
    assert_eq!(report.overdue, 1);
    assert!(
        HostDecisionRepo::open_for_assignment(fixture.db.conn(), &assignment_id, "overdue")
            .unwrap()
            .is_some()
    );

    let bytes = seed_bytes(101);
    let outcome = submit_for_participant(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &user_id,
            filename: "late-edit.it",
            bytes: &bytes,
        },
        due_at + 700,
    )
    .unwrap();
    assert_eq!(outcome.version, 2);

    let assignment = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(assignment.status, AssignmentStatus::Submitted);
    assert_eq!(assignment.due_at, Some(due_at), "the deadline stays");
    assert_eq!(assignment.submitted_at, Some(due_at + 700), "the real time");
    assert!(assignment.late_by_host, "the turn is marked late by host");
    assert!(
        HostDecisionRepo::open_for_assignment(fixture.db.conn(), &assignment_id, "overdue")
            .unwrap()
            .is_none(),
        "the overdue decision is closed"
    );
    assert!(SeenRepo::has(fixture.db.conn(), EVENT, &track_code, &user_id).unwrap());
    assert_eq!(
        TrackRepo::get(fixture.db.conn(), EVENT, &track_code)
            .unwrap()
            .unwrap()
            .state,
        TrackState::Submitted
    );

    let dm = outcome
        .effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Dm { content, .. } => Some(content.clone()),
            _ => None,
        })
        .expect("the participant gets one DM");
    assert_eq!(
        dm,
        // R4 participant S3: the deadline passed, so the DM promises no
        // newer-file window; the file counts.
        "The host added a file for your Round 2 track on your behalf. The deadline has passed, so this file counts."
    );
    assert!(!dm.contains("newer file"), "{dm}");
    assert!(!dm.contains("Got your edit"), "not the participant receipt");
    assert!(!dm.contains(&user_id), "no user id in the copy");

    let files = FileRepo::list_for_track(fixture.db.conn(), EVENT, &track_code).unwrap();
    assert_eq!(files.last().unwrap().source, "host");

    let audit = AuditRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let entry = audit
        .iter()
        .find(|entry| entry.action == "File added by host")
        .expect("the audit records the host add");
    assert_eq!(entry.at, T4 + 800, "the audit uses the real time");
    assert_eq!(entry.actor, "Host");
    let subject = entry.subject.clone().unwrap_or_default();
    let name = ParticipantRepo::get(fixture.db.conn(), EVENT, &user_id)
        .unwrap()
        .unwrap()
        .display_name;
    assert!(subject.contains(&name), "{subject}");
    assert!(subject.contains("'s track"), "{subject}");
    assert!(!entry.detail_json.contains("late-edit.it"), "no path");
    assert!(!entry.detail_json.contains("/"), "no path");
}

// Proposed scenario (MSW-201, not mapped until the Gherkin is approved):
// The host cannot add a file when the person has no turn
#[test]
fn the_host_cannot_add_a_file_without_an_active_turn() {
    use swap_engine::submit_for_participant;

    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open_at(0, T4);
    let (claimed_user, _, _) = offers[0].clone();
    let (offered_user, _, _) = offers[1].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &offers[0].1,
        &claimed_user,
        T4,
    )
    .unwrap();

    let bytes = seed_bytes(102);
    // An offer that is not claimed is not a turn.
    let refused = submit_for_participant(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &offered_user,
            filename: "edit.it",
            bytes: &bytes,
        },
        T4 + 10,
    )
    .unwrap_err();
    assert!(matches!(refused, EngineError::NoActiveAssignment));
}
// scenario: A second add of the same file is refused

// Proposed scenario (MSW-201, not mapped until the Gherkin is approved):
// A second add of the same file is refused
#[test]
fn a_duplicate_host_add_is_refused() {
    use swap_engine::submit_for_participant;

    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open_at(0, T4);
    let (user_id, assignment_id, _) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();
    let bytes = seed_bytes(103);
    let request = SubmitRequest {
        event_id: EVENT,
        user_id: &user_id,
        filename: "edit.it",
        bytes: &bytes,
    };
    submit_for_participant(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &request,
        T6,
    )
    .unwrap();
    let again = submit_for_participant(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &request,
        T6 + 1,
    )
    .unwrap_err();
    assert!(matches!(again, EngineError::DuplicateFile));
    assert_eq!(
        again.to_string(),
        "That file is already the current version."
    );
}
// scenario: The host adds a file for a participant

// Proposed scenario (MSW-201, not mapped until the Gherkin is approved):
// A host add goes through the same intake as a participant upload
#[test]
fn a_host_add_is_scrubbed_and_uses_the_participant_intake() {
    use swap_engine::submit_for_participant;

    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open_at(0, T4);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();
    let bytes = seed_bytes(104);
    let outcome = submit_for_participant(
        &fixture.db,
        &fixture.store,
        &ScrubbingPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &user_id,
            filename: "edit.it",
            bytes: &bytes,
        },
        T6,
    )
    .unwrap();
    assert_ne!(outcome.sha256, outcome.original_sha256);
    let files = FileRepo::list_for_track(fixture.db.conn(), EVENT, &track_code).unwrap();
    let file = files.last().unwrap();
    assert_eq!(file.holder_id, user_id);
    assert_eq!(file.scrub_summary_json, "{\"song_name\":true}");
    assert!(file.audio_verified);

    let bad = submit_for_participant(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &user_id,
            filename: "malware.exe",
            bytes: b"MZ",
        },
        T6 + 1,
    )
    .unwrap_err();
    assert!(matches!(
        bad,
        EngineError::File(FileError::UnsupportedExtension(_))
    ));
}

// The host add DM must not name the host, a file, a path, or a person id.
// scenario: A host add after the deadline promises no newer file
#[test]
fn the_host_add_copy_has_no_second_sentence_without_a_deadline() {
    let due = 1_764_412_800;
    // Before the deadline a newer file is still taken while the track waits.
    assert_eq!(
        swap_engine::delivery::host_added_file(
            swap_engine::copy::TurnName::Round(3),
            Some(due),
            due - 60,
            false
        ),
        "The host added a file for your Round 3 track on your behalf. You can send a newer file before <t:1764412800:f> if the track has not gone on to the next person."
    );
    // R4 participant S3: after the deadline no window is promised.
    assert_eq!(
        swap_engine::delivery::host_added_file(
            swap_engine::copy::TurnName::Round(3),
            Some(due),
            due,
            false
        ),
        "The host added a file for your Round 3 track on your behalf. The deadline has passed, so this file counts."
    );
    // R12: a paused host add names the fixed deadline and its condition.
    assert_eq!(
        swap_engine::delivery::host_added_file(
            swap_engine::copy::TurnName::Round(3),
            Some(due),
            due - 60,
            true
        ),
        "The host added a file for your Round 3 track on your behalf. The edit deadline is fixed at <t:1764412800:f>. You can send a newer file before then while the track waits."
    );
    assert_eq!(
        swap_engine::delivery::host_added_file(
            swap_engine::copy::TurnName::Round(3),
            None,
            due,
            false
        ),
        "The host added a file for your Round 3 track on your behalf."
    );
}

// A host add after an on-time submission is a correction, not a late turn.
#[test]
fn a_host_correction_after_an_on_time_submission_is_not_marked_late() {
    use swap_engine::submit_for_participant;

    let settings = EventSettings {
        round_window_secs: 100,
        final_round_window_secs: Some(100),
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(3, 0, settings);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open_at(0, T4);
    let (user_id, assignment_id, _) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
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
            bytes: &seed_bytes(105),
        },
        T4 + 50,
    )
    .unwrap();
    submit_for_participant(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &user_id,
            filename: "fixed.it",
            bytes: &seed_bytes(106),
        },
        T4 + 150,
    )
    .unwrap();
    let assignment = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap();
    assert!(!assignment.late_by_host);
    assert_eq!(assignment.submitted_at, Some(T4 + 150), "the real time");
}

// scenario: The host extends a deadline that passed days ago
#[test]
fn an_extension_after_a_long_silence_moves_only_the_turn_from_now() {
    use swap_engine::{decide_deadline, open_decisions};

    let settings = EventSettings {
        round_window_secs: 100,
        final_round_window_secs: Some(100),
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(3, 0, settings);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    for (index, (other_user, other_id, _)) in offers[1..].iter().enumerate() {
        claim(&fixture.db, &fixture.store, EVENT, other_id, other_user, T4).unwrap();
        let bytes = seed_bytes(170 + index as u8);
        submit(
            &fixture.db,
            &fixture.store,
            &PassthroughPreparer,
            &SubmitRequest {
                event_id: EVENT,
                user_id: other_user,
                filename: "edit.it",
                bytes: &bytes,
            },
            T4 + 1,
        )
        .unwrap();
    }
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();
    let due = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    tick_deadlines(&fixture.db, due).unwrap();
    assert_eq!(open_decisions(&fixture.db, EVENT).unwrap().len(), 1);

    // The host comes back six days later. An extension must give six hours
    // from now, not six hours after the old deadline.
    let round_before = RoundRepo::get(fixture.db.conn(), EVENT, 2)
        .unwrap()
        .unwrap()
        .deadline_at;
    let now = due + 6 * 86_400;
    let extended = decide_deadline(
        &fixture.db,
        &assignment_id,
        "extend",
        6,
        "Six hours from now.",
        now,
    )
    .unwrap();
    let new_due = extended.due_at.expect("the extension moves the deadline");
    assert!(
        new_due >= now + 6 * 3_600,
        "the extension must start from now, got {new_due} at {now}"
    );
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &assignment_id)
            .unwrap()
            .unwrap()
            .due_at,
        Some(new_due)
    );
    let round = RoundRepo::get(fixture.db.conn(), EVENT, 2)
        .unwrap()
        .unwrap();
    assert_eq!(
        round.deadline_at, round_before,
        "a per-turn extension never rewrites the round row"
    );
    assert!(open_decisions(&fixture.db, EVENT).unwrap().is_empty());
    let _ = track_code;
}

/// One claimed turn that passed its deadline, with its host decision open.
fn overdue_turn() -> (Fixture, String, i64) {
    let settings = EventSettings {
        round_window_secs: 100,
        final_round_window_secs: Some(100),
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(3, 0, settings);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (user_id, assignment_id, _) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();
    let due = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    tick_deadlines(&fixture.db, due).unwrap();
    (fixture, assignment_id, due)
}

// scenario: A length from the menu moves the deadline by that length
#[test]
fn the_host_extends_by_any_whole_length_from_the_menu() {
    use swap_engine::decide_deadline;

    for hours in [1, 3, 24, 168] {
        let (fixture, assignment_id, due) = overdue_turn();
        let now = due + 60;
        let extended =
            decide_deadline(&fixture.db, &assignment_id, "extend", hours, "Host", now).unwrap();
        assert_eq!(
            extended.due_at,
            Some(now + hours * 3_600),
            "{hours} hours from now"
        );
        // The DM states the length in the singular for one hour.
        let unit = if hours == 1 { "hour" } else { "hours" };
        let told = format!("The host gave you {hours} more {unit} for your Round");
        assert!(
            DeliveryRepo::pending(fixture.db.conn(), 1_000)
                .unwrap()
                .iter()
                .any(|row| String::from_utf8_lossy(&row.payload).contains(&told)),
            "no DM says: {told}"
        );
    }
}

// scenario: The host cannot extend by less than 1 hour or by more than 7 days
#[test]
fn the_host_extension_refuses_a_length_outside_one_hour_to_seven_days() {
    use swap_engine::decide_deadline;

    for hours in [-6, 0, 169, 10_000] {
        let (fixture, assignment_id, due) = overdue_turn();
        assert!(
            matches!(
                decide_deadline(
                    &fixture.db,
                    &assignment_id,
                    "extend",
                    hours,
                    "Host",
                    due + 60
                ),
                Err(EngineError::InvalidExtensionHours)
            ),
            "{hours} hours must be refused"
        );
        let after = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
            .unwrap()
            .unwrap()
            .due_at;
        assert_eq!(after, Some(due), "a refused length moves nothing");
    }
}

/// Claim and submit every offered track in one round, with distinct bytes.
fn edit_every_offer(fixture: &Fixture, offers: &[(String, String, String)], at: i64) -> Vec<u8> {
    let mut target_edit = Vec::new();
    for (index, (user_id, assignment_id, track_code)) in offers.iter().enumerate() {
        claim(
            &fixture.db,
            &fixture.store,
            EVENT,
            assignment_id,
            user_id,
            at,
        )
        .unwrap();
        let bytes = seed_bytes(120 + index as u8);
        if index == 0 {
            target_edit = bytes.clone();
        }
        submit(
            &fixture.db,
            &fixture.store,
            &PassthroughPreparer,
            &SubmitRequest {
                event_id: EVENT,
                user_id,
                filename: &format!("{track_code}.it"),
                bytes: &bytes,
            },
            at + 1,
        )
        .unwrap();
    }
    target_edit
}

// A rewind appends the chosen basis, keeps the discarded version as extra
// material, credits both people, and gives the basis to the next planned
// person with no repeat and no own track.
#[test]
fn a_rewind_keeps_the_discarded_version_as_credited_extra_material() {
    let fixture = Fixture::new(4, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let round_zero = fixture.open(0);
    let target_track = round_zero[0].2.clone();
    let first_user = round_zero[0].0.clone();
    let first_edit = edit_every_offer(&fixture, &round_zero, T5);
    let first_sha = FileRepo::list_for_track(fixture.db.conn(), EVENT, &target_track).unwrap()[1]
        .sha256
        .clone();

    let round_one = fixture.open_at(1, T7);
    let second_user = round_one
        .iter()
        .find(|(_, _, track)| track == &target_track)
        .unwrap()
        .0
        .clone();
    for (index, (user_id, assignment_id, track_code)) in round_one.iter().enumerate() {
        claim(
            &fixture.db,
            &fixture.store,
            EVENT,
            assignment_id,
            user_id,
            T8,
        )
        .unwrap();
        let bytes = if track_code == &target_track {
            seed_bytes(200)
        } else {
            seed_bytes(140 + index as u8)
        };
        submit(
            &fixture.db,
            &fixture.store,
            &PassthroughPreparer,
            &SubmitRequest {
                event_id: EVENT,
                user_id,
                filename: &format!("{track_code}.it"),
                bytes: &bytes,
            },
            T9,
        )
        .unwrap();
    }

    let seen_before = SeenRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .len();
    let outcome = swap_engine::rewind_track(
        &fixture.db,
        &fixture.store,
        EVENT,
        &target_track,
        2,
        "The seed had the wrong tempo",
        T10,
    )
    .unwrap();
    assert_eq!(outcome.new_version, 4);
    assert_eq!(outcome.basis_version, 2);
    assert_eq!(outcome.discarded_version, Some(3));

    let files = FileRepo::list_for_track(fixture.db.conn(), EVENT, &target_track).unwrap();
    assert_eq!(files.len(), 4, "the rewind never deletes a version");
    assert!(!files[1].extra_material, "the good basis stays mainline");
    assert!(
        files[2].extra_material,
        "the discarded version is extra material"
    );
    assert!(
        !files[3].extra_material,
        "the appended basis is the new mainline"
    );
    assert_eq!(files[3].sha256, first_sha);
    assert_eq!(files[3].source, "rewind");
    assert_eq!(files[3].basis_version, Some(2));
    assert_eq!(
        files[2].holder_id, second_user,
        "the discarded holder keeps the version"
    );

    assert_eq!(
        SeenRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .len(),
        seen_before,
        "a rewind adds no seen pair"
    );
    assert!(
        SeenRepo::has(fixture.db.conn(), EVENT, &target_track, &second_user).unwrap(),
        "a rewind does not un-see the discarded holder"
    );

    let audit = AuditRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let entry = audit
        .iter()
        .find(|entry| entry.action == "Track rewound")
        .expect("the audit records the rewind");
    assert_eq!(entry.actor, "Host");
    assert!(entry.subject.as_deref().unwrap_or("").contains("'s track"));
    assert!(entry.detail_json.contains(&target_track));
    assert!(entry.detail_json.contains("The seed had the wrong tempo"));
    assert!(entry.detail_json.contains("\"discardedVersion\":3"));

    let round_two = fixture.open_at(2, T11);
    let (next_user, next_assignment, next_track) = round_two
        .iter()
        .find(|(_, _, track)| track == &target_track)
        .unwrap()
        .clone();
    assert_eq!(next_track, target_track);
    let owner = TrackRepo::get(fixture.db.conn(), EVENT, &target_track)
        .unwrap()
        .unwrap()
        .owner_id;
    assert_ne!(
        next_user, owner,
        "the new basis never goes to the seed owner"
    );
    assert_ne!(next_user, first_user);
    assert_ne!(next_user, second_user);
    let claim_outcome = claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &next_assignment,
        &next_user,
        T12,
    )
    .unwrap();
    let delivered = claim_outcome
        .effects
        .iter()
        .find_map(|effect| match effect {
            Effect::TrackFile { bytes, .. } => Some(bytes.clone()),
            _ => None,
        })
        .expect("the next person gets the track file");
    assert_eq!(
        delivered, first_edit,
        "the next person gets the rewound basis"
    );

    let package = reveal_package(&fixture.db, EVENT).unwrap();
    let track = package
        .album
        .iter()
        .find(|track| track.track_code == target_track)
        .unwrap();
    for contributor in [&first_user, &second_user] {
        assert!(
            track
                .credits
                .iter()
                .any(|entry| &entry.participant_id == contributor
                    && entry.status == AssignmentStatus::Submitted),
            "the reveal credits {contributor}"
        );
    }
    assert!(track.versions.iter().any(|version| {
        version.version == 3 && version.extra_material && !version.final_version
    }));
    assert!(track.versions.iter().any(|version| {
        version.version == 4 && version.final_version && !version.extra_material
    }));
    let zip = reveal_zip(&fixture.db, &fixture.store, EVENT).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&zip)).unwrap();
    let names: Vec<String> = (0..archive.len())
        .filter_map(|index| {
            let entry = archive.by_index(index).ok()?;
            Some(entry.name().unwrap_or_default().to_string())
        })
        .collect();
    assert!(
        names
            .iter()
            .any(|name| name.ends_with("_bside_v3.it") && !name.contains(&target_track)),
        "the ZIP keeps the discarded version as a credited B-side: {names:?}"
    );
}

#[test]
fn a_rewind_to_the_seed_basis_is_allowed() {
    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let target_track = offers[0].2.clone();
    edit_every_offer(&fixture, &offers, T5);
    let seed_sha = FileRepo::list_for_track(fixture.db.conn(), EVENT, &target_track).unwrap()[0]
        .sha256
        .clone();

    let outcome = swap_engine::rewind_track(
        &fixture.db,
        &fixture.store,
        EVENT,
        &target_track,
        1,
        "The first edit used the wrong pack",
        T7,
    )
    .unwrap();
    assert_eq!(outcome.basis_version, 1);
    assert_eq!(outcome.new_version, 3);
    let files = FileRepo::list_for_track(fixture.db.conn(), EVENT, &target_track).unwrap();
    assert_eq!(files.len(), 3);
    assert!(files[1].extra_material);
    assert_eq!(files[2].sha256, seed_sha);
    assert_eq!(files[2].basis_version, Some(1));
}

#[test]
fn a_rewind_re_delivers_the_basis_without_forcing_the_holder() {
    let fixture = Fixture::new(4, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let round_zero = fixture.open(0);
    let target_track = round_zero[0].2.clone();
    let first_edit = edit_every_offer(&fixture, &round_zero, T5);

    let round_one = fixture.open_at(1, T7);
    let (holder, assignment_id, _) = round_one
        .iter()
        .find(|(_, _, track)| track == &target_track)
        .unwrap()
        .clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &holder,
        T8,
    )
    .unwrap();
    let before = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap();
    let seen_before = SeenRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .len();
    let assignments_before = AssignmentRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .len();

    let outcome = swap_engine::rewind_track(
        &fixture.db,
        &fixture.store,
        EVENT,
        &target_track,
        1,
        "The pack samples were wrong",
        T9,
    )
    .unwrap();
    assert_eq!(outcome.holder_id.as_deref(), Some(holder.as_str()));
    assert_eq!(outcome.effects.len(), 2, "basis and extra material arrive");
    let mut delivered = Vec::new();
    for effect in &outcome.effects {
        match effect {
            Effect::TrackFile { user_id, bytes, .. } => {
                assert_eq!(
                    user_id.as_str(),
                    holder.as_str(),
                    "the current holder is not forced"
                );
                delivered.push(bytes.clone());
            }
            other => panic!("expected a track file, got {other:?}"),
        }
    }
    let seed_sha = FileRepo::list_for_track(fixture.db.conn(), EVENT, &target_track).unwrap()[0]
        .sha256
        .clone();
    let seed_bytes = fixture.store.read(&seed_sha).unwrap();
    assert_eq!(delivered[0], seed_bytes, "the first file is the new basis");
    assert_eq!(
        delivered[1], first_edit,
        "the second file is the orphaned edit"
    );

    let after = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(after.status, AssignmentStatus::Claimed);
    assert_eq!(after.due_at, before.due_at, "the turn keeps its deadline");
    assert_eq!(
        SeenRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .len(),
        seen_before,
        "re-delivery is the same turn, not a new seen pair"
    );
    assert_eq!(
        AssignmentRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .len(),
        assignments_before,
        "a rewind inserts no assignment"
    );
}

// ---------------------------------------------------------------------------
// MSW-118: host import with explicit overrides.
// Proposed scenarios are in the scratchpad; no test is mapped until approval.
// ---------------------------------------------------------------------------

// An over-cap host import is refused, then imported with a named override.
#[test]
fn an_over_cap_host_import_names_the_rule_and_marks_the_version() {
    use swap_engine::handover::handover_sheet;
    use swap_engine::{
        HostImportOverride, ImportReason, ImportRule, host_import_refusal, import_for_participant,
        reveal_package,
    };

    let settings = EventSettings {
        max_file_bytes: 128,
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(3, 0, settings);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open_at(0, T4);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();

    let mut big = seed_bytes(200);
    big.resize(200, 7);
    let request = SubmitRequest {
        event_id: EVENT,
        user_id: &user_id,
        filename: "edit.it",
        bytes: &big,
    };

    let refusal = host_import_refusal(
        &fixture.db,
        &fixture.store,
        EVENT,
        &user_id,
        "edit.it",
        &big,
    )
    .unwrap()
    .expect("the size cap refuses the file");
    assert_eq!(refusal.rule, ImportRule::SizeCap);
    assert_eq!(refusal.rule.label(), "the size cap");
    assert!(refusal.detail.contains("128"), "{}", refusal.detail);
    assert!(refusal.question().contains("the size cap"));
    assert!(refusal.question().contains("128"));

    let refused = import_for_participant(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &request,
        None,
        T6,
    )
    .unwrap_err();
    assert!(
        matches!(refused, EngineError::HostImportRefused { rule, .. } if rule == "size cap"),
        "{refused}"
    );
    assert!(refused.to_string().contains("size cap"), "{refused}");

    let over = HostImportOverride {
        rule: ImportRule::SizeCap,
        reason: ImportReason::FileIsCorrect,
    };
    let outcome = import_for_participant(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &request,
        Some(&over),
        T6,
    )
    .unwrap();
    assert_eq!(outcome.version, 2);

    let files = FileRepo::list_for_track(fixture.db.conn(), EVENT, &track_code).unwrap();
    let imported = files.last().unwrap();
    assert_eq!(imported.source, "host_import");
    assert_eq!(
        imported.holder_id, user_id,
        "the participant keeps the file"
    );
    assert_eq!(imported.size, 200);

    let audit = AuditRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let entry = audit
        .iter()
        .find(|entry| entry.action == "File imported by host with override")
        .expect("the audit records the override");
    assert_eq!(entry.actor, "Host");
    let subject = entry.subject.clone().unwrap_or_default();
    assert!(subject.contains("'s track"), "{subject}");
    assert!(
        entry.detail_json.contains(&track_code),
        "the machine field keeps the code"
    );
    assert!(entry.detail_json.contains("\"rule\":\"size cap\""));
    assert!(entry.detail_json.contains("\"reason\":\"file is correct\""));
    assert!(entry.detail_json.contains("\"size\":200"));
    assert!(entry.detail_json.contains("\"extension\":\"it\""));

    let sheet = handover_sheet(&fixture.db, EVENT, T7).unwrap();
    let row = sheet
        .rows
        .iter()
        .find(|row| row.round == 2 && row.track_code == track_code)
        .expect("the round 1 cell is in the sheet");
    assert!(row.imported_by_host);
    let shown = row
        .import_override
        .as_ref()
        .expect("the sheet shows the rule");
    assert_eq!(shown.rule, "size cap");
    assert_eq!(shown.reason, "file is correct");

    let package = reveal_package(&fixture.db, EVENT).unwrap();
    let track = package
        .album
        .iter()
        .find(|track| track.track_code == track_code)
        .expect("the track is in the album");
    let version = track
        .versions
        .iter()
        .find(|version| version.version == 2)
        .expect("the imported version is in the chain");
    assert!(version.imported_by_host);
    let credit = track
        .credits
        .iter()
        .find(|credit| credit.status == AssignmentStatus::Submitted)
        .expect("the turn is credited");
    assert_eq!(credit.participant_id, user_id);
    assert_ne!(credit.display_name, "Host");
}

// A corrupt file is not a policy choice: the host cannot override it.
#[test]
fn a_corrupt_host_import_cannot_be_overridden() {
    use swap_engine::{HostImportOverride, ImportReason, ImportRule, import_for_participant};

    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open_at(0, T4);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();

    let bad = b"this is not a module";
    let seen_before = SeenRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .len();
    let request = SubmitRequest {
        event_id: EVENT,
        user_id: &user_id,
        filename: "edit.it",
        bytes: bad,
    };
    let over = HostImportOverride {
        rule: ImportRule::Format,
        reason: ImportReason::ParticipantCannotFix,
    };
    let refused = import_for_participant(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &request,
        Some(&over),
        T6,
    )
    .unwrap_err();
    assert!(
        matches!(refused, EngineError::HostImportUnreadable(_)),
        "{refused}"
    );
    assert_eq!(
        refused.to_string(),
        "the file cannot be read and must be sent again: the file type is not recognized"
    );
    assert_eq!(
        FileRepo::list_for_track(fixture.db.conn(), EVENT, &track_code)
            .unwrap()
            .len(),
        1,
        "no version was stored"
    );
    assert!(
        SeenRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .len()
            == seen_before,
        "a refused import does not mark the turn"
    );
}

// An override is one import, not a default. The next file runs policy again.
#[test]
fn a_second_over_cap_file_without_an_override_is_refused_again() {
    use swap_engine::{HostImportOverride, ImportReason, ImportRule, import_for_participant};

    let settings = EventSettings {
        max_file_bytes: 128,
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(3, 0, settings);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open_at(0, T4);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();

    let mut first = seed_bytes(201);
    first.resize(200, 1);
    let over = HostImportOverride {
        rule: ImportRule::SizeCap,
        reason: ImportReason::ParticipantCannotFix,
    };
    import_for_participant(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &user_id,
            filename: "edit.it",
            bytes: &first,
        },
        Some(&over),
        T6,
    )
    .unwrap();

    let mut second = seed_bytes(202);
    second.resize(200, 2);
    let refused = import_for_participant(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &user_id,
            filename: "edit.it",
            bytes: &second,
        },
        None,
        T7,
    )
    .unwrap_err();
    assert!(
        matches!(refused, EngineError::HostImportRefused { rule, .. } if rule == "size cap"),
        "{refused}"
    );
    assert_eq!(
        FileRepo::list_for_track(fixture.db.conn(), EVENT, &track_code)
            .unwrap()
            .len(),
        2,
        "the refused file added no version"
    );
}

// Another module type than the event's format is a format override.
#[test]
fn a_format_host_import_requires_the_format_override() {
    use swap_engine::{HostImportOverride, ImportReason, ImportRule, import_for_participant};

    let settings = EventSettings {
        track_format: Some("it".to_string()),
        ..EventSettings::default()
    };
    let fixture = Fixture::with_settings(3, 0, settings);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open_at(0, T4);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();

    let bytes = xm_bytes();
    let request = SubmitRequest {
        event_id: EVENT,
        user_id: &user_id,
        filename: "edit.xm",
        bytes: &bytes,
    };

    let wrong = HostImportOverride {
        rule: ImportRule::SizeCap,
        reason: ImportReason::Other,
    };
    let refused = import_for_participant(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &request,
        Some(&wrong),
        T6,
    )
    .unwrap_err();
    assert!(
        matches!(refused, EngineError::HostImportRuleMismatch { named, actual } if named == "size cap" && actual == "event format"),
        "{refused}"
    );

    let over = HostImportOverride {
        rule: ImportRule::Format,
        reason: ImportReason::FileIsCorrect,
    };
    let outcome = import_for_participant(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &request,
        Some(&over),
        T6,
    )
    .unwrap();
    assert_eq!(outcome.version, 2);
    let files = FileRepo::list_for_track(fixture.db.conn(), EVENT, &track_code).unwrap();
    assert_eq!(files.last().unwrap().extension, "xm");
    assert_eq!(files.last().unwrap().source, "host_import");
}

// A starter pack flag is a policy refusal that the host can override.
#[test]
fn a_pack_flagged_host_import_needs_the_pack_override() {
    use swap_engine::{
        HostImportOverride, ImportReason, ImportRule, host_import_refusal, import_for_participant,
    };

    fn it_with_instrument(name: Option<&str>) -> Vec<u8> {
        let mut bytes = vec![0u8; 0xC0];
        bytes[..4].copy_from_slice(b"IMPM");
        let instruments = u16::from(name.is_some());
        bytes[0x22..0x24].copy_from_slice(&instruments.to_le_bytes());
        if let Some(name) = name {
            // The instrument table starts at 0xC0 and points at 0xC4.
            bytes.extend_from_slice(&0xC4u32.to_le_bytes());
            let mut header = vec![0u8; 0x20 + 26];
            header[0x20..0x20 + name.len()].copy_from_slice(name.as_bytes());
            bytes.extend_from_slice(&header);
        }
        bytes
    }

    let fixture = Fixture::new(3, 0);
    // The fixture pack is not a module. Replace it with a readable template.
    let baseline = fixture.store.store(&it_with_instrument(None)).unwrap();
    PackRepo::delete_for_event(fixture.db.conn(), EVENT).unwrap();
    PackRepo::insert(
        fixture.db.conn(),
        &PackRecord {
            id: "pack-template".to_string(),
            event_id: EVENT.to_string(),
            filename: "pack.it".to_string(),
            sha256: baseline.sha256.clone(),
            size: baseline.size,
            storage_path: baseline.relative_path.clone(),
            created_at: T0,
            locked_at: None,
        },
    )
    .unwrap();

    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open_at(0, T4);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4,
    )
    .unwrap();

    let flagged = it_with_instrument(Some("Lead"));
    let refusal = host_import_refusal(
        &fixture.db,
        &fixture.store,
        EVENT,
        &user_id,
        "edit.it",
        &flagged,
    )
    .unwrap()
    .expect("the pack check flags the new instrument");
    assert_eq!(refusal.rule, ImportRule::PackCheck);
    assert!(refusal.detail.contains("Lead"), "{}", refusal.detail);

    let over = HostImportOverride {
        rule: ImportRule::PackCheck,
        reason: ImportReason::FileIsCorrect,
    };
    let outcome = import_for_participant(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &user_id,
            filename: "edit.it",
            bytes: &flagged,
        },
        Some(&over),
        T6,
    )
    .unwrap();
    assert_eq!(outcome.version, 2);
    let files = FileRepo::list_for_track(fixture.db.conn(), EVENT, &track_code).unwrap();
    assert_eq!(files.last().unwrap().source, "host_import");
}

// ---------------------------------------------------------------------------
// MSW-190 batch A: classic scenarios that a test proves now.
// ---------------------------------------------------------------------------

// scenario: A claimed offer delivers one file
#[test]
fn a_claimed_offer_delivers_one_opaque_file() {
    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (user_id, assignment_id, track_code) = offers[0].clone();

    let claimed = claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T5,
    )
    .unwrap();

    assert_eq!(claimed.effects.len(), 1, "one claim sends one file");
    let Effect::TrackFile {
        user_id: to,
        filename,
        ..
    } = &claimed.effects[0]
    else {
        panic!("expected the track file");
    };
    assert_eq!(to, &user_id);
    // D-113: the name is the event, the round, and the recipient's own name,
    // with the current extension. It carries no track code, no other
    // person's name, and no version number.
    assert!(filename.starts_with("Test-Swap-R2-User-"), "{filename}");
    assert!(filename.ends_with(".it"), "{filename}");
    assert!(!filename.contains(&track_code), "{filename}");
    assert_eq!(claimed.payload.filename, *filename);
    assert!(!filename.contains(&user_id));

    // The app records the delivery time on the turn and in the seen ledger.
    let assignment = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(assignment.status, AssignmentStatus::Claimed);
    assert_eq!(assignment.claimed_at, Some(T5));
    let seen = SeenRepo::list_for_participant(fixture.db.conn(), EVENT, &user_id).unwrap();
    let pair = seen
        .iter()
        .find(|pair| pair.track_code == track_code)
        .expect("the claim is a seen pair");
    assert_eq!(pair.first_seen_at, T5);
}

// scenario: The host locks the roster
#[test]
fn the_roster_lock_activates_seeds_and_drops_signups_without_a_track() {
    let fixture = Fixture::new(8, 2);
    let lock = lock_roster(&fixture.db, EVENT, T1).unwrap();
    assert_eq!(lock.active, 8);
    assert_eq!(lock.dropped, 2);

    for index in 0..8 {
        let participant = ParticipantRepo::get(fixture.db.conn(), EVENT, &user(index))
            .unwrap()
            .unwrap();
        assert_eq!(participant.membership, Membership::Active, "{index}");
        assert_eq!(participant.role, Role::Participant, "{index}");
    }
    for index in 8..10 {
        assert!(
            ParticipantRepo::get(fixture.db.conn(), EVENT, &user(index))
                .unwrap()
                .is_none(),
            "{index}: a signup with no track is dropped"
        );
    }
    let dropped_dms = DeliveryRepo::pending(fixture.db.conn(), 100)
        .unwrap()
        .into_iter()
        .filter(|row| {
            String::from_utf8_lossy(&row.payload)
                .contains(swap_engine::copy::dropped_at_lock(false))
        })
        .count();
    assert_eq!(dropped_dms, 2, "each dropped signup gets one DM");
    assert_eq!(
        RoundRepo::get(fixture.db.conn(), EVENT, 1)
            .unwrap()
            .unwrap()
            .status,
        RoundStatus::Closed
    );

    // No new seed is accepted until the host reopens Round 1.
    let late_bytes = seed_bytes(200);
    let late = JoinRequest {
        event_id: EVENT,
        user_id: "user-late",
        display_name: "Late",
        timezone: "UTC",
        max_handoffs: 20,
        filename: "seed.it",
        bytes: &late_bytes,
    };
    let refused =
        join_with_seed(&fixture.db, &fixture.store, &PassthroughPreparer, &late, T2).unwrap_err();
    assert!(matches!(refused, EngineError::WrongEventState { .. }));
    assert!(
        ParticipantRepo::get(fixture.db.conn(), EVENT, "user-late")
            .unwrap()
            .is_none()
    );

    let reopened = reopen_seed_round(&fixture.db, EVENT, T2 + 1_000_000, T2).unwrap();
    assert_eq!(
        reopened.voided_plan, None,
        "a roster without a plan voids nothing"
    );
    assert_eq!(
        RoundRepo::get(fixture.db.conn(), EVENT, 1)
            .unwrap()
            .unwrap()
            .status,
        RoundStatus::Open
    );
    join_with_seed(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &late,
        T2 + 1,
    )
    .unwrap();
    assert!(
        ParticipantRepo::get(fixture.db.conn(), EVENT, "user-late")
            .unwrap()
            .is_some()
    );
}

// scenario: A reveal without the host action is refused
#[tokio::test]
async fn a_reveal_waits_for_the_host_action() {
    let fixture = Fixture::new(2, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    for (index, (user_id, assignment_id, _)) in offers.iter().enumerate() {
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
                bytes: &seed_bytes(60 + index as u8),
            },
            T6,
        )
        .unwrap();
    }
    // Every assignment is resolved, and the release stream ends. No host
    // action follows.
    let reveal_at = EventRepo::reveal_at(fixture.db.conn(), EVENT)
        .unwrap()
        .unwrap();
    tick_deadlines(&fixture.db, reveal_at + 1).unwrap();
    let discord = swap_discord::FakeDiscord::new();
    dispatch_pending(&fixture.db, &fixture.store, &discord, reveal_at + 1, 100)
        .await
        .unwrap();

    assert_eq!(
        EventRepo::get(fixture.db.conn(), EVENT)
            .unwrap()
            .unwrap()
            .state,
        EventState::Active,
        "the event does not advance on its own"
    );
    assert!(!reveal_package(&fixture.db, EVENT).unwrap().published);
    assert!(
        discord.channel_messages().is_empty(),
        "the reveal channel stays empty"
    );
    assert!(discord.channel_files().is_empty());
    assert!(
        !AuditRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .iter()
            .any(|entry| entry.action == "Event revealed")
    );
}

// scenario: Skips stay private
#[test]
fn skips_stay_private() {
    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (skipper, assignment_id, skipped_track) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &skipper,
        T5,
    )
    .unwrap();
    let skipped = skip(&fixture.db, EVENT, &skipper, T6).unwrap();
    assert_eq!(skipped.status, AssignmentStatus::SkippedAfterClaim);

    // Another participant's own view never carries the skip.
    let other = participant_schedule(&fixture.db, EVENT, &offers[1].0, T6).unwrap();
    assert!(!other.open);
    let shown = format!("{other:?}");
    assert!(!shown.contains(&skipped_track), "{shown}");

    // The host reads the skip from the turn row and from the host package.
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &assignment_id)
            .unwrap()
            .unwrap()
            .status,
        AssignmentStatus::SkippedAfterClaim
    );
    let package = reveal_package(&fixture.db, EVENT).unwrap();
    let track = package
        .album
        .iter()
        .find(|track| track.track_code == skipped_track)
        .unwrap();
    assert_eq!(track.stats.skips, 1);
    assert!(track.credits.iter().any(|entry| {
        entry.status == AssignmentStatus::SkippedAfterClaim && entry.display_name == "No edit"
    }));

    // The default reveal shows an anonymous gap.
    let post = package.posts.join("\n");
    // D-113: the post names no code; find the block with the skip.
    assert!(!post.contains(&skipped_track), "{post}");
    let start = post[..post.find(" skipped turn").unwrap()]
        .rfind("\n**")
        .map_or(0, |at| at + 1);
    let end = post[start..]
        .find("\n**")
        .map_or(post.len(), |offset| start + offset);
    let line = &post[start..end];
    assert!(line.contains("1 skipped turn"), "{line}");
    let skipper_name = ParticipantRepo::get(fixture.db.conn(), EVENT, &skipper)
        .unwrap()
        .unwrap()
        .display_name;
    assert!(!line.contains(&skipper_name), "{line}");
}

// scenario: Comments are host and reveal only
#[tokio::test]
async fn a_comment_is_host_and_reveal_only() {
    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let first_round = fixture.open(0);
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
                bytes: &seed_bytes(160 + index as u8),
            },
            T6,
        )
        .unwrap();
    }
    let (author, _, track_code) = first_round[0].clone();
    add_track_comment(
        &fixture.db,
        EVENT,
        &track_code,
        &author,
        "comment",
        "The secret bassline.",
        T6 + 1,
    )
    .unwrap();

    // The next holder receives the file and never the comment.
    let second_round = fixture.open_at(1, T6 + 10);
    let (next_user, next_id, _) = second_round
        .iter()
        .find(|(_, _, code)| code == &track_code)
        .cloned()
        .unwrap();
    assert_ne!(next_user, author);
    let discord = swap_discord::FakeDiscord::new();
    dispatch_pending(&fixture.db, &fixture.store, &discord, T6 + 11, 100)
        .await
        .unwrap();
    for dm in discord.sent_dms() {
        if dm.user_id.0 == next_user {
            assert!(
                !dm.message.content.contains("The secret bassline."),
                "{}",
                dm.message.content
            );
        }
    }
    let claimed = claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &next_id,
        &next_user,
        T6 + 20,
    )
    .unwrap();
    let Effect::TrackFile { caption, .. } = &claimed.effects[0] else {
        panic!("expected the track file");
    };
    assert!(!caption.contains(&track_code), "{caption}");
    assert!(
        caption.contains("your Round") || caption.contains("Your Round"),
        "{caption}"
    );
    assert!(!caption.contains("The secret bassline."), "{caption}");

    // The host reads it, and the reveal publishes it.
    let package = reveal_package(&fixture.db, EVENT).unwrap();
    let track = package
        .album
        .iter()
        .find(|track| track.track_code == track_code)
        .unwrap();
    assert_eq!(track.comments.len(), 1);
    assert!(
        package.posts.join("\n").contains("The secret bassline."),
        "{:?}",
        package.posts
    );
}

// scenario: A participant skips after claiming
#[test]
fn a_claim_then_skip_returns_the_track_and_lets_the_person_leave() {
    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    let versions_before = FileRepo::list_for_track(fixture.db.conn(), EVENT, &track_code)
        .unwrap()
        .len();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T5,
    )
    .unwrap();

    let skipped = skip(&fixture.db, EVENT, &user_id, T6).unwrap();
    assert_eq!(skipped.status, AssignmentStatus::SkippedAfterClaim);
    // The track returns unchanged.
    assert_eq!(
        TrackRepo::get(fixture.db.conn(), EVENT, &track_code)
            .unwrap()
            .unwrap()
            .state,
        TrackState::AwaitingHandoff
    );
    assert_eq!(
        FileRepo::list_for_track(fixture.db.conn(), EVENT, &track_code)
            .unwrap()
            .len(),
        versions_before
    );
    // The pair is seen, and the host sees the skip.
    assert!(SeenRepo::has(fixture.db.conn(), EVENT, &track_code, &user_id).unwrap());
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &assignment_id)
            .unwrap()
            .unwrap()
            .status,
        AssignmentStatus::SkippedAfterClaim
    );
    let package = reveal_package(&fixture.db, EVENT).unwrap();
    assert_eq!(
        package
            .album
            .iter()
            .find(|track| track.track_code == track_code)
            .unwrap()
            .stats
            .skips,
        1
    );

    // The participant can still leave the event.
    leave_event(
        &fixture.db,
        EVENT,
        &user_id,
        LeaveActor::Participant,
        T6 + 1,
    )
    .unwrap();
    assert_eq!(
        ParticipantRepo::get(fixture.db.conn(), EVENT, &user_id)
            .unwrap()
            .unwrap()
            .membership,
        Membership::Left
    );
}

// scenario: The host opens the next round
#[test]
fn the_host_opens_the_next_round_for_every_planned_participant() {
    let fixture = Fixture::new(4, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let first_round = fixture.open(0);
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
                bytes: &seed_bytes(180 + index as u8),
            },
            T6,
        )
        .unwrap();
    }

    let next = open_round(&fixture.db, EVENT, 1, T6 + 10).unwrap();
    assert_eq!(next.round, 1);
    assert_eq!(next.offers, 4, "one offer for each planned participant");
    let opened = offers(&next.effects);
    let mut users: Vec<String> = opened.iter().map(|(user, _, _)| user.clone()).collect();
    users.sort();
    users.dedup();
    assert_eq!(users.len(), 4, "{opened:?}");

    // No other round opens behind it.
    let blocked = open_round(&fixture.db, EVENT, 2, T6 + 11).unwrap_err();
    assert!(matches!(
        blocked,
        EngineError::RoundNotResolved { round: 1 }
    ));

    // The audit log records the round.
    let entry = AuditRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|entry| entry.action == "Round opened" && entry.subject.as_deref() == Some("R3"))
        .expect("the round is in the audit log");
    assert!(entry.detail_json.contains("\"round\":3"), "{entry:?}");
}

// scenario: A guild member joins by submitting a seed
#[test]
fn a_guild_member_joins_by_sending_a_seed() {
    let fixture = Fixture::new(0, 0);
    let bytes = seed_bytes(7);
    let outcome = join_with_seed(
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
            bytes: &bytes,
        },
        T0,
    )
    .unwrap();
    assert!(!outcome.held);
    assert!(!outcome.replaced);

    // The member is seeded, and the track belongs to them.
    let participant = ParticipantRepo::get(fixture.db.conn(), EVENT, &user(0))
        .unwrap()
        .unwrap();
    assert_eq!(participant.membership, Membership::Seeded);
    let track = TrackRepo::get(fixture.db.conn(), EVENT, &outcome.track_code)
        .unwrap()
        .expect("the seed is a track");
    assert_eq!(track.owner_id, user(0));

    // The receipt names the file and how to replace the seed, never the
    // track code (D-113).
    let receipt = match &outcome.effects[0] {
        Effect::Dm { content, .. } => content.clone(),
        other => panic!("expected the receipt, got {other:?}"),
    };
    assert!(!receipt.contains(&outcome.track_code), "{receipt}");
    assert!(receipt.starts_with("Your seed is in: `"), "{receipt}");
    assert!(
        receipt.contains("A new file replaces the old one"),
        "{receipt}"
    );
    // A person who joins by sending a file never read the join DM. The
    // receipt carries the rules, the name rule, the cap, and the deadline.
    assert!(
        receipt.contains(
            "Three rules: your name stays secret from other participants until the reveal."
        ),
        "{receipt}"
    );
    // S6: the name rule after a stored seed is the fix with its time.
    assert!(
        receipt
            .contains("If your name is in the file, remove it and send the file again before <t:"),
        "{receipt}"
    );
    assert!(
        receipt.contains("You will edit up to 20 tracks."),
        "{receipt}"
    );
    assert!(receipt.contains("<t:"), "{receipt}");

    // Another participant never sees the seed.
    join(&fixture.db, &fixture.store, 1);
    let view = participant_schedule(&fixture.db, EVENT, &user(1), T0).unwrap();
    assert!(view.own.is_empty());
    let shown = format!("{view:?}");
    assert!(!shown.contains(&outcome.track_code), "{shown}");
}

// scenario: Signup collects scheduling inputs
#[test]
fn a_signup_records_the_scheduling_inputs() {
    let fixture = Fixture::new(0, 0);
    signup(
        &fixture.db,
        EVENT,
        &user(0),
        "Ada",
        "Europe/Stockholm",
        3,
        T0,
    )
    .unwrap();
    let participant = ParticipantRepo::get(fixture.db.conn(), EVENT, &user(0))
        .unwrap()
        .unwrap();
    assert_eq!(participant.display_name, "Ada");
    assert_eq!(participant.timezone, "Europe/Stockholm");
    assert_eq!(participant.max_handoffs, 3);
    assert_eq!(participant.membership, Membership::SignedUp);

    // A second signup updates the same row instead of adding one.
    signup(
        &fixture.db,
        EVENT,
        &user(0),
        "Ada L",
        "America/New_York",
        5,
        T0 + 1,
    )
    .unwrap();
    let updated = ParticipantRepo::get(fixture.db.conn(), EVENT, &user(0))
        .unwrap()
        .unwrap();
    assert_eq!(updated.display_name, "Ada L");
    assert_eq!(updated.timezone, "America/New_York");
    assert_eq!(updated.max_handoffs, 5);
    assert_eq!(
        ParticipantRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .len(),
        1
    );
}

// scenario: A failed command does not change state
#[test]
fn a_failed_command_leaves_the_turn_and_the_outbox_unchanged() {
    let fixture = Fixture::new(2, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    let state_before = TrackRepo::get(fixture.db.conn(), EVENT, &track_code)
        .unwrap()
        .unwrap()
        .state;
    let pending_before = DeliveryRepo::count_pending(fixture.db.conn()).unwrap();
    let seen_before = SeenRepo::list_for_participant(fixture.db.conn(), EVENT, &user_id)
        .unwrap()
        .len();

    // A claim changes the turn and enqueues one effect. The last write fails.
    fixture
        .db
        .conn()
        .execute_batch(
            "CREATE TRIGGER inject_delivery_failure BEFORE INSERT ON deliveries
             BEGIN SELECT RAISE(ABORT, 'injected delivery failure'); END;",
        )
        .unwrap();
    let failed = claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T5,
    );
    assert!(failed.is_err(), "the command fails before it commits");

    // Nothing moved: the turn, the track, the seen ledger, and the outbox.
    let assignment = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap();
    assert_eq!(assignment.status, AssignmentStatus::Offered);
    assert_eq!(assignment.claimed_at, None);
    assert_eq!(
        TrackRepo::get(fixture.db.conn(), EVENT, &track_code)
            .unwrap()
            .unwrap()
            .state,
        state_before
    );
    assert!(!SeenRepo::has(fixture.db.conn(), EVENT, &track_code, &user_id).unwrap());
    assert_eq!(
        SeenRepo::list_for_participant(fixture.db.conn(), EVENT, &user_id)
            .unwrap()
            .len(),
        seen_before
    );
    assert_eq!(
        DeliveryRepo::count_pending(fixture.db.conn()).unwrap(),
        pending_before
    );

    // The same command works once the fault is gone.
    fixture
        .db
        .conn()
        .execute_batch("DROP TRIGGER inject_delivery_failure")
        .unwrap();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T5,
    )
    .unwrap();
    assert!(SeenRepo::has(fixture.db.conn(), EVENT, &track_code, &user_id).unwrap());
}

// scenario: The host records an away range
#[test]
fn the_host_records_an_away_range() {
    let fixture = Fixture::new(2, 0);
    // The range is given and stored as UTC epoch seconds.
    let range = add_availability(&fixture.db, EVENT, &user(0), T2, T3, Some("trip"), T1).unwrap();
    assert_eq!(range.starts_at, T2);
    assert_eq!(range.ends_at, T3);
    assert_eq!(range.kind, "away");

    let stored = list_availability(&fixture.db, EVENT).unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].participant_id, user(0));
    assert_eq!(stored[0].starts_at, T2);
    assert_eq!(stored[0].ends_at, T3);
    assert_eq!(stored[0].note.as_deref(), Some("trip"));

    // One audit entry, with the participant as the subject.
    let entry = AuditRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|entry| entry.action == "Availability added")
        .expect("the range is in the audit log");
    assert_eq!(entry.subject.as_deref(), Some(user(0).as_str()));
    assert!(entry.detail_json.contains("\"startsAt\""), "{entry:?}");

    // The host people row reads the range next to the participant.
    let participant = ParticipantRepo::get(fixture.db.conn(), EVENT, &user(0))
        .unwrap()
        .unwrap();
    assert_eq!(participant.display_name, "User 0");
    assert_eq!(
        stored
            .iter()
            .filter(|row| row.participant_id == participant.user_id)
            .count(),
        1
    );
}

// scenario: Credits show the full history
#[test]
fn the_credits_show_the_seed_three_edits_and_the_fill_in() {
    let fixture = Fixture::new(4, 0);
    fixture.lock_and_schedule();
    fixture.start();

    let seeded = TrackRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|track| track.owner_id == user(0))
        .expect("user 0 seeded one track");

    // The planned holder of the seeded track drops it, and a fill-in covers it.
    let first_round = fixture.open(0);
    let (dropped, _, _) = first_round
        .iter()
        .find(|(_, _, code)| code == &seeded.code)
        .cloned()
        .unwrap();
    skip(&fixture.db, EVENT, &dropped, T4).unwrap();
    ParticipantRepo::upsert(
        fixture.db.conn(),
        &swap_db::ParticipantRecord {
            event_id: EVENT.to_string(),
            user_id: "user-fill".to_string(),
            display_name: "Fill In".to_string(),
            role: Role::FillIn,
            membership: Membership::Active,
            readiness: Readiness::Ready,
            timezone: "Europe/Stockholm".to_string(),
            max_handoffs: 20,
            created_at: T4,
            updated_at: T4,
        },
    )
    .unwrap();
    let fill_turn = assign_fill_in(
        &fixture.db,
        EVENT,
        &seeded.code,
        2,
        "user-fill",
        None,
        T4 + 10,
    )
    .unwrap();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &fill_turn.assignment_id,
        "user-fill",
        T4 + 20,
    )
    .unwrap();
    submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: "user-fill",
            filename: "edit.it",
            bytes: &seed_bytes(190),
        },
        T4 + 30,
    )
    .unwrap();

    for (index, (user_id, assignment_id, code)) in first_round.iter().enumerate() {
        if code == &seeded.code {
            continue;
        }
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
                bytes: &seed_bytes(170 + index as u8),
            },
            T6,
        )
        .unwrap();
    }
    // Two more exchange rounds: three edits in all after the seed.
    for round in 1..3 {
        let offers = fixture.open_at(round, T6 + 100);
        for (index, (user_id, assignment_id, _)) in offers.iter().enumerate() {
            claim(
                &fixture.db,
                &fixture.store,
                EVENT,
                assignment_id,
                user_id,
                T6 + 200,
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
                    bytes: &seed_bytes(200 + index as u8),
                },
                T6 + 300,
            )
            .unwrap();
        }
    }

    let package = reveal_package(&fixture.db, EVENT).unwrap();
    let track = package
        .album
        .iter()
        .find(|track| track.track_code == seeded.code)
        .unwrap();
    assert_eq!(track.seed_owner_name, "User 0");
    let edits: Vec<_> = track
        .credits
        .iter()
        .filter(|entry| entry.status == AssignmentStatus::Submitted)
        .collect();
    assert_eq!(edits.len(), 3, "{:?}", track.credits);
    assert_eq!(edits.iter().filter(|entry| entry.fill_in).count(), 1);
    assert_eq!(
        edits.iter().map(|entry| entry.round).collect::<Vec<_>>(),
        vec![0, 1, 2],
        "each edit carries its round"
    );

    // The public post lists each pass in round order, with its round label and
    // the step-in. Round index 0 is R2 because R1 is the seed round (MSW-282).
    let post = package.posts.join("\n");
    let listed = edits
        .iter()
        .map(|entry| {
            let label = format!("R{}", entry.round + 2);
            if entry.fill_in {
                format!("{label} {} (stepped in)", entry.display_name)
            } else {
                format!("{label} {}", entry.display_name)
            }
        })
        .collect::<Vec<_>>()
        .join(" · ");
    assert!(post.contains(&format!("edited by {listed}")), "{post}");
    assert!(post.contains("R2 "), "{post}");
    assert!(post.contains("R3 "), "{post}");
    assert!(post.contains("R4 "), "{post}");
}

// scenario: The host records a comment before the reveal
#[test]
fn the_host_adds_and_redacts_a_comment_before_the_reveal() {
    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (user_id, assignment_id, track_code) = offers[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T5,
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
            bytes: &seed_bytes(210),
        },
        T6,
    )
    .unwrap();

    // The host records the participant's answer on the track.
    let comment = add_track_comment(
        &fixture.db,
        EVENT,
        &track_code,
        &user_id,
        "questionnaire",
        "I used the seed melody.",
        T6 + 1,
    )
    .unwrap();
    assert_eq!(comment.participant_id, user_id);
    let author_name = ParticipantRepo::get(fixture.db.conn(), EVENT, &user_id)
        .unwrap()
        .unwrap()
        .display_name;
    let package = reveal_package(&fixture.db, EVENT).unwrap();
    let track = package
        .album
        .iter()
        .find(|track| track.track_code == track_code)
        .unwrap();
    assert_eq!(track.comments.len(), 1);
    assert_eq!(track.comments[0].author_name, author_name);
    assert!(package.posts.join("\n").contains("I used the seed melody."));

    // The host redacts it, and the presenter no longer shows it.
    redact_track_comment(&fixture.db, &comment.id, T6 + 2).unwrap();
    let package = reveal_package(&fixture.db, EVENT).unwrap();
    let track = package
        .album
        .iter()
        .find(|track| track.track_code == track_code)
        .unwrap();
    assert!(track.comments.is_empty());
    assert!(!package.posts.join("\n").contains("I used the seed melody."));
    assert!(matches!(
        redact_track_comment(&fixture.db, &comment.id, T6 + 3),
        Err(EngineError::CommentAlreadyRedacted)
    ));
}

// A queue event in schedule review takes a host-added seed. The person is an
// active participant, so the queue can offer them work when it starts.
// scenario: The host adds a person to a queue event before it starts
#[test]
fn a_queue_event_takes_a_host_seed_before_the_start() {
    let fixture = Fixture::with_settings(
        3,
        0,
        EventSettings {
            mode: Mode::Queue,
            ..EventSettings::default()
        },
    );
    fixture.lock_roster_only();
    let event = EventRepo::get(fixture.db.conn(), EVENT).unwrap().unwrap();
    assert_eq!(event.state, EventState::ScheduleReview);
    let user_id = user(7);
    let outcome = swap_engine::add_seeded_person_as(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: &user_id,
            display_name: "Host Added",
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &seed_bytes(77),
        },
        T2,
    )
    .unwrap();
    let person = ParticipantRepo::get(fixture.db.conn(), EVENT, &user_id)
        .unwrap()
        .unwrap();
    assert_eq!(person.membership, Membership::Active);
    assert_eq!(person.role, Role::Participant);
    assert!(
        TrackRepo::get(fixture.db.conn(), EVENT, &outcome.track_code)
            .unwrap()
            .is_some()
    );
    // The queue starts with the new track in its pool.
    start_queue_event(&fixture.db, EVENT, T3).unwrap();
    assert!(
        AssignmentRepo::list_active(fixture.db.conn(), EVENT)
            .unwrap()
            .iter()
            .any(|assignment| assignment.track_code == outcome.track_code),
        "the first wave offers the new track"
    );
}

// A classic event in schedule review refuses a new seed.
#[test]
fn a_classic_event_refuses_a_host_seed_after_close() {
    let fixture = Fixture::new(3, 0);
    fixture.lock_roster_only();
    let user_id = user(7);
    let refused = swap_engine::add_seeded_person_as(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: &user_id,
            display_name: "Host Added",
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &seed_bytes(78),
        },
        T2,
    );
    assert!(matches!(refused, Err(EngineError::WrongEventState { .. })));
}

// M3 (R1): the one-format announcement is whole sentences.
#[test]
fn the_one_format_announcement_reads_as_sentences() {
    let db = Db::open_in_memory().unwrap();
    create_event_with_secret(
        &db,
        EVENT,
        "One Format",
        42,
        &EventSettings {
            track_format: Some("it".to_string()),
            ..EventSettings::default()
        },
        Some(SECRET),
        T0,
    )
    .unwrap();
    let opened = open_seed_round(&db, EVENT, T0 + 9_000, Some("chan"), T0).unwrap();
    let announcement = seed_post(&opened.effects);
    assert!(
        announcement.ends_with(&format!(
            "Make one track and send it to the bot in a DM before <t:{}:F>. Use an .it file.",
            T0 + 9_000
        )),
        "{announcement}"
    );
}

// R1 M6: a file that arrives after the deadline but before the worker opens
// the host decision is stored, not refused.
#[test]
fn a_file_in_the_gap_before_the_overdue_tick_is_stored() {
    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let outcome = fixture.open(0);
    let (holder, assignment_id, _) = outcome[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &holder,
        T4,
    )
    .unwrap();
    let due = AssignmentRepo::get(fixture.db.conn(), &assignment_id)
        .unwrap()
        .unwrap()
        .due_at
        .unwrap();
    let mut bytes = seed_bytes(91);
    bytes.extend_from_slice(b"late-edit");
    let submitted = submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &holder,
            filename: "edit.it",
            bytes: &bytes,
        },
        due + 30,
    );
    assert!(submitted.is_ok(), "{submitted:?}");
}

// scenario: The host moves a whole round deadline
// scenario: A moved deadline does not reopen submitted work
#[test]
fn a_round_deadline_move_follows_every_open_turn_and_keeps_submitted_work() {
    let fixture = Fixture::new(4, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let offers = fixture.open(0);
    let (offered_user, offered_id, _) = offers[0].clone();
    let (extended_user, extended_id, _) = offers[1].clone();
    let (overdue_user, overdue_id, _) = offers[2].clone();
    let (done_user, done_id, _) = offers[3].clone();
    let conn = fixture.db.conn();
    for (user_id, id) in [
        (&extended_user, &extended_id),
        (&overdue_user, &overdue_id),
        (&done_user, &done_id),
    ] {
        claim(&fixture.db, &fixture.store, EVENT, id, user_id, T5).unwrap();
    }
    submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &done_user,
            filename: "edit.it",
            bytes: &seed_bytes(140),
        },
        T5 + 1,
    )
    .unwrap();
    AssignmentRepo::update_status(conn, &overdue_id, AssignmentStatus::Overdue, T5 + 2).unwrap();
    let old_deadline = RoundRepo::get(conn, EVENT, 2)
        .unwrap()
        .unwrap()
        .deadline_at
        .unwrap();
    // One turn already has a later individual extension of six hours.
    let extension = 6 * 3_600;
    AssignmentRepo::set_due_and_claim(
        conn,
        &extended_id,
        old_deadline + extension,
        extension,
        old_deadline,
        T5 + 3,
    )
    .unwrap();
    for id in [&offered_id, &extended_id, &overdue_id] {
        DeadlineRepo::ensure(conn, id).unwrap();
        DeadlineRepo::mark_reminder(conn, id, "reminded_50").unwrap();
    }
    let done_before = AssignmentRepo::get(conn, &done_id).unwrap().unwrap();

    let new_deadline = old_deadline + 86_400;
    let outcome = move_round_deadline(
        &fixture.db,
        EVENT,
        2,
        new_deadline,
        "The host needs a day",
        T6,
    )
    .unwrap();

    let get = |id: &str| AssignmentRepo::get(conn, id).unwrap().unwrap();
    assert_eq!(outcome.moved, 3);
    assert_eq!(get(&offered_id).due_at, Some(new_deadline));
    assert_eq!(get(&offered_id).status, AssignmentStatus::Offered);
    assert_eq!(get(&overdue_id).due_at, Some(new_deadline));
    assert_eq!(
        get(&overdue_id).status,
        AssignmentStatus::Claimed,
        "overdue returns to claimed"
    );
    assert_eq!(
        get(&extended_id).due_at,
        Some(new_deadline + extension),
        "the individual extension is kept on top of the new deadline"
    );
    for id in [&offered_id, &extended_id, &overdue_id] {
        let deadline = DeadlineRepo::get(conn, id).unwrap().unwrap();
        assert!(!deadline.reminded_50, "the reminders are armed again");
    }
    let mut messaged: Vec<&str> = outcome
        .effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Dm { user_id, .. } => Some(user_id.as_str()),
            _ => None,
        })
        .collect();
    messaged.sort_unstable();
    let mut holders = vec![
        offered_user.as_str(),
        extended_user.as_str(),
        overdue_user.as_str(),
    ];
    holders.sort_unstable();
    assert_eq!(messaged, holders, "every open holder gets one message");
    let moves = AuditRepo::list_for_event(conn, EVENT)
        .unwrap()
        .into_iter()
        .filter(|entry| entry.action == "Round deadline moved")
        .count();
    assert_eq!(moves, 1);

    // The submitted turn stays final: the move does not touch it.
    let done = get(&done_id);
    assert_eq!(done.status, AssignmentStatus::Submitted);
    assert_eq!(done.due_at, done_before.due_at);
    assert_eq!(done.submitted_at, done_before.submitted_at);
}

// scenario: A participant replaces a seed after the deadline
#[test]
fn a_seed_replacement_after_the_deadline_is_refused() {
    let fixture = Fixture::new(2, 0);
    let deadline = RoundRepo::get(fixture.db.conn(), EVENT, 1)
        .unwrap()
        .unwrap()
        .deadline_at
        .unwrap();
    let owner = user(0);
    let track = TrackRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|track| track.owner_id == owner)
        .unwrap();
    let before = FileRepo::list_for_track(fixture.db.conn(), EVENT, &track.code).unwrap();

    let refused = join_with_seed(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: &owner,
            display_name: "User 0",
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &seed_bytes(150),
        },
        deadline + 60,
    )
    .unwrap_err();
    assert!(
        matches!(refused, EngineError::SeedDeadlinePassed),
        "{refused:?}"
    );
    let after = FileRepo::list_for_track(fixture.db.conn(), EVENT, &track.code).unwrap();
    assert_eq!(after.len(), before.len());
    assert_eq!(after[0].sha256, before[0].sha256, "the first seed stays");
}

/// One inbound service on the fixture, with one fetchable file.
fn refusal_service(
    fixture: Fixture,
    url: &str,
    bytes: &[u8],
) -> (
    swap_engine::InboundService,
    std::sync::Arc<swap_discord::FakeDiscord>,
    std::sync::Arc<std::sync::Mutex<Db>>,
    tempfile::TempDir,
) {
    use std::sync::{Arc, Mutex};
    let discord = Arc::new(swap_discord::FakeDiscord::new());
    let fetcher = Arc::new(swap_discord::FakeAttachmentFetcher::new());
    fetcher.add(url, bytes);
    let db = Arc::new(Mutex::new(fixture.db));
    let service = swap_engine::InboundService::new(
        db.clone(),
        fixture.store.clone(),
        Arc::new(PassthroughPreparer),
        discord.clone(),
        fetcher,
        Arc::new(swap_engine::FixedClock(T5)),
    );
    (service, discord, db, fixture._directory)
}

fn seed_attachment(filename: &str, size: u64, url: &str) -> swap_discord::InboundEvent {
    swap_discord::InboundEvent::DmAttachment {
        user_id: swap_discord::DiscordUserId::new("user-new"),
        channel_id: swap_discord::DiscordChannelId::new("dm-new"),
        message_id: swap_discord::MessageId::new("m-new"),
        author_name: Some("Nova".to_string()),
        author_handle: None,
        attachment: swap_discord::DmAttachment {
            id: "a-new".to_string(),
            filename: filename.to_string(),
            size,
            url: url.to_string(),
        },
    }
}

fn dm_texts(discord: &swap_discord::FakeDiscord) -> Vec<String> {
    discord
        .sent_dms()
        .iter()
        .map(|dm| dm.message.content.clone())
        .collect()
}

// scenario: A seed above the limit is refused
#[tokio::test]
async fn a_seed_above_the_event_limit_is_refused_and_not_stored() {
    let fixture = Fixture::with_settings(
        0,
        0,
        EventSettings {
            max_file_bytes: 8 * 1024 * 1024,
            ..EventSettings::default()
        },
    );
    let url = "https://cdn.discordapp.com/attachments/1/2/big.it";
    let (service, discord, db, _directory) = refusal_service(fixture, url, &seed_bytes(1));
    service
        .process(seed_attachment("big.it", 9 * 1024 * 1024, url))
        .await
        .unwrap();
    service.drain_pending().await.unwrap();
    let sent = dm_texts(&discord);
    assert!(
        sent.iter().any(|text| text.contains("That file is 9 MB.")
            && text.contains("This event takes up to 8 MB.")
            && text.contains("Send a smaller file")),
        "{sent:?}"
    );
    let db = db.lock().unwrap();
    assert!(
        TrackRepo::list_for_event(db.conn(), EVENT)
            .unwrap()
            .is_empty()
    );
}

// scenario: A seed of the wrong kind gets one sentence
#[tokio::test]
async fn a_seed_of_a_kind_the_event_does_not_take_is_refused_and_not_stored() {
    let fixture = Fixture::new(0, 0);
    let url = "https://cdn.discordapp.com/attachments/1/2/tool.exe";
    let mut bytes = b"MZ".to_vec();
    bytes.resize(64, 0x90);
    let (service, discord, db, _directory) = refusal_service(fixture, url, &bytes);
    service
        .process(seed_attachment("tool.exe", bytes.len() as u64, url))
        .await
        .unwrap();
    service.drain_pending().await.unwrap();
    let sent = dm_texts(&discord);
    let refusal = sent
        .iter()
        .find(|text| text.contains("This event does not take .exe files."))
        .unwrap_or_else(|| panic!("no refusal in {sent:?}"));
    assert!(
        refusal.contains(".it"),
        "the refusal names the formats: {refusal}"
    );
    let db = db.lock().unwrap();
    assert!(
        TrackRepo::list_for_event(db.conn(), EVENT)
            .unwrap()
            .is_empty()
    );
}

// scenario: A join with a pack asks for the seed in the pack message
#[tokio::test]
async fn a_join_with_a_pack_lets_the_pack_message_ask_for_the_seed() {
    let fixture = Fixture::new(0, 0);
    let (service, discord, _db, _directory) =
        refusal_service(fixture, "https://unused.example/x", b"");
    service
        .process(swap_discord::InboundEvent::SlashCommand {
            interaction: swap_discord::InteractionRef::new("i-join", "token"),
            user_id: swap_discord::DiscordUserId::new("user-new"),
            guild_id: None,
            author_name: Some("Nova".to_string()),
            command: swap_discord::SlashCommand::Join,
            options: Default::default(),
        })
        .await
        .unwrap();
    service.drain_pending().await.unwrap();
    let files = discord.sent_files();
    let pack = files
        .iter()
        .find(|sent| sent.user_id.0 == "user-new")
        .expect("the bot sends the pack file");
    assert!(
        pack.file.caption.contains("Send the file here"),
        "the pack message asks for the seed: {}",
        pack.file.caption
    );
    let sent = dm_texts(&discord);
    assert!(
        sent.iter()
            .any(|text| text.contains("Your starter pack is in a separate message in this chat.")),
        "the join message names the pack: {sent:?}"
    );
}

// scenario: The planner suggests groups
#[test]
fn the_planner_suggests_groups_and_the_host_can_override_them() {
    let planned_groups = |settings: EventSettings| {
        let fixture = Fixture::with_settings(20, 0, settings);
        fixture.lock_and_schedule();
        let plan = PlanRepo::latest(fixture.db.conn(), EVENT).unwrap().unwrap();
        let planned: EventSettings = serde_json::from_str(&plan.settings_json).unwrap();
        (planned.group_count, planned.group_size)
    };
    let suggested = planned_groups(EventSettings {
        rounds: Some(4),
        group_mode: Some("Lookup".to_string()),
        ..EventSettings::default()
    });
    assert_eq!(suggested, (Some(4), Some(5)), "4 groups of 5");
    let manual = planned_groups(EventSettings {
        rounds: Some(4),
        group_mode: Some("Manual".to_string()),
        group_count: Some(2),
        group_size: Some(10),
        ..EventSettings::default()
    });
    assert_eq!(manual, (Some(2), Some(10)), "the host shape wins");
}

// scenario: A small event is not blocked
#[test]
fn an_event_with_three_people_starts() {
    let fixture = Fixture::new(3, 0);
    let schedule = {
        lock_roster(&fixture.db, EVENT, T1).unwrap();
        generate_schedule(&fixture.db, EVENT, T2).unwrap()
    };
    assert_eq!(schedule.gaps, 0);
    fixture.start();
    let event = EventRepo::get(fixture.db.conn(), EVENT).unwrap().unwrap();
    assert_eq!(event.state, EventState::Active);
}

/// A two-person event with one submitted round, ready for the reveal.
fn completed_pair() -> Fixture {
    let fixture = Fixture::new(2, 0);
    fixture.lock_and_schedule();
    fixture.start();
    for (index, (user_id, assignment_id, _)) in fixture.open(0).iter().enumerate() {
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
                bytes: &seed_bytes(160 + index as u8),
            },
            T6,
        )
        .unwrap();
    }
    fixture
}

// scenario: The app exports the album package
#[test]
fn the_album_package_has_the_files_the_credits_the_runbook_and_the_keepsakes() {
    let fixture = completed_pair();
    reveal(&fixture.db, EVENT, T7).unwrap();
    let zip = reveal_zip(&fixture.db, &fixture.store, EVENT).unwrap();
    let names: Vec<String> = {
        let archive = zip::ZipArchive::new(std::io::Cursor::new(&zip)).unwrap();
        archive
            .file_names()
            .map(|name| name.unwrap().into_owned())
            .collect()
    };
    let finals = names
        .iter()
        .filter(|name| name.ends_with(".it") && !name.contains("bside"))
        .count();
    assert_eq!(finals, 2, "one final file per track: {names:?}");
    // D-113: the public album hides every internal track code.
    let package = reveal_package(&fixture.db, EVENT).unwrap();
    for track in &package.album {
        for name in &names {
            assert!(
                !name.contains(&track.track_code),
                "the album file name hides {}: {name}",
                track.track_code
            );
        }
    }
    let credits = String::from_utf8(zip_entry(&zip, "credits.json").unwrap()).unwrap();
    for track in &package.album {
        assert!(
            !credits.contains(&track.track_code),
            "the credits hide the code {}: {credits}",
            track.track_code
        );
    }
    for required in ["credits.json", "cover.svg", "README.txt"] {
        assert!(
            names.iter().any(|name| name == required),
            "{required}: {names:?}"
        );
    }
    let runbook = swap_engine::runbook_zip(&fixture.db, EVENT, T7).unwrap();
    let runbook_names: Vec<String> = {
        let archive = zip::ZipArchive::new(std::io::Cursor::new(&runbook)).unwrap();
        archive
            .file_names()
            .map(|name| name.unwrap().into_owned())
            .collect()
    };
    assert!(
        runbook_names
            .iter()
            .any(|name| name.ends_with("-runbook.md"))
    );
    assert!(
        runbook_names
            .iter()
            .any(|name| name.ends_with("-runbook.html"))
    );
    let keepsakes = swap_engine::keepsakes(&fixture.db, &fixture.store, EVENT, T7).unwrap();
    let mut people: Vec<&str> = keepsakes
        .folders
        .iter()
        .map(|folder| folder.user_id.as_str())
        .collect();
    people.sort_unstable();
    assert_eq!(people, vec![user(0).as_str(), user(1).as_str()]);
}

// scenario: A large export uses the host choice
#[test]
fn an_album_above_the_upload_limit_needs_the_host_link_and_is_not_attached() {
    let fixture = completed_pair();
    let refused = swap_engine::reveal_delivering(
        &fixture.db,
        &fixture.store,
        EVENT,
        "chan-reveal",
        16,
        None,
        T7,
    )
    .unwrap_err();
    assert!(
        matches!(refused, EngineError::AlbumTooLarge { limit: 16, .. }),
        "{refused:?}"
    );
    let outcome = swap_engine::reveal_delivering(
        &fixture.db,
        &fixture.store,
        EVENT,
        "chan-reveal",
        16,
        Some("https://example.com/album.zip"),
        T7,
    )
    .unwrap();
    assert!(
        !outcome
            .effects
            .iter()
            .any(|effect| matches!(effect, Effect::ChannelFile { .. })),
        "the bot attaches no ZIP above the limit"
    );
    assert!(
        outcome.effects.iter().any(|effect| matches!(
            effect,
            Effect::Channel { content, .. } if content.contains("https://example.com/album.zip")
        )),
        "the reveal post carries the host link"
    );
}

// scenario: The album art is posted before the album
#[test]
fn the_album_art_is_posted_before_the_album() {
    // The ZIP cover file is covered by the upload unit tests and the format
    // gate; this proves the Discord order.
    let fixture = completed_pair();
    let png = b"\x89PNG\r\n\x1a\nart";
    swap_engine::upload_album_art(&fixture.db, &fixture.store, EVENT, "cover.png", png, T7)
        .unwrap();
    let zip = swap_engine::reveal_zip(&fixture.db, &fixture.store, EVENT).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&zip)).unwrap();
    let names: Vec<String> = (0..archive.len())
        .map(|index| {
            archive
                .by_index(index)
                .unwrap()
                .name()
                .unwrap()
                .into_owned()
        })
        .collect();
    assert!(
        names.iter().any(|name| name == "album-art.png"),
        "{names:?}"
    );
    assert!(names.iter().any(|name| name == "cover.svg"), "{names:?}");
    let outcome = swap_engine::reveal_delivering(
        &fixture.db,
        &fixture.store,
        EVENT,
        "chan-reveal",
        10 * 1024 * 1024,
        None,
        T8,
    )
    .unwrap();
    let art = outcome.effects.iter().position(|effect| {
        matches!(
            effect,
            Effect::ChannelFile { filename, .. } if filename == "album-art.png"
        )
    });
    let album = outcome.effects.iter().position(|effect| {
        matches!(
            effect,
            Effect::ChannelFile { filename, .. } if filename == "album.zip"
        )
    });
    assert!(art.is_some(), "the art is posted");
    assert!(album.is_some(), "the album is posted");
    assert!(art < album, "the art comes before the album");
    // The art row and blob belong to the event: a delete removes the row and
    // reports the blob as removable.
    let stored = swap_db::AlbumArtRepo::get(fixture.db.conn(), EVENT)
        .unwrap()
        .expect("the art row");
    let report =
        swap_db::delete::delete_event_confirmed(&fixture.db, EVENT, "Test Swap", T9).unwrap();
    assert!(
        report.removable_blobs.contains(&stored.sha256),
        "{:?}",
        report.removable_blobs
    );
    assert!(
        swap_db::AlbumArtRepo::get(fixture.db.conn(), EVENT)
            .unwrap()
            .is_none(),
        "the delete removes the art row"
    );
}

// scenario: An executable is blocked
#[test]
fn an_executable_with_a_module_name_is_refused_and_not_stored() {
    let fixture = Fixture::new(3, 0);
    fixture.lock_and_schedule();
    fixture.start();
    let (user_id, assignment_id, track_code) = fixture.open(0)[0].clone();
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T5,
    )
    .unwrap();
    let before = FileRepo::list_for_track(fixture.db.conn(), EVENT, &track_code)
        .unwrap()
        .len();
    let mut bytes = b"MZ\x90\x00".to_vec();
    bytes.resize(256, 0);
    let refused = submit(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &SubmitRequest {
            event_id: EVENT,
            user_id: &user_id,
            filename: "edit.it",
            bytes: &bytes,
        },
        T6,
    )
    .unwrap_err();
    assert!(
        matches!(refused, EngineError::File(FileError::UnknownType)),
        "{refused:?}"
    );
    assert_eq!(
        FileRepo::list_for_track(fixture.db.conn(), EVENT, &track_code)
            .unwrap()
            .len(),
        before,
        "the app stores no version"
    );
    assert_eq!(
        AssignmentRepo::get(fixture.db.conn(), &assignment_id)
            .unwrap()
            .unwrap()
            .status,
        AssignmentStatus::Claimed
    );
}
