//! A/B render validation and WAV preview generation through openmpt123.
//!
//! The renderer is a child process. It has a hard wall-clock limit and never
//! writes into the event library. A scrub is accepted only when the rendered
//! audio data matches exactly.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use thiserror::Error;
use wait_timeout::ChildExt;

use crate::audio::audio_payload;
use crate::policy::{FileKind, is_safe_extension, sha256_hex};
use crate::scrub::{NameGuard, ScrubError, ScrubSummary, scrub_metadata};

pub const PREVIEW_SECONDS: u32 = 15;
const RENDER_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Error)]
pub enum RenderError {
    #[error("the renderer is not available: {0}")]
    Unavailable(String),
    #[error("the renderer did not finish within the time limit")]
    Timeout,
    #[error("the renderer failed: {0}")]
    Failed(String),
    #[error("the renderer produced invalid WAV data")]
    InvalidWav,
    #[error("the file extension is not safe")]
    InvalidExtension,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub trait ModuleRenderer: Send + Sync {
    fn render(
        &self,
        bytes: &[u8],
        extension: &str,
        max_seconds: u32,
    ) -> Result<Vec<u8>, RenderError>;
}

#[derive(Debug, Clone)]
pub struct OpenMptRenderer {
    binary: PathBuf,
    timeout: Duration,
}

impl Default for OpenMptRenderer {
    fn default() -> Self {
        Self::new("openmpt123")
    }
}

/// Where a renderer binary came from. The bundled copy wins over PATH, so an
/// installed app uses the copy that the installer tested (D-091).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RendererOrigin {
    Bundled,
    Path,
}

impl RendererOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bundled => "bundled",
            Self::Path => "path",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocatedRenderer {
    pub binary: PathBuf,
    pub origin: RendererOrigin,
}

/// The sidecar file name, with the Windows extension on Windows.
pub fn renderer_file_name() -> &'static str {
    if cfg!(windows) {
        "openmpt123.exe"
    } else {
        "openmpt123"
    }
}

/// Pick the first usable renderer: a bundled directory first, then the PATH
/// candidate. This is pure, so the discovery order is tested without a Tauri
/// app or a real PATH (D-091).
pub fn select_renderer(
    directories: &[PathBuf],
    on_path: Option<PathBuf>,
    mut usable: impl FnMut(&Path) -> bool,
) -> Option<LocatedRenderer> {
    let name = renderer_file_name();
    for directory in directories {
        let candidate = directory.join(name);
        if candidate.is_file() && usable(&candidate) {
            return Some(LocatedRenderer {
                binary: candidate,
                origin: RendererOrigin::Bundled,
            });
        }
    }
    on_path
        .filter(|candidate| usable(candidate))
        .map(|binary| LocatedRenderer {
            binary,
            origin: RendererOrigin::Path,
        })
}

