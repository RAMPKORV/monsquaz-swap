//! The audio tool state: which `openmpt123` the app uses (D-091).
//!
//! Discovery prefers the copy inside the installed app, then PATH. The bot
//! starts even when neither exists: delivery still works, and the host sees
//! that preview and the A/B audio check are off.

use std::path::PathBuf;

use serde::Serialize;
use swap_engine::OpenMptPreparer;
use swap_files::{
    LocatedRenderer, OpenMptRenderer, RendererOrigin, executable_on_path, renderer_version,
    select_renderer,
};
use tauri::{AppHandle, Manager, Runtime};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioState {
    Available(LocatedRenderer),
    Missing,
}

/// The resolved audio tool. It is built once at start, so Settings, preview,
/// and the bot agree about what is available.
#[derive(Debug, Clone)]
pub struct AudioSupport {
    state: AudioState,
    version: Option<String>,
}

impl AudioSupport {
    pub fn resolve<R: Runtime>(app: &AppHandle<R>) -> Self {
        let mut directories = Vec::new();
        if let Ok(resource) = app.path().resource_dir() {
            directories.push(resource.clone());
            directories.push(resource.join("bin"));
            directories.push(resource.join("resources"));
        }
        Self::from_directories(&directories)
    }

    /// Resolve without a Tauri app. The browser E2E bridge and the fixture
    /// generator use this path.
    pub fn discover() -> Self {
        Self::from_directories(&[])
    }

    fn from_directories(directories: &[PathBuf]) -> Self {
        let mut directories = directories.to_vec();
        if let Ok(executable) = std::env::current_exe()
            && let Some(parent) = executable.parent()
        {
            directories.push(parent.to_path_buf());
        }
        let mut version = None;
        let located = select_renderer(&directories, executable_on_path(), |path| {
            version = renderer_version(path);
            version.is_some()
        });
        Self::from_parts(located, version)
    }

    fn from_parts(located: Option<LocatedRenderer>, version: Option<String>) -> Self {
        match located {
            Some(located) => Self {
                state: AudioState::Available(located),
                version,
            },
            None => Self {
                state: AudioState::Missing,
                version: None,
            },
        }
    }

    /// The binary to run, when one was found.
    pub fn renderer(&self) -> Option<OpenMptRenderer> {
        match &self.state {
            AudioState::Available(located) => Some(OpenMptRenderer::new(located.binary.clone())),
            AudioState::Missing => None,
        }
    }

    /// The preparer for the inbound service. A missing tool gives the
    /// degrading preparer instead of an error (D-091).
    pub fn preparer(&self) -> OpenMptPreparer {
        match self.renderer() {
            Some(renderer) => OpenMptPreparer::new(renderer),
            None => OpenMptPreparer::unverified(),
        }
    }

    pub fn status(&self) -> AudioStatusDto {
        match &self.state {
            AudioState::Available(located) => {
                let version = self.version.clone().unwrap_or_default();
                let mut detail = match located.origin {
                    RendererOrigin::Bundled => {
                        "Audio previews use the copy bundled with this app.".to_string()
                    }
                    RendererOrigin::Path => {
                        "Audio previews use openmpt123 from PATH.".to_string()
                    }
                };
                detail.push_str(&version_suffix(&version));
                AudioStatusDto {
                    available: true,
                    origin: located.origin.as_str().to_string(),
                    version,
                    detail,
                }
            }
            AudioState::Missing => AudioStatusDto {
                available: false,
                origin: "missing".to_string(),
                version: String::new(),
                detail: "Install openmpt123 (or use the bundled copy) for preview. The A/B audio check is unverified until then.".to_string(),
            },
        }
    }
}

fn version_suffix(version: &str) -> String {
    if version.is_empty() {
        String::new()
    } else {
        format!(" {version}")
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioStatusDto {
    pub available: bool,
    /// `bundled`, `path`, or `missing`.
    pub origin: String,
    pub version: String,
    /// One host-facing sentence that says what is used or what is lost.
    pub detail: String,
}

impl AudioStatusDto {
    /// The fixed voice of the committed UI fixtures. Change it with the
    /// pinned renderer version in scripts/openmpt-sidecar.sh.
    pub fn fixture_bundled() -> Self {
        let version = "openmpt123 v0.8.9".to_string();
        Self {
            available: true,
            origin: "bundled".to_string(),
            version,
            detail: "Audio previews use the copy bundled with this app. openmpt123 v0.8.9"
                .to_string(),
        }
    }

    /// The state a test uses when no renderer matters.
    pub fn missing_for_test() -> Self {
        Self {
            available: false,
            origin: "missing".to_string(),
            version: String::new(),
            detail: "Install openmpt123 (or use the bundled copy) for preview. The A/B audio check is unverified until then.".to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn located(origin: RendererOrigin) -> LocatedRenderer {
        LocatedRenderer {
            binary: PathBuf::from("/usr/bin/openmpt123"),
            origin,
        }
    }
    // scenario: The bundled audio tool wins over PATH

    #[test]
    fn a_bundled_renderer_is_reported_as_bundled() {
        let support = AudioSupport::from_parts(
            Some(located(RendererOrigin::Bundled)),
            Some("openmpt123 v0.8.9".to_string()),
        );
        let status = support.status();
        assert!(status.available);
        assert_eq!(status.origin, "bundled");
        assert!(status.detail.contains("openmpt123 v0.8.9"));
        assert!(support.preparer().is_verified());
    }

    // scenario: The app names what is lost without the audio tool
    #[test]
    fn a_missing_renderer_still_gives_a_preparer() {
        let support = AudioSupport::from_parts(None, None);
        let status = support.status();
        assert!(!status.available);
        assert_eq!(status.origin, "missing");
        assert!(status.detail.contains("Install openmpt123"));
        assert!(status.detail.contains("for preview"), "{}", status.detail);
        assert!(
            status.detail.contains("The A/B audio check is unverified"),
            "{}",
            status.detail
        );
        assert!(!support.preparer().is_verified());
        assert!(support.renderer().is_none());
    }
    // scenario: The bot starts without the audio tool

    #[test]
    fn a_missing_renderer_still_prepares_a_module() {
        use swap_engine::DeliveryPreparer as _;
        use swap_files::FileKind;

        let support = AudioSupport::from_parts(None, None);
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
        let prepared = support
            .preparer()
            .prepare(&bytes, FileKind::Mod, "mod", &swap_files::NameGuard::none())
            .unwrap();
        assert!(!prepared.audio_verified);
        assert!(
            prepared
                .scrub_summary_json
                .contains("\"audio_checked\":false")
        );
    }

    #[test]
    fn the_preparer_uses_the_resolved_binary() {
        let support = AudioSupport::from_parts(Some(located(RendererOrigin::Path)), None);
        let renderer = support.renderer().unwrap();
        assert_eq!(
            renderer.binary(),
            std::path::Path::new("/usr/bin/openmpt123")
        );
    }
}
