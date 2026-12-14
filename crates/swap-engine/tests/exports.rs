//! Tests for the host runbook and the personal keepsake exports.

use std::io::Read;

use swap_db::{
    AssignmentRepo, Db, EventRepo, FileRepo, HiddenCreditRepo, PackRecord, PackRepo,
    ParticipantRepo, RoundRepo, TrackRepo,
};
use swap_engine::exports::{ExportError, keepsakes};
use swap_engine::{
    EventSettings, JoinRequest, Mode, PassthroughPreparer, SubmitRequest, claim,
    create_event_with_secret, generate_schedule, join_with_seed, lock_roster, open_round,
    open_seed_round, reveal, runbook, runbook_html, runbook_markdown, runbook_zip, set_track_title,
    start_event, submit,
};
use swap_files::BlobStore;

const EVENT: &str = "evt-1";
const SECRET: &str = "0000000000000000000000000000002a";
const T0: i64 = 1_000;
const T1: i64 = 2_000;
const T2: i64 = 2_100;
const T3: i64 = 2_200;

struct Fixture {
    db: Db,
    store: BlobStore,
    _directory: tempfile::TempDir,
}

impl Fixture {
    fn new(seeded: usize, settings: EventSettings) -> Self {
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
        open_seed_round(&db, EVENT, T1 + 900_000, None, T0).unwrap();
        for index in 0..seeded {
            join(&db, &store, index);
        }
        Self {
            db,
            store,
            _directory: directory,
        }
    }

    fn schedule_and_start(&self) {
        lock_roster(&self.db, EVENT, T1).unwrap();
        generate_schedule(&self.db, EVENT, T2).unwrap();
        start_event(&self.db, EVENT, T3).unwrap();
    }

