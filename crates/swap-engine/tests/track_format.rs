//! D-087: the starter file sets the track format; setup asks for no file types.

use swap_db::{Db, EventRepo, MetaRepo};
use swap_engine::{
    EngineError, EventSettings, JoinRequest, PassthroughPreparer, create_event_with_secret,
    join_with_seed, open_seed_round, upload_pack,
};
use swap_files::{BlobStore, FileError};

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

fn event(pack_type: &str) -> (Db, BlobStore, tempfile::TempDir) {
    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    let settings = EventSettings {
        pack_type: Some(pack_type.to_string()),
        track_format: Some("xm".to_string()),
        ..EventSettings::default()
    };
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

// TODO(scenario, after approval): The template starter file sets the track format
#[test]
fn a_template_starter_file_sets_the_track_format() {
    let (db, store, _directory) = event("Module template + samples");
    let outcome = upload_pack(&db, &store, EVENT, "start.it", &it_bytes(), T0).unwrap();
    assert_eq!(outcome.track_format.as_deref(), Some("it"));
    assert_eq!(settings(&db).track_format.as_deref(), Some("it"));
}

// TODO(scenario, after approval): A starter pack without a module template is refused
#[test]
fn a_template_starter_pack_without_a_module_is_refused() {
    let (db, store, _directory) = event("Module template + samples");
    let error = upload_pack(&db, &store, EVENT, "start.wav", b"RIFF\0\0\0\0WAVE", T0).unwrap_err();
    assert!(matches!(error, EngineError::File(FileError::NoTemplate)));
    assert_eq!(settings(&db).track_format.as_deref(), Some("xm"));
}

#[test]
fn a_samples_only_pack_keeps_the_chosen_format() {
    let (db, store, _directory) = event("Samples only");
    let outcome = upload_pack(&db, &store, EVENT, "samples.zip", b"PK\x05\x06", T0).unwrap();
    assert_eq!(outcome.track_format, None);
    assert_eq!(settings(&db).track_format.as_deref(), Some("xm"));
}

// TODO(scenario, after approval): A seed in another format is refused with the track format
#[test]
fn a_seed_in_another_format_is_refused_with_the_track_format() {
    let (db, store, _directory) = event("Module template + samples");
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

// TODO(scenario, after approval): The Round 1 post names the track format
#[test]
fn the_round_one_post_names_the_track_format() {
    let (db, store, _directory) = event("Module template + samples");
    upload_pack(&db, &store, EVENT, "start.it", &it_bytes(), T0).unwrap();
    let outcome = open_seed_round(&db, EVENT, T0 + 1_000_000, Some("chan"), T0).unwrap();
    let post = outcome
        .effects
        .iter()
        .find_map(|effect| match effect {
            swap_engine::Effect::Channel { content, .. } => Some(content.clone()),
            _ => None,
        })
        .unwrap();
    assert!(post.contains("as an .it file"), "{post}");
}
