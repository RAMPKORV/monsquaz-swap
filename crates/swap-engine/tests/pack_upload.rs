//! MSW-203: the pack upload names its cause. Each refusal has its own engine
//! error so the host can show one sentence and a stable code.

use std::io::{Cursor, Write};

use swap_db::{Db, PackRepo};
use swap_engine::{
    EngineError, EventSettings, create_event_with_secret, open_seed_round, upload_pack,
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

fn pack_fixture(pack_type: &str, pack_required: Option<bool>) -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    let settings = EventSettings {
        pack_type: Some(pack_type.to_string()),
        pack_required,
        ..EventSettings::default()
    };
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
    let fixture = pack_fixture("Module template + samples", None);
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
fn a_pack_that_the_pack_type_does_not_take_is_refused() {
    let fixture = pack_fixture("Module template + samples", None);
    assert!(matches!(
        upload_pack(&fixture.db, &fixture.store, EVENT, "song.wav", b"RIFF", T0),
        Err(EngineError::PackTypeRejected { extension }) if extension == "wav"
    ));
    let reference = pack_fixture("Reference track", None);
    assert!(matches!(
        upload_pack(
            &reference.db,
            &reference.store,
            EVENT,
            "pack.zip",
            b"PK\x03\x04",
            T0
        ),
        Err(EngineError::PackTypeRejected { extension }) if extension == "zip"
    ));
}
// scenario: A template pack zip needs one module

#[test]
fn a_template_zip_without_a_module_is_refused() {
    let fixture = pack_fixture("Module template + samples", None);
    let bytes = zip_of(&["kick.wav", "snare.wav"]);
    assert!(matches!(
        upload_pack(&fixture.db, &fixture.store, EVENT, "pack.zip", &bytes, T0),
        Err(EngineError::PackNoModule)
    ));
}
// scenario: A template pack zip holds one module format

#[test]
fn a_template_zip_with_two_module_formats_is_refused() {
    let fixture = pack_fixture("Module template + samples", None);
    let bytes = zip_of(&["song.mod", "song.xm", "kick.wav"]);
    assert!(matches!(
        upload_pack(&fixture.db, &fixture.store, EVENT, "pack.zip", &bytes, T0),
        Err(EngineError::PackTwoFormats { first, second })
            if first == "mod" && second == "xm"
    ));
}

#[test]
fn a_locked_pack_is_refused_with_the_lock_time() {
    let fixture = pack_fixture("Module template + samples", None);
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
// scenario: The pack stays locked after the seed round opens

#[test]
fn a_pack_upload_after_the_seed_round_opens_is_refused() {
    let fixture = pack_fixture("Module template + samples", Some(false));
    open_seed_round(&fixture.db, EVENT, T0 + 100_000, None, T0).unwrap();
    assert!(matches!(
        upload_pack(&fixture.db, &fixture.store, EVENT, "song.mod", b"IMPM", T1),
        Err(EngineError::PackSeedRoundOpen)
    ));
}
// scenario: An empty pack file is refused

#[test]
fn an_empty_pack_file_is_refused() {
    let fixture = pack_fixture("Module template + samples", None);
    assert!(matches!(
        upload_pack(&fixture.db, &fixture.store, EVENT, "pack.zip", b"", T0),
        Err(EngineError::File(FileError::Empty))
    ));
}

#[test]
fn the_accepted_pack_kinds_match_the_pack_type() {
    let samples = pack_fixture("Samples only", None);
    let pack = zip_of(&["kick.wav"]);
    upload_pack(&samples.db, &samples.store, EVENT, "pack.zip", &pack, T0).unwrap();

    let reference = pack_fixture("Reference track", None);
    upload_pack(
        &reference.db,
        &reference.store,
        EVENT,
        "reference.mp3",
        b"ID3reference",
        T0,
    )
    .unwrap();

    let template = pack_fixture("Module template + samples", None);
    upload_pack(
        &template.db,
        &template.store,
        EVENT,
        "song.mod",
        b"M.K.",
        T0,
    )
    .unwrap();
}
