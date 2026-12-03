//! D-087: the starter pack sets the track format; setup asks for no file types.

use swap_db::{Db, EventRepo, MetaRepo};
use swap_engine::{
    EngineError, EventSettings, JoinRequest, PassthroughPreparer, create_event_with_secret,
    join_with_seed, open_seed_round, upload_pack,
};
use swap_files::BlobStore;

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

fn event() -> (Db, BlobStore, tempfile::TempDir) {
    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    let settings = EventSettings::default();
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

#[test]
fn a_template_starter_file_sets_the_track_format() {
    let (db, store, _directory) = event();
    let outcome = upload_pack(&db, &store, EVENT, "start.it", &it_bytes(), T0).unwrap();
    assert_eq!(outcome.track_format.as_deref(), Some("it"));
    assert_eq!(settings(&db).track_format.as_deref(), Some("it"));
}

// scenario: A seed in another format is refused with the track format

#[test]
fn a_seed_in_another_format_is_refused_with_the_track_format() {
    let (db, store, _directory) = event();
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
fn changing_the_pack_before_the_seed_round_changes_the_rule() {
    let (db, store, _directory) = event();
    upload_pack(&db, &store, EVENT, "start.it", &it_bytes(), T0).unwrap();
    upload_pack(&db, &store, EVENT, "start.xm", &xm_bytes(), T0 + 1).unwrap();
    assert_eq!(settings(&db).track_format.as_deref(), Some("xm"));
    open_seed_round(&db, EVENT, T0 + 1_000_000, None, T0).unwrap();
    assert!(matches!(
        seed(&db, &store, "seed.it", &it_bytes()),
        Err(EngineError::WrongTrackFormat { required, submitted })
            if required == "xm" && submitted == "it"
    ));
    seed(&db, &store, "seed.xm", &xm_bytes()).unwrap();
}

#[test]
fn a_samples_only_pack_keeps_the_saved_file_types() {
    let (db, store, _directory) = event();
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        writer
            .start_file("kick.wav", zip::write::SimpleFileOptions::default())
            .unwrap();
        std::io::Write::write_all(&mut writer, b"RIFF").unwrap();
        writer.finish().unwrap();
    }
    let zip = cursor.into_inner();
    let outcome = upload_pack(&db, &store, EVENT, "samples.zip", &zip, T0).unwrap();
    assert_eq!(outcome.track_format, None);
    assert_eq!(settings(&db).track_format, None);
    assert_eq!(
        settings(&db).track_extensions(),
        vec![
            "it", "mptm", "xm", "mod", "s3m", "mtm", "669", "wav", "flac", "mp3"
        ]
    );
}
