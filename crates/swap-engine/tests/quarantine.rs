//! Tests for quarantining a delivered version (MSW-127).
//!
//! The host takes one version out of the chain. The track falls back to its
//! previous good version, the reveal package and the keepsakes leave the
//! version out, the holder gets one DM, and the host can undo it.

use std::io::Read;

use swap_db::{
    AuditRepo, Db, DeliveryRepo, FileRepo, PackRecord, PackRepo, QuarantineRepo, TrackRepo,
};
use swap_engine::exports::keepsakes;
use swap_engine::{
    Effect, EventSettings, JoinRequest, PassthroughPreparer, SubmitRequest, claim,
    create_event_with_secret, generate_schedule, join_with_seed, lock_roster, open_round,
    open_seed_round, quarantine, quarantine_preview, reveal_package, reveal_zip, start_event,
    submit, unquarantine,
};
use swap_files::BlobStore;

const EVENT: &str = "evt-1";
const SECRET: &str = "0000000000000000000000000000002a";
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
                let Effect::Offer {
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
                    T4 + index as i64 + 1,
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
                    T4 + index as i64 + 2,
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

/// The track that the third version belongs to, with the version rows.
fn track_with_three_versions(fixture: &Fixture) -> (String, Vec<swap_db::FileRecord>) {
    for track in TrackRepo::list_for_event(fixture.db.conn(), EVENT).unwrap() {
        let files = FileRepo::list_for_track(fixture.db.conn(), EVENT, &track.code).unwrap();
        if files.len() == 3 {
            return (track.code, files);
        }
    }
    panic!("no track has three versions");
}

/// The quarantine DM rows for one person, read from the outbox.
fn quarantine_dms(fixture: &Fixture, holder: &str) -> usize {
    DeliveryRepo::pending_of_kind(fixture.db.conn(), "dm", 200)
        .unwrap()
        .iter()
        .filter(|row| row.recipient_id.as_deref() == Some(holder))
        .filter(|row| {
            String::from_utf8_lossy(&row.payload).contains("removed your version from the album")
        })
        .count()
}

// proposed scenario (MSW-127): Quarantine a version and the previous version becomes current
#[test]
fn the_second_version_leaves_the_chain_and_the_first_becomes_current() {
    let fixture = Fixture::new(
        4,
        EventSettings {
            rounds: Some(2),
            ..EventSettings::default()
        },
    );
    fixture.schedule_and_start();
    fixture.play_rounds(2);
    let (track, files) = track_with_three_versions(&fixture);
    let third = files[2].clone();
    let second = files[1].clone();
    let third_bytes = fixture.store.read(&third.sha256).unwrap();

    let preview = quarantine_preview(&fixture.db, EVENT, &track, 3).unwrap();
    assert_eq!(preview.basis_before, Some(3));
    assert_eq!(preview.basis_after, Some(2));
    assert!(!preview.becomes_hole);
    assert_eq!(preview.holder_id, third.holder_id);
    assert!(
        preview
            .consequence
            .contains("Version 2 becomes the current basis")
    );

    let outcome = quarantine(&fixture.db, EVENT, &track, 3, "wrong file", T4 + 100).unwrap();
    assert_eq!(outcome.basis, Some(2));
    assert_eq!(outcome.empty_round, None);

    let live = FileRepo::list_live_for_track(fixture.db.conn(), EVENT, &track).unwrap();
    assert_eq!(
        live.last().map(|file| file.version),
        Some(2),
        "the previous good version is the current basis"
    );
    assert_eq!(live.last().unwrap().sha256, second.sha256);

    let package = reveal_package(&fixture.db, EVENT).unwrap();
    let album = package
        .album
        .iter()
        .find(|row| row.track_code == track)
        .unwrap();
    assert!(
        album.versions.iter().all(|version| version.version != 3),
        "the reveal package leaves the quarantined version out"
    );
    assert!(
        album
            .versions
            .iter()
            .any(|version| version.version == 2 && version.final_version),
        "the previous version is the final one in the reveal"
    );

    let zip = reveal_zip(&fixture.db, &fixture.store, EVENT).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip)).unwrap();
    let mut found_third = false;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        if bytes == third_bytes {
            found_third = true;
        }
    }
    assert!(!found_third, "the album ZIP leaves the version out");
}