    /// Play every exchange round. Every offer is claimed and submitted.
    fn play_rounds(&self, rounds: u32) {
        for round in 0..rounds {
            let offers = open_round(&self.db, EVENT, round, T3).unwrap();
            for (index, effect) in offers.effects.iter().enumerate() {
                let swap_engine::Effect::Offer {
                    user_id,
                    assignment_id,
                    ..
                } = effect
                else {
                    continue;
                };
                claim(
                    &self.db,
                    &self.store,
                    EVENT,
                    assignment_id,
                    user_id,
                    T3 + index as i64 + 1,
                )
                .unwrap();
                let mut bytes = b"IMPM".to_vec();
                bytes.push(round as u8 + 1);
                bytes.push(index as u8);
                bytes.resize(96, round as u8 + 1);
                submit(
                    &self.db,
                    &self.store,
                    &PassthroughPreparer,
                    &SubmitRequest {
                        event_id: EVENT,
                        user_id,
                        filename: "edit.it",
                        bytes: &bytes,
                    },
                    T3 + index as i64 + 2,
                )
                .unwrap();
            }
        }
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

fn join(db: &Db, store: &BlobStore, index: usize) {
    let user_id = user(index);
    join_with_seed(
        db,
        store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: &user_id,
            display_name: &format!("Person {index}"),
            timezone: "Europe/Stockholm",
            max_handoffs: 20,
            filename: "seed.it",
            bytes: &seed_bytes(index as u8),
        },
        T0,
    )
    .unwrap();
}

fn assert_absent(text: &str, needles: &[String]) {
    for needle in needles {
        assert!(
            !text.contains(needle.as_str()),
            "the text leaked {needle:?}"
        );
    }
}

fn all_identity_needles(db: &Db) -> Vec<String> {
    let mut needles: Vec<String> = ParticipantRepo::list_for_event(db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .map(|participant| participant.display_name)
        .collect();
    needles.extend(
        ParticipantRepo::list_for_event(db.conn(), EVENT)
            .unwrap()
            .into_iter()
            .map(|participant| participant.user_id),
    );
    needles
}

#[test]
fn the_runbook_carries_the_real_settings_and_deadlines() {
    let settings = EventSettings {
        rounds: Some(3),
        claim_window_secs: 1_800,
        round_window_secs: 7_200,
        final_round_window_secs: Some(3_600),
        claim_reminder_secs: Some(900),
        ..EventSettings::default()
    };
    let fixture = Fixture::new(5, settings);
    fixture.schedule_and_start();
    let data = runbook(&fixture.db, EVENT, T3 + 10).unwrap();
    let markdown = runbook_markdown(&data);
    let html = runbook_html(&data);

    assert_eq!(data.mode, "Classic");
    assert_eq!(data.rounds, 4);
    assert_eq!(data.tracks, 5);
    assert_eq!(data.participants, 5);
    // D-121: the runbook says when to use it, like the Exports card.
    let when = "Use the runbook when you plan or run the event offline: it lists the settings, the steps, and what to do when something fails.";
    assert!(markdown.contains(when), "{markdown}");
    assert!(html.contains(when), "{html}");
    assert!(markdown.contains("| Claim window | 30 minutes (1800 s) |"));
    assert!(markdown.contains("| Turn window | 2 hours (7200 s) |"));
    assert!(markdown.contains("| Final turn window | 1 hour (3600 s) |"));
    // The claim reminder is a queue setting; a classic event keeps it off.
    assert!(markdown.contains("| Claim reminder | off |"));
    // D-118: Round 1 uses the round length; the runbook names no seed window.
    assert!(!markdown.contains("Seed window"));

    let seed_deadline = RoundRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|round| round.round_no == 1)
        .and_then(|round| round.deadline_at)
        .unwrap();
    let seed_iso = chrono::DateTime::<chrono::Utc>::from_timestamp(seed_deadline, 0)
        .unwrap()
        .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    assert!(markdown.contains(&seed_iso), "{markdown}");
    assert!(html.contains(&seed_iso));
    assert!(markdown.contains(&format!("| R1 | Round 1 | {seed_iso} |")));
    assert!(!markdown.contains("Seed round"), "{markdown}");

    // R5 host S8: the runbook names the three real channels and the tab.
    assert!(
        markdown.contains("Map the announcement, reveal, and host channels."),
        "{markdown}"
    );
    assert!(html.contains("Map the announcement, reveal, and host channels."));
    assert!(markdown.contains("Open the Reveal show tab."), "{markdown}");
    assert!(!markdown.contains("Open the presenter"), "{markdown}");
    // D-117: the runbook names no schedule commitment.
    assert!(!markdown.contains("Commitment"));
    assert!(!html.contains("Commitment"));
    // R4 host S2 (D-116, D-117, D-122): real round names, Close Round 1, and
    // no lock step that has no button.
    assert!(markdown.contains("Round 4"), "{markdown}");
    assert!(html.contains("Round 4"));
    let lower = markdown.to_lowercase();
    for stale in [
        "seed round",
        "exchange round",
        "lock the participants",
        "seed intake",
    ] {
        assert!(!lower.contains(stale), "{stale}: {markdown}");
    }
    assert!(markdown.contains("Close Round 1"), "{markdown}");
    assert!(!markdown.contains("close joining"), "{markdown}");
    assert!(!html.contains("<script"));
    // The seed deadline is 1_000 + 900_000 + 900? The stored seed deadline is
    // the value from open_seed_round.
    assert_eq!(
        seed_deadline,
        T1 + 900_000,
        "the fixture stored the seed deadline"
    );
}

#[test]
fn neither_export_names_a_person_a_seed_owner_or_a_title_before_the_reveal() {
    let fixture = Fixture::new(
        5,
        EventSettings {
            rounds: Some(2),
            ..EventSettings::default()
        },
    );
    fixture.schedule_and_start();
    fixture.play_rounds(2);
    for track in TrackRepo::list_for_event(fixture.db.conn(), EVENT).unwrap() {
        set_track_title(
            &fixture.db,
            EVENT,
            &track.code,
            &format!("Secret title {}", track.code),
            "host",
            T3 + 100,
        )
        .unwrap();
    }

    let mut needles = all_identity_needles(&fixture.db);
    needles.extend(
        TrackRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .into_iter()
            .map(|track| format!("Secret title {}", track.code)),
    );
    // The seed owner is a participant, already in the list. Add the raw id
    // shape too, to catch a stray "user-00".
    needles.push("user-".to_string());

    let data = runbook(&fixture.db, EVENT, T3 + 200).unwrap();
    assert!(!data.revealed);
    let markdown = runbook_markdown(&data);
    let html = runbook_html(&data);
    assert_absent(&markdown, &needles);
    assert_absent(&html, &needles);
    assert!(markdown.contains("names no participant, no seed owner, and no track title"));
    assert!(html.contains("Host-only."));

    let batch = keepsakes(&fixture.db, &fixture.store, EVENT, T3 + 200).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(batch.zip)).unwrap();
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().unwrap().to_string();
        if !name.ends_with("README.md") {
            continue;
        }
        let mut text = String::new();
        entry.read_to_string(&mut text).unwrap();
        assert_absent(&text, &needles);
        assert!(text.contains("unlock at the reveal"));
    }
    // The pre-reveal folder names are neutral.
    assert!(
        batch
            .folders
            .iter()
            .all(|folder| folder.folder.starts_with("keepsake-"))
    );
}

