//! Opaque audio preview protocol.
//!
//! The webview receives a URL with an opaque file id. It never receives bytes,
//! storage paths, or a Discord CDN URL. Module files render to WAV through
//! openmpt123 and the result is cached by content hash.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use sha2::{Digest, Sha256};
use tauri::http::{Request, Response, StatusCode, header};
use tauri::{AppHandle, Manager, Runtime};

use swap_db::{Db, FileRepo, MetaRepo};
use swap_files::{BlobStore, ModuleRenderer, render_preview};

const PROTOCOL: &str = "swap-preview";
const PREVIEW_SECONDS: u32 = 120;
const SECRET_FILE: &str = "preview.secret";

#[derive(Default)]
struct PreviewRegistry {
    by_token: HashMap<String, String>,
    by_file: HashMap<String, String>,
}

impl PreviewRegistry {
    fn register(&mut self, file_id: &str, secret: &[u8; 32]) -> String {
        if let Some(token) = self.by_file.get(file_id) {
            return token.clone();
        }
        let token = token_for(file_id, secret);
        self.by_token.insert(token.clone(), file_id.to_string());
        self.by_file.insert(file_id.to_string(), token.clone());
        token
    }

    fn resolve(&self, token: &str) -> Option<String> {
        self.by_token.get(token).cloned()
    }
}

/// The registry of the app process. Tests use their own `PreviewRegistry`,
/// so parallel tests never share or clear tokens (MSW-157).
fn registry() -> std::sync::MutexGuard<'static, PreviewRegistry> {
    static REGISTRY: OnceLock<Mutex<PreviewRegistry>> = OnceLock::new();
    REGISTRY
        .get_or_init(|| Mutex::new(PreviewRegistry::default()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Register a file for the current app process and return an opaque token.
/// The token is stable for one file while the secret is unchanged, including
/// across a restart. It never contains the event, track, or storage path.
pub fn register(file_id: &str, secret: &[u8; 32]) -> String {
    registry().register(file_id, secret)
}

fn resolve(token: &str) -> Option<String> {
    registry().resolve(token)
}

fn token_for(file_id: &str, secret: &[u8; 32]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(secret);
    hasher.update(file_id.as_bytes());
    let digest = hasher.finalize();
    digest[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The per-installation preview secret. The secret is 32 random bytes from
/// the operating system.
///
/// On Unix, the file is created with mode 0600 and the mode is tightened on
/// every load. Only the current user can read it.
///
/// On Windows and other non-Unix targets, the file inherits the access
/// control list of the app-data directory. The code sets no explicit DACL,
/// so the operating system ACL protects the file (D-085).
///
/// The app-data directory is created with the process umask. On Unix it can
/// be 0755, so other local users can list it. The file mode is the boundary.
pub fn secret<R: Runtime>(app: &AppHandle<R>) -> Result<[u8; 32], String> {
    secret_in(&data_dir(app)?)
}

/// Load or create the preview secret in one data directory.
///
/// The browser E2E bridge has no `AppHandle`, so it calls this function with
/// `E2eHost::data_dir`. The permission rules in [`secret`] also apply.
pub(crate) fn secret_in(data_dir: &Path) -> Result<[u8; 32], String> {
    load_or_create_secret(&data_dir.join(SECRET_FILE))
        .map_err(|error| format!("the preview secret is unavailable: {error}"))
}

fn load_or_create_secret(path: &Path) -> io::Result<[u8; 32]> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if let Some(secret) = read_secret(path)? {
        return Ok(secret);
    }
    let mut secret = [0_u8; 32];
    getrandom::fill(&mut secret).map_err(|error| {
        io::Error::other(format!(
            "the operating system random source failed: {error}"
        ))
    })?;
    if write_secret(path, &secret)? {
        return Ok(secret);
    }
    // Another process created the file between the read and the write.
    read_secret(path)?.ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "the preview secret disappeared during creation",
        )
    })
}

fn read_secret(path: &Path) -> io::Result<Option<[u8; 32]>> {
    // Check the length before the read, so a large or corrupt file does not
    // allocate memory. A file that is not 32 bytes fails closed. Recovery is
    // manual: delete the file, then the next start creates a new secret.
    let length = match fs::metadata(path) {
        Ok(metadata) => metadata.len(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if length != 32 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the preview secret must be 32 bytes; delete the file to create a new secret",
        ));
    }
    let bytes = fs::read(path)?;
    let secret: [u8; 32] = bytes.try_into().map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "the preview secret must be 32 bytes; delete the file to create a new secret",
        )
    })?;
    restrict_permissions(path)?;
    Ok(Some(secret))
}

