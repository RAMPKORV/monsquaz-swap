//! The host's album art (D-137). One PNG or JPEG image per event, stored in
//! the content store. The host can replace it until the reveal.

use serde::Serialize;
use swap_core::EventState;
use swap_db::{AlbumArtRecord, AlbumArtRepo, AuditRepo};
use swap_files::BlobStore;

use super::{EngineError, begin, commit, load_event};

/// The upload limit for the album art. Discord previews these well.
pub const MAX_ALBUM_ART_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AlbumArtInfo {
    pub filename: String,
    pub extension: String,
    pub size: u64,
}

/// The magic check is a prefix test with no indexing or arithmetic, so a unit
/// test covers each branch instead of a Kani bound. `SwapReveal` models the
/// art lifecycle: change before the reveal, post before the album, no change
/// after it.
fn art_kind(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(("png", "image/png"));
    }
    if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        return Some(("jpg", "image/jpeg"));
    }
    None
}

/// Store or replace the album art. The reveal is final, so a revealed event
/// refuses a change.
pub fn upload_album_art(
    db: &swap_db::Db,
    store: &BlobStore,
    event_id: &str,
    filename: &str,
    bytes: &[u8],
    now: i64,
) -> Result<AlbumArtInfo, EngineError> {
    let event = load_event(db, event_id)?;
    if !matches!(
        event.state,
        EventState::Draft
            | EventState::Signup
            | EventState::ScheduleReview
            | EventState::Active
            | EventState::Paused
    ) {
        return Err(EngineError::WrongEventState {
            action: "album art",
            state: event.state,
            expected: "an event before the reveal",
        });
    }
    if bytes.len() as u64 > MAX_ALBUM_ART_BYTES {
        return Err(EngineError::ArtTooLarge {
            size: bytes.len() as u64,
            max: MAX_ALBUM_ART_BYTES,
        });
    }
    let (extension, _kind) = art_kind(bytes).ok_or(EngineError::ArtType)?;
    // Store before the transaction: a failed database write leaves one
    // content-addressed blob that no row references, which is harmless.
    let blob = store.store(bytes)?;
    let info = AlbumArtInfo {
        filename: if filename.trim().is_empty() {
            format!("album-art.{extension}")
        } else {
            filename.trim().to_string()
        },
        extension: extension.to_string(),
        size: blob.size,
    };
    let transaction = begin(db)?;
    AlbumArtRepo::set(
        &transaction,
        &AlbumArtRecord {
            event_id: event_id.to_string(),
            filename: info.filename.clone(),
            sha256: blob.sha256.clone(),
            size: blob.size,
            storage_path: blob.relative_path.clone(),
            extension: info.extension.clone(),
            created_at: now,
        },
    )?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Album art uploaded",
        None,
        &serde_json::json!({
            "filename": info.filename,
            "sha256": blob.sha256,
            "size": info.size,
        })
        .to_string(),
    )?;
    commit(transaction)?;
    Ok(info)
}

pub fn album_art(db: &swap_db::Db, event_id: &str) -> Result<Option<AlbumArtInfo>, EngineError> {
    Ok(
        AlbumArtRepo::get(db.conn(), event_id)?.map(|art| AlbumArtInfo {
            filename: art.filename,
            extension: art.extension,
            size: art.size,
        }),
    )
}

pub fn remove_album_art(db: &swap_db::Db, event_id: &str, now: i64) -> Result<bool, EngineError> {
    let event = load_event(db, event_id)?;
    if matches!(event.state, EventState::Reveal | EventState::Archived) {
        return Err(EngineError::WrongEventState {
            action: "album art",
            state: event.state,
            expected: "an event before the reveal",
        });
    }
    let transaction = begin(db)?;
    let removed = AlbumArtRepo::delete(&transaction, event_id)?;
    if removed {
        AuditRepo::insert(
            &transaction,
            event_id,
            now,
            "Host",
            "Album art removed",
            None,
            "{}",
        )?;
    }
    commit(transaction)?;
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EventSettings, create_event};
    use swap_db::Db;

    const EVENT: &str = "evt-art";
    const T0: i64 = 1_000;

    fn fixture() -> (Db, BlobStore, tempfile::TempDir) {
        let directory = tempfile::tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let db = Db::open_in_memory().unwrap();
        create_event(&db, EVENT, "Art Swap", 42, &EventSettings::default(), T0).unwrap();
        (db, store, directory)
    }

    #[test]
    fn a_png_is_stored_and_read_back() {
        let (db, store, _directory) = fixture();
        let png = b"\x89PNG\r\n\x1a\nrest";
        let info = upload_album_art(&db, &store, EVENT, "cover.png", png, T0).unwrap();
        assert_eq!(info.extension, "png");
        assert_eq!(
            album_art(&db, EVENT).unwrap().unwrap().filename,
            "cover.png"
        );
        assert!(remove_album_art(&db, EVENT, T0).unwrap());
        assert!(album_art(&db, EVENT).unwrap().is_none());
    }

    #[test]
    fn a_non_image_or_a_large_file_is_refused() {
        let (db, store, _directory) = fixture();
        assert!(matches!(
            upload_album_art(&db, &store, EVENT, "cover.txt", b"hello", T0),
            Err(EngineError::ArtType)
        ));
        let large = vec![0u8; (MAX_ALBUM_ART_BYTES + 1) as usize];
        assert!(matches!(
            upload_album_art(&db, &store, EVENT, "cover.png", &large, T0),
            Err(EngineError::ArtTooLarge { .. })
        ));
    }
}