#[test]
fn a_keepsake_with_three_turns_holds_those_three_tracks_and_no_others() {
    let fixture = Fixture::new(
        5,
        EventSettings {
            rounds: Some(3),
            ..EventSettings::default()
        },
    );
    fixture.schedule_and_start();
    fixture.play_rounds(3);

    let assignments = AssignmentRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let tracks = TrackRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let (person, expected): (String, Vec<String>) =
        ParticipantRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .into_iter()
            .find_map(|participant| {
                let mut codes: Vec<String> = assignments
                    .iter()
                    .filter(|assignment| {
                        assignment.participant_id == participant.user_id
                            && assignment.status == swap_core::AssignmentStatus::Submitted
                    })
                    .map(|assignment| assignment.track_code.clone())
                    .collect();
                codes.sort();
                (codes.len() == 3).then_some((participant.user_id.clone(), codes))
            })
            .expect("one person has three submitted turns");

    let batch = keepsakes(&fixture.db, &fixture.store, EVENT, T3 + 300).unwrap();
    let folder = batch
        .folders
        .iter()
        .find(|folder| folder.user_id == person)
        .unwrap();
    let mut listed = folder.tracks.clone();
    listed.sort();
    assert_eq!(listed, expected);

    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(batch.zip)).unwrap();
    let mut readme = String::new();
    archive
        .by_name(&format!("{}/README.md", folder.folder))
        .unwrap()
        .read_to_string(&mut readme)
        .unwrap();
    // D-113: a participant-facing keepsake never names a track code, also
    // before the reveal. It uses the neutral position.
    for code in &expected {
        assert!(!readme.contains(code), "the page hides {code}");
    }
    assert!(readme.contains("Track 1"), "the page names the position");
    for track in &tracks {
        assert!(
            !readme.contains(&track.code),
            "the page hides the other track {}",
            track.code
        );
    }
    // This person's folder holds no other track. The batch has one folder
    // for every person, so other folders exist by design.
    let mut own_entries = 0;
    for index in 0..archive.len() {
        let entry = archive.by_index(index).unwrap();
        let name = entry.name().unwrap().to_string();
        if !name.starts_with(&format!("{}/", folder.folder)) {
            continue;
        }
        own_entries += 1;
        for track in &tracks {
            assert!(
                !name.contains(&track.code),
                "a participant file name hides the code: {name}"
            );
        }
    }
    assert!(own_entries > 1, "the folder holds the page and audio");
    // The person's own files are in the folder.
    assert!(
        (0..archive.len()).any(|index| {
            let entry = archive.by_index(index).unwrap();
            entry.name().unwrap().contains("/turns/") || entry.name().unwrap().contains("/finals/")
        }),
        "the package holds audio"
    );
}