// proposed scenario (MSW-127): Quarantine the only version and the track becomes empty
#[test]
fn the_only_version_leaves_the_track_empty_for_its_round() {
    let fixture = Fixture::new(3, EventSettings::default());
    fixture.schedule_and_start();
    let seed_track = TrackRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|track| {
            FileRepo::list_for_track(fixture.db.conn(), EVENT, &track.code)
                .unwrap()
                .len()
                == 1
        })
        .unwrap();

    let preview = quarantine_preview(&fixture.db, EVENT, &seed_track.code, 1).unwrap();
    assert_eq!(preview.basis_before, Some(1));
    assert_eq!(preview.basis_after, None);
    assert!(preview.becomes_hole);
    assert_eq!(preview.empty_round, Some(1));
    assert!(
        preview
            .consequence
            .contains("No previous version: this track becomes empty in round 1")
    );

    let outcome = quarantine(&fixture.db, EVENT, &seed_track.code, 1, "policy", T4).unwrap();
    assert_eq!(outcome.basis, None);
    assert_eq!(outcome.empty_round, Some(1));
    assert!(
        FileRepo::list_live_for_track(fixture.db.conn(), EVENT, &seed_track.code)
            .unwrap()
            .is_empty(),
        "the track has no live version"
    );

    let package = reveal_package(&fixture.db, EVENT).unwrap();
    let album = package
        .album
        .iter()
        .find(|row| row.track_code == seed_track.code)
        .unwrap();
    assert!(album.versions.is_empty(), "the empty track has no version");

    let zip = reveal_zip(&fixture.db, &fixture.store, EVENT).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip)).unwrap();
    for index in 0..archive.len() {
        let entry = archive.by_index(index).unwrap();
        let name = entry.name().unwrap_or_default().to_string();
        assert!(
            !name.contains(&seed_track.code),
            "the empty track has no file in the album ZIP"
        );
    }
}

// proposed scenario (MSW-127): The holder hears about the quarantine once
#[test]
fn the_holder_gets_exactly_one_dm() {
    let fixture = Fixture::new(
        4,
        EventSettings {
            rounds: Some(2),
            ..EventSettings::default()
        },
    );
    fixture.schedule_and_start();
    fixture.play_rounds(2);
    let (track, files) = track_with_three_versions(&fixture);
    let holder = files[2].holder_id.clone();
    assert_eq!(quarantine_dms(&fixture, &holder), 0);

    quarantine(&fixture.db, EVENT, &track, 3, "author request", T4 + 100).unwrap();
    assert_eq!(quarantine_dms(&fixture, &holder), 1);

    // A second press changes nothing and sends nothing.
    let error = quarantine(&fixture.db, EVENT, &track, 3, "other", T4 + 200).unwrap_err();
    assert!(matches!(error, swap_engine::EngineError::QuarantineAlready));
    // A release and a second quarantine keep the one receipt.
    unquarantine(&fixture.db, EVENT, &track, 3, T4 + 300).unwrap();
    quarantine(&fixture.db, EVENT, &track, 3, "other", T4 + 400).unwrap();
    assert_eq!(
        quarantine_dms(&fixture, &holder),
        1,
        "the person is told once"
    );
}

// proposed scenario (MSW-127): Unquarantine restores the version and the audit keeps both
#[test]
fn unquarantine_restores_the_version_and_the_audit_keeps_both() {
    let fixture = Fixture::new(
        4,
        EventSettings {
            rounds: Some(2),
            ..EventSettings::default()
        },
    );
    fixture.schedule_and_start();
    fixture.play_rounds(2);
    let (track, files) = track_with_three_versions(&fixture);
    let third = files[2].clone();

    quarantine(&fixture.db, EVENT, &track, 3, "policy", T4 + 100).unwrap();
    let restored = unquarantine(&fixture.db, EVENT, &track, 3, T4 + 200).unwrap();
    assert_eq!(restored.basis, Some(3));

    let live = FileRepo::list_live_for_track(fixture.db.conn(), EVENT, &track).unwrap();
    assert_eq!(live.len(), 3, "the version is back in the chain");
    assert_eq!(live.last().unwrap().sha256, third.sha256);
    assert!(
        fixture.store.read(&third.sha256).is_ok(),
        "the bytes were never deleted"
    );

    let audit = AuditRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let quarantined = audit
        .iter()
        .find(|entry| entry.action == "Track quarantined")
        .expect("the quarantine is audited");
    let detail: serde_json::Value = serde_json::from_str(&quarantined.detail_json).unwrap();
    assert_eq!(detail["trackCode"], serde_json::json!(track));
    assert_eq!(detail["version"], serde_json::json!(3));
    assert_eq!(detail["reason"], serde_json::json!("policy"));
    assert_eq!(quarantined.actor, "Host");
    assert!(
        audit
            .iter()
            .any(|entry| entry.action == "Track unquarantined")
    );

    let error = unquarantine(&fixture.db, EVENT, &track, 3, T4 + 300).unwrap_err();
    assert!(matches!(
        error,
        swap_engine::EngineError::QuarantineNotActive
    ));
    assert!(
        QuarantineRepo::get(fixture.db.conn(), EVENT, &track, 3)
            .unwrap()
            .unwrap()
            .released_at
            .is_some()
    );
}