fn write_secret(path: &Path, secret: &[u8; 32]) -> io::Result<bool> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(path) {
        Ok(mut file) => {
            file.write_all(secret)?;
            file.sync_all()?;
            Ok(true)
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error),
    }
}

#[cfg(unix)]
fn restrict_permissions(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
}

/// Windows and other non-Unix targets have no mode bits. This function is a
/// no-op there. The file keeps the ACL that it inherits from the app-data
/// directory, and no explicit DACL is set (D-085).
#[cfg(not(unix))]
fn restrict_permissions(_path: &Path) -> io::Result<()> {
    Ok(())
}

pub fn register_protocol<R: Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    builder.register_asynchronous_uri_scheme_protocol(PROTOCOL, |context, request, responder| {
        let app = context.app_handle().clone();
        std::thread::spawn(move || {
            responder.respond(respond(&app, &request));
        });
    })
}

fn respond<R: Runtime>(app: &AppHandle<R>, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    if request.method() != "GET" && request.method() != "HEAD" {
        return error(StatusCode::METHOD_NOT_ALLOWED, "method not allowed");
    }
    let Some(token) = decode_segment(request.uri().path().trim_start_matches('/')) else {
        return error(StatusCode::BAD_REQUEST, "invalid preview path");
    };
    if token.len() != 32 || !token.chars().all(|character| character.is_ascii_hexdigit()) {
        return error(StatusCode::BAD_REQUEST, "invalid preview path");
    }
    let file = match preview_file(app, &token) {
        Ok(file) => file,
        Err((status, message)) => return error(status, message),
    };
    let bytes = match preview_bytes(app, &file) {
        Ok(bytes) => bytes,
        Err((status, message)) => return error(status, message),
    };
    media_response(request, &file.extension, bytes)
}

struct PreviewFile {
    sha256: String,
    extension: String,
}

fn preview_file<R: Runtime>(
    app: &AppHandle<R>,
    token: &str,
) -> Result<PreviewFile, (StatusCode, &'static str)> {
    let file_id = resolve(token).ok_or((StatusCode::NOT_FOUND, "file not found"))?;
    let directory =
        data_dir(app).map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "no data dir"))?;
    let db = Db::open(directory.join("monsquaz.db"))
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "database unavailable"))?;
    let file = FileRepo::get(db.conn(), &file_id)
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "database unavailable"))?
        .ok_or((StatusCode::NOT_FOUND, "file not found"))?;
    let current = MetaRepo::get(db.conn(), "host.current_event")
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "database unavailable"))?;
    if current.as_deref() != Some(file.event_id.as_str()) {
        return Err((StatusCode::NOT_FOUND, "file not found"));
    }
    Ok(PreviewFile {
        sha256: file.sha256,
        extension: file.extension,
    })
}

fn preview_bytes<R: Runtime>(
    app: &AppHandle<R>,
    file: &PreviewFile,
) -> Result<Vec<u8>, (StatusCode, &'static str)> {
    let directory =
        data_dir(app).map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "no data dir"))?;
    let renderer = app
        .try_state::<crate::audio::AudioSupport>()
        .and_then(|support| support.renderer());
    preview_bytes_in(
        &directory,
        file,
        renderer
            .as_ref()
            .map(|renderer| renderer as &dyn ModuleRenderer),
    )
}

fn preview_bytes_in(
    directory: &Path,
    file: &PreviewFile,
    renderer: Option<&dyn ModuleRenderer>,
) -> Result<Vec<u8>, (StatusCode, &'static str)> {
    let store = BlobStore::new(directory.join("files"));
    if is_audio(&file.extension) {
        return store
            .read(&file.sha256)
            .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "file unavailable"));
    }
    if !is_module(&file.extension) {
        return Err((StatusCode::UNSUPPORTED_MEDIA_TYPE, "no audio preview"));
    }
    let cache = directory
        .join("previews")
        .join(format!("{}.wav", file.sha256));
    if let Ok(bytes) = fs::read(&cache) {
        return Ok(bytes);
    }
    let bytes = store
        .read(&file.sha256)
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "file unavailable"))?;
    let renderer = renderer.ok_or((
        StatusCode::SERVICE_UNAVAILABLE,
        "Install openmpt123 (or use the bundled copy) for preview",
    ))?;
    let wav = render_preview(renderer, &bytes, &file.extension, PREVIEW_SECONDS)
        .map_err(|_| (StatusCode::UNPROCESSABLE_ENTITY, "render failed"))?;
    if let Some(parent) = cache.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let _ = fs::write(&cache, &wav);
    Ok(wav)
}