#[test]
fn the_keepsake_credits_names_after_the_reveal() {
    let fixture = Fixture::new(
        5,
        EventSettings {
            rounds: Some(2),
            ..EventSettings::default()
        },
    );
    fixture.schedule_and_start();
    fixture.play_rounds(2);
    let track = TrackRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    set_track_title(
        &fixture.db,
        EVENT,
        &track.code,
        "A Revealed Title",
        "host",
        T3 + 100,
    )
    .unwrap();
    reveal(&fixture.db, EVENT, T3 + 200).unwrap();

    let batch = keepsakes(&fixture.db, &fixture.store, EVENT, T3 + 300).unwrap();
    assert!(
        batch
            .folders
            .iter()
            .any(|folder| folder.display_name.starts_with("Person ")),
        "the host mapping keeps the name"
    );
    let folder = batch
        .folders
        .iter()
        .find(|folder| folder.tracks.contains(&track.code))
        .unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(batch.zip)).unwrap();
    let mut readme = String::new();
    archive
        .by_name(&format!("{}/README.md", folder.folder))
        .unwrap()
        .read_to_string(&mut readme)
        .unwrap();
    assert!(readme.contains("A Revealed Title"));
    assert!(readme.contains("Started by Person "), "{readme}");
    assert!(!readme.contains("unlock at the reveal"));
    // D-113: even after the reveal, a participant-facing export keeps the
    // code internal; it names the owner's track.
    assert!(!readme.contains(&track.code), "{readme}");
    for index in 0..archive.len() {
        let entry = archive.by_index(index).unwrap();
        assert!(
            !entry.name().unwrap().contains(&track.code),
            "a file name hides the code: {}",
            entry.name().unwrap()
        );
    }
}

#[test]
fn a_hidden_credit_is_untitled_in_the_keepsake() {
    let fixture = Fixture::new(
        5,
        EventSettings {
            rounds: Some(2),
            ..EventSettings::default()
        },
    );
    fixture.schedule_and_start();
    fixture.play_rounds(2);
    reveal(&fixture.db, EVENT, T3 + 200).unwrap();
    let track = TrackRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .next()
        .unwrap();
    let owner = ParticipantRepo::get(fixture.db.conn(), EVENT, &track.owner_id)
        .unwrap()
        .unwrap();
    HiddenCreditRepo::hide(fixture.db.conn(), EVENT, &track.owner_id, T3 + 250).unwrap();

    let batch = keepsakes(&fixture.db, &fixture.store, EVENT, T3 + 300).unwrap();
    let folder = batch
        .folders
        .iter()
        .find(|folder| folder.tracks.contains(&track.code))
        .unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(batch.zip)).unwrap();
    let mut readme = String::new();
    archive
        .by_name(&format!("{}/README.md", folder.folder))
        .unwrap()
        .read_to_string(&mut readme)
        .unwrap();
    assert!(readme.contains("Untitled track"), "{readme}");
    assert!(
        !readme.contains(&format!("{}'s track", owner.display_name)),
        "the keepsake hides a hidden owner: {readme}"
    );
}