// proposed scenario (MSW-127): The keepsakes leave a quarantined version out
#[test]
fn the_keepsakes_leave_the_quarantined_version_out() {
    let fixture = Fixture::new(
        4,
        EventSettings {
            rounds: Some(2),
            ..EventSettings::default()
        },
    );
    fixture.schedule_and_start();
    fixture.play_rounds(2);
    let (track, files) = track_with_three_versions(&fixture);
    let third = files[2].clone();
    let second = files[1].clone();
    let third_bytes = fixture.store.read(&third.sha256).unwrap();
    let second_bytes = fixture.store.read(&second.sha256).unwrap();

    quarantine(&fixture.db, EVENT, &track, 3, "wrong file", T4 + 100).unwrap();

    let batch = keepsakes(&fixture.db, &fixture.store, EVENT, T4 + 200).unwrap();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(batch.zip)).unwrap();
    let mut found_third = false;
    let mut found_second = false;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        if bytes == third_bytes {
            found_third = true;
        }
        if bytes == second_bytes {
            found_second = true;
        }
    }
    assert!(!found_third, "the keepsakes leave the version out");
    assert!(found_second, "the previous version is the final file");
    assert!(
        batch
            .folders
            .iter()
            .all(|folder| folder.user_id != third.holder_id || !folder.tracks.contains(&track)),
        "the holder keeps no turn for the quarantined version"
    );
}

// proposed scenario (MSW-127): A quarantined version never reaches the next holder
#[test]
fn a_queued_copy_of_the_version_is_cancelled() {
    let fixture = Fixture::new(
        4,
        EventSettings {
            rounds: Some(3),
            ..EventSettings::default()
        },
    );
    fixture.schedule_and_start();
    fixture.play_rounds(2);
    let (track, files) = track_with_three_versions(&fixture);
    let third = files[2].clone();

    let offers = open_round(&fixture.db, EVENT, 2, T4 + 500).unwrap();
    let (user_id, assignment_id) = offers
        .effects
        .iter()
        .find_map(|effect| match effect {
            Effect::Offer {
                user_id,
                assignment_id,
                track_code,
                ..
            } if track_code == &track => Some((user_id.clone(), assignment_id.clone())),
            _ => None,
        })
        .expect("the track is offered in round 3");
    claim(
        &fixture.db,
        &fixture.store,
        EVENT,
        &assignment_id,
        &user_id,
        T4 + 600,
    )
    .unwrap();

    let queued = |sha: &str| {
        DeliveryRepo::pending_of_kind(fixture.db.conn(), "file", 200)
            .unwrap()
            .iter()
            .filter(|row| String::from_utf8_lossy(&row.payload).contains(sha))
            .count()
    };
    assert_eq!(queued(&third.sha256), 1, "the copy waits in the queue");

    quarantine(&fixture.db, EVENT, &track, 3, "wrong file", T4 + 700).unwrap();
    assert_eq!(queued(&third.sha256), 0, "the queued copy is cancelled");
}

// proposed scenario (MSW-127): An empty track does not stop the keepsake export
#[test]
fn an_empty_track_does_not_stop_the_keepsake_export() {
    let fixture = Fixture::new(3, EventSettings::default());
    fixture.schedule_and_start();
    let seed_track = TrackRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .find(|track| {
            FileRepo::list_for_track(fixture.db.conn(), EVENT, &track.code)
                .unwrap()
                .len()
                == 1
        })
        .unwrap();
    quarantine(&fixture.db, EVENT, &seed_track.code, 1, "policy", T4).unwrap();

    // No exchange turn was submitted yet, so the batch is empty but it builds.
    let batch = keepsakes(&fixture.db, &fixture.store, EVENT, T4 + 100).unwrap();
    assert!(batch.folders.is_empty());
}
