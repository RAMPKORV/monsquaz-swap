//! MSW-203: the pack upload names its cause. Each refusal has its own engine
//! error so the host can show one sentence and a stable code.

use std::io::{Cursor, Write};

use swap_db::{Db, DeliveryRepo, PackRepo};
use swap_engine::{
    EngineError, EventSettings, PendingDelivery, create_event_with_secret, open_seed_round,
    upload_pack,
};
use swap_files::{BlobStore, FileError};

const EVENT: &str = "evt-pack";
const SECRET: &str = "0000000000000000000000000000002a";
const T0: i64 = 1_000;
const T1: i64 = 2_000;

struct Fixture {
    db: Db,
    store: BlobStore,
    _directory: tempfile::TempDir,
}

fn pack_fixture() -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    let settings = EventSettings::default();
    create_event_with_secret(&db, EVENT, "Pack Upload", 42, &settings, Some(SECRET), T0).unwrap();
    Fixture {
        db,
        store,
        _directory: directory,
    }
}

fn zip_of(files: &[&str]) -> Vec<u8> {
    let mut cursor = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for name in files {
            writer.start_file(*name, options).unwrap();
            writer.write_all(b"sample").unwrap();
        }
        writer.finish().unwrap();
    }
    cursor.into_inner()
}
// scenario: A starter pack that is too large names its size and the limit

#[test]
fn a_pack_that_is_too_large_reports_the_size_and_the_limit() {
    let fixture = pack_fixture();
    let bytes = vec![0u8; swap_files::DEFAULT_MAX_SIZE as usize + 1];
    let error =
        upload_pack(&fixture.db, &fixture.store, EVENT, "pack.zip", &bytes, T0).unwrap_err();
    assert!(
        matches!(
            &error,
            EngineError::File(FileError::TooLarge {
                size,
                max
            }) if *size == swap_files::DEFAULT_MAX_SIZE + 1 && *max == swap_files::DEFAULT_MAX_SIZE
        ),
        "{error}"
    );
}
// scenario: A starter pack of the wrong kind names the accepted kinds

#[test]
fn a_file_that_cannot_be_a_pack_is_refused() {
    let fixture = pack_fixture();
    assert!(matches!(
        upload_pack(&fixture.db, &fixture.store, EVENT, "notes.txt", b"hello", T0),
        Err(EngineError::PackTypeRejected { extension }) if extension == "txt"
    ));
}
// D-117: a zip with no module is a samples pack; it keeps the file types.
#[test]
fn a_zip_without_a_module_is_a_samples_pack() {
    let fixture = pack_fixture();
    let bytes = zip_of(&["kick.wav", "snare.wav"]);
    let outcome = upload_pack(&fixture.db, &fixture.store, EVENT, "pack.zip", &bytes, T0)
        .expect("a samples zip is a pack");
    assert_eq!(outcome.track_format, None);
}
// scenario: A template pack zip holds one module format

#[test]
fn a_template_zip_with_two_module_formats_is_refused() {
    let fixture = pack_fixture();
    let bytes = zip_of(&["song.mod", "song.xm", "kick.wav"]);
    assert!(matches!(
        upload_pack(&fixture.db, &fixture.store, EVENT, "pack.zip", &bytes, T0),
        Err(EngineError::PackTwoFormats { first, second })
            if first == "mod" && second == "xm"
    ));
}

// scenario: The pack stays locked after the seed round opens
#[test]
fn a_locked_pack_is_refused_with_the_lock_time() {
    let fixture = pack_fixture();
    let pack = zip_of(&["song.mod"]);
    upload_pack(&fixture.db, &fixture.store, EVENT, "pack.zip", &pack, T0).unwrap();
    let opened = open_seed_round(&fixture.db, EVENT, T0 + 100_000, None, T0).unwrap();
    assert!(opened.pack_id.is_some());
    let locked_at = PackRepo::get_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .unwrap()
        .locked_at
        .expect("the opened seed round locks the pack");
    assert!(matches!(
        upload_pack(&fixture.db, &fixture.store, EVENT, "pack.zip", &pack, T1),
        Err(EngineError::PackLocked { locked_at: at }) if at == locked_at
    ));
}
// scenario: The starter pack is posted in the announcement channel
#[test]
fn the_starter_pack_is_posted_in_the_announcement_channel() {
    let fixture = pack_fixture();
    let pack = zip_of(&["song.mod"]);
    upload_pack(&fixture.db, &fixture.store, EVENT, "pack.zip", &pack, T0).unwrap();
    open_seed_round(&fixture.db, EVENT, T0 + 100_000, Some("announce-1"), T0).unwrap();
    let pending = DeliveryRepo::pending_of_kind(fixture.db.conn(), "channel_pack", 10).unwrap();
    assert_eq!(pending.len(), 1, "one public pack post");
    match PendingDelivery::decode(&pending[0].payload).unwrap() {
        PendingDelivery::ChannelPack {
            channel_id,
            filename,
            content,
            ..
        } => {
            assert_eq!(channel_id, "announce-1");
            assert_eq!(filename, "pack.zip");
            assert!(content.contains("Starter pack pack.zip"), "{content}");
            assert!(content.contains("/swap join"), "{content}");
        }
        other => panic!("expected a channel pack, got {other:?}"),
    }
}

#[test]
fn a_pack_upload_after_the_seed_round_opens_is_refused() {
    let fixture = pack_fixture();
    open_seed_round(&fixture.db, EVENT, T0 + 100_000, None, T0).unwrap();
    assert!(matches!(
        upload_pack(&fixture.db, &fixture.store, EVENT, "song.mod", b"IMPM", T1),
        Err(EngineError::PackSeedRoundOpen)
    ));
}
// scenario: An empty pack file is refused

#[test]
fn an_empty_pack_file_is_refused() {
    let fixture = pack_fixture();
    assert!(matches!(
        upload_pack(&fixture.db, &fixture.store, EVENT, "pack.zip", b"", T0),
        Err(EngineError::File(FileError::Empty))
    ));
}

// D-117: one pack kind list. A samples zip, an audio reference, and a module
// are all a pack.
#[test]
fn every_pack_kind_is_one_pack() {
    for (filename, bytes) in [
        ("pack.zip", zip_of(&["kick.wav"])),
        ("reference.mp3", b"ID3reference".to_vec()),
        ("song.mod", b"M.K.".to_vec()),
    ] {
        let fixture = pack_fixture();
        upload_pack(&fixture.db, &fixture.store, EVENT, filename, &bytes, T0)
            .unwrap_or_else(|error| panic!("{filename}: {error}"));
    }
}

// scenario: An unreadable pack zip is refused
#[test]
fn a_zip_that_cannot_be_opened_is_refused_and_not_stored() {
    let fixture = pack_fixture();
    let refused = upload_pack(
        &fixture.db,
        &fixture.store,
        EVENT,
        "pack.zip",
        b"PK\x03\x04 this is not a whole zip",
        T0,
    );
    assert!(
        matches!(refused, Err(EngineError::PackZipUnreadable)),
        "{refused:?}"
    );
    assert!(
        PackRepo::get_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .is_none()
    );
}