fn media_response(
    request: &Request<Vec<u8>>,
    extension: &str,
    bytes: Vec<u8>,
) -> Response<Vec<u8>> {
    let total = bytes.len();
    let mime = mime_for(extension);
    let range = request
        .headers()
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| parse_range(value, total));
    let head = request.method() == "HEAD";
    match range {
        Some((start, end)) => {
            let body = if head {
                Vec::new()
            } else {
                bytes[start..=end].to_vec()
            };
            Response::builder()
                .status(StatusCode::PARTIAL_CONTENT)
                .header(header::CONTENT_TYPE, mime)
                .header(header::ACCEPT_RANGES, "bytes")
                .header(
                    header::CONTENT_RANGE,
                    format!("bytes {start}-{end}/{total}"),
                )
                .header(header::CONTENT_LENGTH, (end - start + 1).to_string())
                .header(header::CACHE_CONTROL, "private, max-age=3600")
                .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                .body(body)
                .unwrap_or_else(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "response failed"))
        }
        None => {
            let body = if head { Vec::new() } else { bytes };
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, mime)
                .header(header::ACCEPT_RANGES, "bytes")
                .header(header::CONTENT_LENGTH, total.to_string())
                .header(header::CACHE_CONTROL, "private, max-age=3600")
                .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
                .body(body)
                .unwrap_or_else(|_| error(StatusCode::INTERNAL_SERVER_ERROR, "response failed"))
        }
    }
}

fn decode_segment(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len() {
                return None;
            }
            let high = (bytes[index + 1] as char).to_digit(16)?;
            let low = (bytes[index + 2] as char).to_digit(16)?;
            decoded.push((high * 16 + low) as u8);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

fn parse_range(value: &str, total: usize) -> Option<(usize, usize)> {
    let value = value.strip_prefix("bytes=")?;
    let (start, end) = value.split_once('-')?;
    let start = start.parse::<usize>().ok()?;
    if start >= total {
        return None;
    }
    let end = end
        .parse::<usize>()
        .ok()
        .unwrap_or(total - 1)
        .min(total - 1);
    if end < start {
        return None;
    }
    Some((start, end))
}

fn data_dir<R: Runtime>(app: &AppHandle<R>) -> Result<PathBuf, String> {
    app.path().app_data_dir().map_err(|error| error.to_string())
}

fn is_module(extension: &str) -> bool {
    matches!(
        extension,
        "it" | "mptm" | "xm" | "mod" | "s3m" | "mtm" | "669"
    )
}

fn is_audio(extension: &str) -> bool {
    matches!(extension, "wav" | "flac" | "mp3" | "ogg")
}

fn mime_for(extension: &str) -> &'static str {
    match extension {
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "mp3" => "audio/mpeg",
        "ogg" => "audio/ogg",
        _ => "audio/wav",
    }
}

fn error(status: StatusCode, message: &str) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .body(message.as_bytes().to_vec())
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

#[cfg(test)]
mod tests {
    use super::*;

    // scenario: The presenter uses opaque audio URLs
    #[test]
    fn preview_tokens_are_opaque_and_stable() {
        let directory = tempfile::tempdir().unwrap();
        let secret = load_or_create_secret(&directory.path().join("preview.secret")).unwrap();
        let mut registry = PreviewRegistry::default();
        let first = registry.register("evt-1:SAAAA:1", &secret);
        let second = registry.register("evt-2:SBBBB:1", &secret);
        assert_eq!(first, registry.register("evt-1:SAAAA:1", &secret));
        assert_ne!(first, second);
        assert_eq!(first.len(), 32);
        assert!(first.chars().all(|character| character.is_ascii_hexdigit()));
        assert_ne!(first, "evt-1:SAAAA:1");
        assert_eq!(registry.resolve(&first).as_deref(), Some("evt-1:SAAAA:1"));
        assert_eq!(registry.resolve("not-a-token"), None);
        let mut restarted = PreviewRegistry::default();
        assert_eq!(restarted.resolve(&first), None);
        let next = restarted.register("evt-1:SAAAA:1", &secret);
        assert_eq!(next, first, "the same secret gives the same token");
        assert_eq!(restarted.resolve(&next).as_deref(), Some("evt-1:SAAAA:1"));
    }

    #[test]
    fn the_process_registry_resolves_a_registered_token() {
        let secret = [3_u8; 32];
        let token = register("evt-process:SAAAA:1", &secret);
        assert_eq!(resolve(&token).as_deref(), Some("evt-process:SAAAA:1"));
    }