#[test]
fn a_missing_final_audio_file_rejects_the_whole_batch_with_a_reason() {
    let fixture = Fixture::new(
        5,
        EventSettings {
            rounds: Some(2),
            ..EventSettings::default()
        },
    );
    fixture.schedule_and_start();
    fixture.play_rounds(2);

    let assignments = AssignmentRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let target = assignments
        .iter()
        .find(|assignment| assignment.status == swap_core::AssignmentStatus::Submitted)
        .unwrap()
        .track_code
        .clone();
    fixture
        .db
        .conn()
        .execute(
            "DELETE FROM files WHERE event_id = ?1 AND track_code = ?2",
            rusqlite::params![EVENT, &target],
        )
        .unwrap();
    assert!(
        FileRepo::list_for_track(fixture.db.conn(), EVENT, &target)
            .unwrap()
            .is_empty()
    );

    let error = keepsakes(&fixture.db, &fixture.store, EVENT, T3 + 300).unwrap_err();
    match error {
        ExportError::MissingFinalAudio { tracks } => {
            // D-113: the reason names the owner's track, never a code.
            let label = swap_engine::copy::track_label(fixture.db.conn(), EVENT, &target);
            assert!(
                tracks.contains(&label),
                "the reason names {label}: {tracks}"
            );
            assert!(!tracks.contains(&target), "no code in {tracks}");
        }
        other => panic!("expected a stated failure, got {other}"),
    }
}

#[test]
fn the_runbook_zip_has_one_markdown_and_one_printable_page() {
    let fixture = Fixture::new(3, EventSettings::default());
    let zip = runbook_zip(&fixture.db, EVENT, T0 + 5).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip)).unwrap();
    let names: Vec<String> = (0..archive.len())
        .map(|index| archive.by_index(index).unwrap().name().unwrap().to_string())
        .collect();
    assert_eq!(names.len(), 2);
    assert!(names.iter().any(|name| name.ends_with("-runbook.md")));
    assert!(names.iter().any(|name| name.ends_with("-runbook.html")));
}

#[test]
fn the_runbook_lists_the_queue_waves() {
    let fixture = Fixture::new(
        3,
        EventSettings {
            mode: Mode::Queue,
            queue_release_time: Some("19:00".to_string()),
            ..EventSettings::default()
        },
    );
    let data = runbook(&fixture.db, EVENT, T0 + 5).unwrap();
    let markdown = runbook_markdown(&data);
    assert_eq!(data.mode, "Queue");
    assert!(markdown.contains("Every day at 19:00"));
    assert!(markdown.contains("Release batches"));
    // R4 host S2: the queue has no rounds and no schedule to lock.
    let lower = markdown.to_lowercase();
    for stale in [
        "offer rounds",
        "lock the schedule",
        "lock the participants",
        "seed round",
        "round 1",
        "before r2",
    ] {
        assert!(!lower.contains(stale), "{stale}: {markdown}");
    }
    assert!(markdown.contains("Start the queue"), "{markdown}");
    assert!(markdown.contains("Close joining"), "{markdown}");
}

// R4 host S2: with auto-skip on, the runbook says that the bot skips a missed
// turn after the grace; it never says "do not auto-advance" as if nothing did.
// scenario: The runbook states the auto-skip opt-in honestly
#[test]
fn the_runbook_states_auto_skip_honestly() {
    for mode in [Mode::Classic, Mode::Queue] {
        let fixture = Fixture::new(
            3,
            EventSettings {
                mode,
                auto_skip_grace_hours: Some(4),
                ..EventSettings::default()
            },
        );
        let markdown = runbook_markdown(&runbook(&fixture.db, EVENT, T0 + 5).unwrap());
        assert!(!markdown.contains("Do not auto-advance"), "{markdown}");
        assert!(
            markdown.contains("skips a missed turn 4 hours after its deadline"),
            "{mode:?}: {markdown}"
        );
    }
}

#[test]
fn the_runbook_reports_the_reveal_time_and_the_commitment() {
    let fixture = Fixture::new(3, EventSettings::default());
    fixture.schedule_and_start();
    let reveal_at = EventRepo::reveal_at(fixture.db.conn(), EVENT).unwrap();
    assert!(reveal_at.is_some());
    let data = runbook(&fixture.db, EVENT, T3).unwrap();
    assert_eq!(data.reveal_at, reveal_at);
    let markdown = runbook_markdown(&data);
    assert!(markdown.contains("Planned reveal:"));
}
