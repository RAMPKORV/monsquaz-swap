use std::fs;
use std::io;
use std::path::PathBuf;

use thiserror::Error;

use crate::policy::sha256_hex;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("the hash is not a SHA-256 hex string")]
    InvalidHash,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredBlob {
    pub sha256: String,
    pub size: u64,
    pub relative_path: String,
}

/// Content-addressed blob store. The original file name is never used on disk.
#[derive(Debug, Clone)]
pub struct BlobStore {
    root: PathBuf,
}

impl BlobStore {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &PathBuf {
        &self.root
    }

    pub fn store(&self, bytes: &[u8]) -> Result<StoredBlob, StoreError> {
        let sha256 = sha256_hex(bytes);
        let prefix = &sha256[..2];
        let directory = self.root.join(prefix);
        fs::create_dir_all(&directory)?;
        let path = directory.join(&sha256);
        let relative_path = format!("{prefix}/{sha256}");

        if path.exists() {
            return Ok(StoredBlob {
                sha256,
                size: bytes.len() as u64,
                relative_path,
            });
        }

        let temporary = directory.join(format!("{sha256}.tmp"));
        fs::write(&temporary, bytes)?;
        if let Err(error) = fs::rename(&temporary, &path) {
            let _ = fs::remove_file(&temporary);
            return Err(StoreError::Io(error));
        }

        Ok(StoredBlob {
            sha256,
            size: bytes.len() as u64,
            relative_path,
        })
    }

    pub fn read(&self, sha256: &str) -> Result<Vec<u8>, StoreError> {
        if !is_sha256_hex(sha256) {
            return Err(StoreError::InvalidHash);
        }
        Ok(fs::read(self.root.join(&sha256[..2]).join(sha256))?)
    }

    /// Remove one blob. A missing blob is not an error: an earlier delete or
    /// a retention sweep can have removed it already.
    pub fn remove(&self, sha256: &str) -> Result<bool, StoreError> {
        if !is_sha256_hex(sha256) {
            return Err(StoreError::InvalidHash);
        }
        match fs::remove_file(self.root.join(&sha256[..2]).join(sha256)) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error.into()),
        }
    }
}

fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.chars().all(|c| c.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_bytes_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let store = BlobStore::new(dir.path());
        let blob = store.store(b"module bytes").unwrap();
        assert_eq!(blob.size, 12);
        assert_eq!(store.read(&blob.sha256).unwrap(), b"module bytes");
    }

    #[test]
    fn storing_the_same_bytes_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let store = BlobStore::new(dir.path());
        let first = store.store(b"same").unwrap();
        let second = store.store(b"same").unwrap();
        assert_eq!(first, second);
        let files = std::fs::read_dir(dir.path().join(&first.sha256[..2]))
            .unwrap()
            .count();
        assert_eq!(files, 1);
    }

    // scenario: Path traversal is blocked
    #[test]
    fn the_original_name_is_not_used() {
        let dir = tempfile::tempdir().unwrap();
        let store = BlobStore::new(dir.path());
        let blob = store.store(b"name test").unwrap();
        assert!(!blob.relative_path.contains("song.it"));
        assert_eq!(
            blob.relative_path,
            format!("{}/{}", &blob.sha256[..2], blob.sha256)
        );
    }

    // scenario: A stored file has a stable identity
    #[test]
    fn a_stored_file_has_a_stable_content_identity() {
        let dir = tempfile::tempdir().unwrap();
        let store = BlobStore::new(dir.path().join("files"));
        let mut bytes = vec![0u8; 256];
        bytes[..4].copy_from_slice(b"IMPM");

        let first = crate::policy::FilePolicy::default()
            .validate("song.it", &bytes)
            .unwrap();
        let blob = store.store(&bytes).unwrap();

        assert_eq!(blob.sha256, first.sha256);
        assert_eq!(blob.size, first.size);
        assert_eq!(first.extension, "it");
        assert!(std::path::Path::new(&blob.relative_path).is_relative());
        assert!(!blob.relative_path.contains("song.it"));

        // The same bytes under another name keep the same identity.
        let renamed = crate::policy::FilePolicy::default()
            .validate("renamed.it", &bytes)
            .unwrap();
        assert_eq!(renamed.sha256, blob.sha256);
        assert_eq!(store.store(&bytes).unwrap(), blob);
    }

    #[test]
    fn a_traversal_hash_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let store = BlobStore::new(dir.path());
        assert!(matches!(
            store.read("../../etc/passwd"),
            Err(StoreError::InvalidHash)
        ));
    }

    #[test]
    fn a_removed_blob_leaves_the_other_blobs() {
        let dir = tempfile::tempdir().unwrap();
        let store = BlobStore::new(dir.path());
        let keep = store.store(b"keep").unwrap();
        let remove = store.store(b"remove").unwrap();
        assert!(store.remove(&remove.sha256).unwrap());
        assert!(!store.remove(&remove.sha256).unwrap());
        assert_eq!(store.read(&keep.sha256).unwrap(), b"keep");
    }

    #[test]
    fn a_traversal_hash_is_not_removed() {
        let dir = tempfile::tempdir().unwrap();
        let store = BlobStore::new(dir.path());
        assert!(matches!(
            store.remove("../../etc/passwd"),
            Err(StoreError::InvalidHash)
        ));
    }
}