/// Find an executable named `openmpt123` on PATH.
pub fn executable_on_path() -> Option<PathBuf> {
    let name = renderer_file_name();
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|directory| directory.join(name))
        .find(|candidate| is_executable(candidate))
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    path.metadata()
        .map(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// The first line of `openmpt123 --version`, which names the shipped version.
pub fn renderer_version(binary: &Path) -> Option<String> {
    let output = Command::new(binary)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let errors = String::from_utf8_lossy(&output.stderr);
    let line = text
        .lines()
        .chain(errors.lines())
        .map(str::trim)
        .find(|line| !line.is_empty())?;
    // "openmpt123 v0.8.9, libopenmpt ..." -> "openmpt123 v0.8.9".
    Some(line.split(',').next().unwrap_or(line).trim().to_string())
}

impl OpenMptRenderer {
    pub fn new(binary: impl Into<PathBuf>) -> Self {
        Self {
            binary: binary.into(),
            timeout: RENDER_TIMEOUT,
        }
    }

    /// Prefer the binary shipped next to the app, then the system PATH.
    pub fn discover() -> Result<Self, RenderError> {
        let directories = std::env::current_exe()
            .ok()
            .and_then(|executable| executable.parent().map(Path::to_path_buf))
            .into_iter()
            .collect::<Vec<_>>();
        let on_path = Command::new("openmpt123")
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .ok()
            .filter(|status| status.success())
            .map(|_| PathBuf::from("openmpt123"));
        select_renderer(&directories, on_path, |path| {
            renderer_version(path).is_some()
        })
        .map(|located| Self::new(located.binary))
        .ok_or_else(|| {
            RenderError::Unavailable(
                "openmpt123 was not found next to the app or on PATH".to_string(),
            )
        })
    }

    pub fn binary(&self) -> &Path {
        &self.binary
    }
}

impl ModuleRenderer for OpenMptRenderer {
    fn render(
        &self,
        bytes: &[u8],
        extension: &str,
        max_seconds: u32,
    ) -> Result<Vec<u8>, RenderError> {
        if !is_safe_extension(extension) {
            return Err(RenderError::InvalidExtension);
        }
        let max_seconds = max_seconds.clamp(1, 120);
        let directory = tempfile::tempdir()?;
        let input_name = format!("input.{extension}");
        let input_path = directory.path().join(&input_name);
        fs::write(&input_path, bytes)?;

        let mut child = Command::new(&self.binary)
            .current_dir(directory.path())
            .args([
                "--render",
                "--output-type",
                "wav",
                "--end-time",
                &max_seconds.to_string(),
                "--samplerate",
                "44100",
                "--channels",
                "2",
                "--no-float",
                "--dither",
                "0",
                "--banner",
                "0",
                "--no-progress",
                "--no-details",
                "--quiet",
                &input_name,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| RenderError::Unavailable(error.to_string()))?;

        match child.wait_timeout(self.timeout)? {
            Some(status) if status.success() => {}
            Some(_) => {
                let mut stderr = String::new();
                if let Some(mut pipe) = child.stderr.take() {
                    use std::io::Read as _;
                    let _ = pipe.read_to_string(&mut stderr);
                }
                return Err(RenderError::Failed(stderr.trim().to_string()));
            }
            None => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(RenderError::Timeout);
            }
        }

        let output_path = directory.path().join(format!("{input_name}.wav"));
        Ok(fs::read(output_path)?)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbResult {
    pub original_audio_sha256: String,
    pub scrubbed_audio_sha256: String,
    pub audio_matches: bool,
}

#[derive(Debug, Error)]
pub enum PrepareError {
    #[error(transparent)]
    Scrub(#[from] ScrubError),
    #[error(transparent)]
    Render(#[from] RenderError),
    #[error("the scrub changed the rendered audio")]
    AudioChanged,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedDelivery {
    pub bytes: Vec<u8>,
    pub sha256: String,
    pub original_sha256: String,
    pub summary: ScrubSummary,
    pub audio_matches: bool,
}

/// Scrub a module and return the scrubbed bytes without an A/B audio check.
/// The host records the result as unverified. Delivery still works when the
/// renderer is missing (D-091).
pub fn prepare_module_unverified(
    original: &[u8],
    kind: FileKind,
    guard: &NameGuard,
) -> Result<PreparedDelivery, PrepareError> {
    let scrubbed = scrub_metadata(original, kind, guard)?;
    if !scrubbed.summary.changed() {
        return Ok(PreparedDelivery {
            bytes: original.to_vec(),
            sha256: sha256_hex(original),
            original_sha256: sha256_hex(original),
            summary: scrubbed.summary,
            audio_matches: false,
        });
    }
    Ok(PreparedDelivery {
        sha256: sha256_hex(&scrubbed.bytes),
        original_sha256: sha256_hex(original),
        bytes: scrubbed.bytes,
        summary: scrubbed.summary,
        audio_matches: false,
    })
}

/// Scrub a module, render both versions, and return the scrubbed bytes only
/// when the audio data matches. The caller keeps the original bytes.
pub fn prepare_module(
    renderer: &dyn ModuleRenderer,
    original: &[u8],
    kind: FileKind,
    extension: &str,
    max_seconds: u32,
    guard: &NameGuard,
) -> Result<PreparedDelivery, PrepareError> {
    let scrubbed = scrub_metadata(original, kind, guard)?;
    if !scrubbed.summary.changed() {
        return Ok(PreparedDelivery {
            bytes: original.to_vec(),
            sha256: sha256_hex(original),
            original_sha256: sha256_hex(original),
            summary: scrubbed.summary,
            audio_matches: true,
        });
    }

    let ab = compare_audio(renderer, original, &scrubbed.bytes, extension, max_seconds)?;
    if !ab.audio_matches {
        return Err(PrepareError::AudioChanged);
    }

    Ok(PreparedDelivery {
        sha256: sha256_hex(&scrubbed.bytes),
        original_sha256: sha256_hex(original),
        bytes: scrubbed.bytes,
        summary: scrubbed.summary,
        audio_matches: true,
    })
}

/// Scrub a WAV, FLAC, or MP3 file and return the scrubbed bytes only when the
/// audio payload is byte-identical. No renderer is needed: the scrub copies the
/// payload, and this check proves it. Ogg is refused (MSW-182).
pub fn prepare_audio(original: &[u8], kind: FileKind) -> Result<PreparedDelivery, PrepareError> {
    // An audio file has no sample name and no instrument name to guard.
    let scrubbed = scrub_metadata(original, kind, &NameGuard::none())?;
    let mut audio_matches = audio_payload(original, kind)? == audio_payload(&scrubbed.bytes, kind)?;
    if kind == FileKind::Wav {
        // A second, independent RIFF walk.
        audio_matches &= wav_audio_data(original).ok() == wav_audio_data(&scrubbed.bytes).ok();
    }
    if !audio_matches {
        return Err(PrepareError::AudioChanged);
    }
    Ok(PreparedDelivery {
        sha256: sha256_hex(&scrubbed.bytes),
        original_sha256: sha256_hex(original),
        bytes: scrubbed.bytes,
        summary: scrubbed.summary,
        audio_matches,
    })
}

pub fn compare_audio(
    renderer: &dyn ModuleRenderer,
    original: &[u8],
    scrubbed: &[u8],
    extension: &str,
    max_seconds: u32,
) -> Result<AbResult, RenderError> {
    let original_wav = renderer.render(original, extension, max_seconds)?;
    let scrubbed_wav = renderer.render(scrubbed, extension, max_seconds)?;
    let original_audio = wav_audio_data(&original_wav)?;
    let scrubbed_audio = wav_audio_data(&scrubbed_wav)?;
    let original_audio_sha256 = sha256_hex(original_audio);
    let scrubbed_audio_sha256 = sha256_hex(scrubbed_audio);
    Ok(AbResult {
        audio_matches: original_audio == scrubbed_audio,
        original_audio_sha256,
        scrubbed_audio_sha256,
    })
}

pub fn render_preview(
    renderer: &dyn ModuleRenderer,
    bytes: &[u8],
    extension: &str,
    max_seconds: u32,
) -> Result<Vec<u8>, RenderError> {
    let wav = renderer.render(bytes, extension, max_seconds)?;
    wav_audio_data(&wav)?;
    Ok(wav)
}

/// Return the `data` chunk payload. WAV metadata before the audio (including a
/// title copied from the module) must not affect A/B validation.
pub fn wav_audio_data(wav: &[u8]) -> Result<&[u8], RenderError> {
    if wav.len() < 12 || &wav[..4] != b"RIFF" || &wav[8..12] != b"WAVE" {
        return Err(RenderError::InvalidWav);
    }
    let mut cursor = 12usize;
    while cursor + 8 <= wav.len() {
        let id = &wav[cursor..cursor + 4];
        let size = u32::from_le_bytes([
            wav[cursor + 4],
            wav[cursor + 5],
            wav[cursor + 6],
            wav[cursor + 7],
        ]) as usize;
        let start = cursor + 8;
        let end = start.checked_add(size).ok_or(RenderError::InvalidWav)?;
        if end > wav.len() {
            return Err(RenderError::InvalidWav);
        }
        if id == b"data" {
            return Ok(&wav[start..end]);
        }
        cursor = end + (size % 2);
    }
    Err(RenderError::InvalidWav)
}

#[cfg(test)]
mod tests {
    use super::*;

    // scenario: A stalled audio render does not stop the app
    #[cfg(unix)]
    #[test]
    fn a_stalled_render_stops_at_the_time_limit() {
        use std::os::unix::fs::PermissionsExt as _;
        let directory = tempfile::tempdir().unwrap();
        let binary = directory.path().join("openmpt123");
        fs::write(&binary, "#!/bin/sh\nexec sleep 30\n").unwrap();
        fs::set_permissions(&binary, fs::Permissions::from_mode(0o755)).unwrap();
        let renderer = OpenMptRenderer {
            timeout: Duration::from_millis(300),
            ..OpenMptRenderer::new(&binary)
        };
        let started = std::time::Instant::now();
        let result = renderer.render(b"IMPM stalled module", "it", 10);
        assert!(matches!(result, Err(RenderError::Timeout)), "{result:?}");
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the app stops the audio process at the limit"
        );
        // The app keeps running: the next render call still works.
        let again = renderer.render(b"IMPM stalled module", "it", 10);
        assert!(matches!(again, Err(RenderError::Timeout)), "{again:?}");
    }

    struct FakeRenderer {
        audio: Vec<u8>,
    }

    impl ModuleRenderer for FakeRenderer {
        fn render(
            &self,
            _bytes: &[u8],
            _extension: &str,
            _max_seconds: u32,
        ) -> Result<Vec<u8>, RenderError> {
            Ok(wav_with_data(&self.audio))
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

    #[test]
    fn a_bundled_renderer_wins_over_path() {
        let directory = tempfile::tempdir().unwrap();
        let bundled = directory.path().join(renderer_file_name());
        fs::write(&bundled, b"binary").unwrap();
        let path = PathBuf::from("/usr/bin/openmpt123");
        let located =
            select_renderer(&[directory.path().to_path_buf()], Some(path), |_| true).unwrap();
        assert_eq!(located.origin, RendererOrigin::Bundled);
        assert_eq!(located.binary, bundled);
    }

    #[test]
    fn a_path_renderer_is_used_when_the_bundle_is_absent() {
        let directory = tempfile::tempdir().unwrap();
        let path = PathBuf::from("/usr/bin/openmpt123");
        let located = select_renderer(
            &[directory.path().to_path_buf()],
            Some(path.clone()),
            |_| true,
        )
        .unwrap();
        assert_eq!(located.origin, RendererOrigin::Path);
        assert_eq!(located.binary, path);
    }

    #[test]
    fn no_renderer_is_reported_as_absent() {
        let directory = tempfile::tempdir().unwrap();
        assert!(select_renderer(&[directory.path().to_path_buf()], None, |_| true).is_none());
    }

    #[test]
    fn a_directory_named_like_the_sidecar_is_not_a_renderer() {
        let directory = tempfile::tempdir().unwrap();
        fs::create_dir(directory.path().join(renderer_file_name())).unwrap();
        assert!(select_renderer(&[directory.path().to_path_buf()], None, |_| true).is_none());
    }

    #[test]
    fn a_broken_bundled_copy_falls_back_to_path() {
        let directory = tempfile::tempdir().unwrap();
        let bundled = directory.path().join(renderer_file_name());
        fs::write(&bundled, b"broken").unwrap();
        let path = PathBuf::from("/usr/bin/openmpt123");
        let located = select_renderer(
            &[directory.path().to_path_buf()],
            Some(path.clone()),
            |candidate| candidate == path,
        )
        .unwrap();
        assert_eq!(located.origin, RendererOrigin::Path);
        assert_eq!(located.binary, path);
    }

    #[test]
    fn a_module_is_scrubbed_without_a_renderer() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"Leaky preparation title");
        bytes.resize(20, 0);
        for index in 0..31 {
            bytes.extend_from_slice(format!("Sample {index} secret").as_bytes());
            bytes.resize(20 + (index + 1) * 30, 0);
        }
        bytes.extend_from_slice(&[1, 0]);
        bytes.resize(20 + 31 * 30 + 2 + 128, 0);
        bytes.extend_from_slice(b"M.K.");
        bytes.resize(1084 + 1024, 0);
        let prepared =
            prepare_module_unverified(&bytes, FileKind::Mod, &NameGuard::none()).unwrap();
        assert!(!prepared.audio_matches);
        assert!(prepared.summary.song_name);
        assert_ne!(prepared.sha256, prepared.original_sha256);
        assert!(prepared.bytes[..20].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn the_audio_chunk_is_extracted() {
        let wav = wav_with_data(&[1, 2, 3, 4]);
        assert_eq!(wav_audio_data(&wav).unwrap(), &[1, 2, 3, 4]);
    }

    #[test]
    fn a_bad_wav_is_refused() {
        assert!(matches!(
            wav_audio_data(b"not a wav"),
            Err(RenderError::InvalidWav)
        ));
    }

    #[test]
    fn a_matching_audio_render_is_accepted() {
        let renderer = FakeRenderer {
            audio: vec![1, 2, 3, 4],
        };
        let mut bytes = vec![0u8; 1084];
        bytes[..8].copy_from_slice(b"LeakyMOD");
        bytes[1080..1084].copy_from_slice(b"M.K.");
        let prepared = prepare_module(
            &renderer,
            &bytes,
            FileKind::Mod,
            "mod",
            2,
            &NameGuard::none(),
        )
        .unwrap();
        assert!(prepared.audio_matches);
        assert!(prepared.summary.song_name);
        assert_ne!(prepared.sha256, prepared.original_sha256);
    }

    struct EchoRenderer;

    impl ModuleRenderer for EchoRenderer {
        fn render(
            &self,
            bytes: &[u8],
            _extension: &str,
            _max_seconds: u32,
        ) -> Result<Vec<u8>, RenderError> {
            Ok(wav_with_data(&bytes[..bytes.len().min(8)]))
        }
    }

    // scenario: Metadata is scrubbed and checked
    #[test]
    fn different_audio_is_rejected() {
        let renderer = EchoRenderer;
        let ab = compare_audio(&renderer, b"original", b"scrubbed", "mod", 2).unwrap();
        assert!(!ab.audio_matches);
        assert_ne!(ab.original_audio_sha256, ab.scrubbed_audio_sha256);
    }

    #[test]
    fn a_preview_must_be_a_valid_wav() {
        let renderer = FakeRenderer {
            audio: vec![1, 2, 3],
        };
        let wav = render_preview(&renderer, b"module", "mod", 2).unwrap();
        assert_eq!(wav_audio_data(&wav).unwrap(), &[1, 2, 3]);
    }
}