    #[test]
    fn a_restart_with_the_same_secret_reuses_the_token() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("preview.secret");
        let first_secret = load_or_create_secret(&path).unwrap();
        let token = PreviewRegistry::default().register("evt-restart:SAAAA:1", &first_secret);
        let second_secret = load_or_create_secret(&path).unwrap();
        assert_eq!(first_secret, second_secret);
        assert_eq!(
            PreviewRegistry::default().register("evt-restart:SAAAA:1", &second_secret),
            token
        );
    }

    #[test]
    fn a_different_secret_gives_a_different_token() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let left = load_or_create_secret(&first.path().join("preview.secret")).unwrap();
        let right = load_or_create_secret(&second.path().join("preview.secret")).unwrap();
        let left_token = PreviewRegistry::default().register("evt-different:SAAAA:1", &left);
        let right_token = PreviewRegistry::default().register("evt-different:SAAAA:1", &right);
        assert_ne!(left_token, right_token);
    }

    #[test]
    fn two_starts_create_different_preview_secrets() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let left = load_or_create_secret(&first.path().join("preview.secret")).unwrap();
        let right = load_or_create_secret(&second.path().join("preview.secret")).unwrap();
        assert_ne!(left, right);
    }

    #[test]
    fn an_existing_preview_secret_is_reused() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("preview.secret");
        let known = [7_u8; 32];
        fs::write(&path, known).unwrap();
        assert_eq!(load_or_create_secret(&path).unwrap(), known);
        assert_eq!(load_or_create_secret(&path).unwrap(), known);
    }

    #[test]
    fn an_invalid_preview_secret_fails_closed() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("preview.secret");
        fs::write(&path, b"short").unwrap();
        assert!(load_or_create_secret(&path).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn the_preview_secret_is_private_to_the_user() {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("preview.secret");
        let secret = load_or_create_secret(&path).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "preview secret mode {mode:o}");

        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(load_or_create_secret(&path).unwrap(), secret);
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "preview secret mode {mode:o}");
    }

    #[test]
    fn preview_ids_are_decoded_and_bounded() {
        assert_eq!(
            decode_segment("evt%3AS8G4H%3A2").as_deref(),
            Some("evt:S8G4H:2")
        );
        assert_eq!(decode_segment("plain-id").as_deref(), Some("plain-id"));
        assert_eq!(decode_segment("bad%2"), None);
        assert_eq!(decode_segment("bad%zz"), None);
    }

    #[test]
    fn ranges_are_bounded() {
        assert_eq!(parse_range("bytes=0-9", 100), Some((0, 9)));
        assert_eq!(parse_range("bytes=90-", 100), Some((90, 99)));
        assert_eq!(parse_range("bytes=90-200", 100), Some((90, 99)));
        assert_eq!(parse_range("bytes=100-", 100), None);
        assert_eq!(parse_range("items=0-1", 100), None);
    }

    #[test]
    fn only_audio_extensions_are_playable() {
        assert!(is_module("it"));
        assert!(is_audio("wav"));
        assert!(!is_module("zip"));
        assert!(!is_audio("zip"));
    }

    struct WavRenderer;

    impl ModuleRenderer for WavRenderer {
        fn render(
            &self,
            _bytes: &[u8],
            _extension: &str,
            _max_seconds: u32,
        ) -> Result<Vec<u8>, swap_files::RenderError> {
            Ok(wav_with_data(&[1, 2, 3, 4]))
        }
    }

    fn wav_with_data(data: &[u8]) -> Vec<u8> {
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes());
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&44_100u32.to_le_bytes());
        wav.extend_from_slice(&176_400u32.to_le_bytes());
        wav.extend_from_slice(&4u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(data.len() as u32).to_le_bytes());
        wav.extend_from_slice(data);
        wav
    }

    // scenario: The host previews a module
    #[test]
    fn a_module_preview_renders_a_wav_and_leaves_the_stored_bytes_alone() {
        let directory = tempfile::tempdir().unwrap();
        let original = b"IMPM preview module".to_vec();
        let store = BlobStore::new(directory.path().join("files"));
        let blob = store.store(&original).unwrap();
        let file = PreviewFile {
            sha256: blob.sha256.clone(),
            extension: "it".to_string(),
        };

        let wav = preview_bytes_in(directory.path(), &file, Some(&WavRenderer)).unwrap();

        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(swap_files::wav_audio_data(&wav).unwrap(), &[1, 2, 3, 4]);
        let cache = directory
            .path()
            .join("previews")
            .join(format!("{}.wav", blob.sha256));
        assert_eq!(fs::read(cache).unwrap(), wav);
        assert_eq!(store.read(&blob.sha256).unwrap(), original);
    }

    #[test]
    fn a_module_preview_without_a_renderer_is_unavailable() {
        let directory = tempfile::tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("files"));
        let blob = store.store(b"IMPM preview module").unwrap();
        let file = PreviewFile {
            sha256: blob.sha256,
            extension: "it".to_string(),
        };
        assert_eq!(
            preview_bytes_in(directory.path(), &file, None),
            Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "Install openmpt123 (or use the bundled copy) for preview"
            ))
        );
    }
}
