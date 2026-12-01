use swap_files::{
    FileKind, ModuleFacts, NameGuard, OpenMptRenderer, PrepareError, ScrubError, module_facts,
    prepare_audio, prepare_module, sha256_hex,
};

/// Seconds rendered for the A/B audio comparison. A short window is enough to
/// detect a changed arrangement and keeps submission latency bounded.
pub const AB_SECONDS: u32 = 5;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedBytes {
    pub delivery: Vec<u8>,
    pub original_sha256: String,
    pub delivery_sha256: String,
    pub audio_verified: bool,
    pub scrub_summary_json: String,
    /// What the delivered file holds, measured once (D-102). `None` for an
    /// audio file and for a preparer that does not measure. A fact that the
    /// format or the sidecar cannot supply is `None` inside the facts.
    pub facts: Option<ModuleFacts>,
}

pub trait DeliveryPreparer: Send + Sync {
    /// `guard` holds the sender's own names. The scrub keeps the sample names
    /// and the instrument names, and blanks one that holds the sender's name
    /// (D-108).
    fn prepare(
        &self,
        bytes: &[u8],
        kind: FileKind,
        extension: &str,
        guard: &NameGuard,
    ) -> Result<PreparedBytes, PrepareError>;
}

/// Use in tests. The delivery bytes and the original bytes are the same.
#[derive(Debug, Default, Clone, Copy)]
pub struct PassthroughPreparer;

impl DeliveryPreparer for PassthroughPreparer {
    fn prepare(
        &self,
        bytes: &[u8],
        _kind: FileKind,
        _extension: &str,
        _guard: &NameGuard,
    ) -> Result<PreparedBytes, PrepareError> {
        let sha256 = sha256_hex(bytes);
        Ok(PreparedBytes {
            delivery: bytes.to_vec(),
            original_sha256: sha256.clone(),
            delivery_sha256: sha256,
            audio_verified: false,
            scrub_summary_json: "{}".to_string(),
            facts: None,
        })
    }
}

#[derive(Debug, Clone)]
pub struct OpenMptPreparer {
    renderer: Option<OpenMptRenderer>,
}

impl Default for OpenMptPreparer {
    fn default() -> Self {
        Self::new(OpenMptRenderer::default())
    }
}

impl OpenMptPreparer {
    pub fn new(renderer: OpenMptRenderer) -> Self {
        Self {
            renderer: Some(renderer),
        }
    }

    /// Scrub modules without the A/B audio check. The bot still starts and
    /// delivers; the host sees that audio is unverified (D-091).
    pub fn unverified() -> Self {
        Self { renderer: None }
    }

    pub fn discover() -> Result<Self, PrepareError> {
        Ok(Self::new(OpenMptRenderer::discover()?))
    }

    /// True when the A/B audio comparison can run.
    pub fn is_verified(&self) -> bool {
        self.renderer.is_some()
    }
}

impl DeliveryPreparer for OpenMptPreparer {
    fn prepare(
        &self,
        bytes: &[u8],
        kind: FileKind,
        extension: &str,
        guard: &NameGuard,
    ) -> Result<PreparedBytes, PrepareError> {
        let prepared = match kind {
            // Audio tags hold author and title text (MSW-182). Ogg is refused.
            FileKind::Wav | FileKind::Flac | FileKind::Mp3 | FileKind::Ogg => {
                prepare_audio(bytes, kind)?
            }
            // A zip hides names and unscrubbed modules; it is only for the
            // starter pack, never a seed or an edit (MSW-182).
            _ if !kind.is_module() => return Err(ScrubError::Unsupported(kind).into()),
            _ => match &self.renderer {
                Some(renderer) => {
                    prepare_module(renderer, bytes, kind, extension, AB_SECONDS, guard)?
                }
                None => swap_files::prepare_module_unverified(bytes, kind, guard)?,
            },
        };
        // D-102: measure the delivered bytes once, so the host-only summary
        // compares what one person received with what the next person gets.
        // Without the sidecar the size and the samples are still known.
        let facts = module_facts(
            self.renderer.as_ref().map(OpenMptRenderer::binary),
            &prepared.bytes,
            kind,
        );
        let audio_checked = matches!(kind, FileKind::Wav | FileKind::Flac | FileKind::Mp3)
            && prepared.audio_matches;
        let scrub_summary_json = if matches!(kind, FileKind::Wav | FileKind::Flac | FileKind::Mp3) {
            serde_json::json!({ "removed": prepared.summary.removed }).to_string()
        } else {
            scrub_summary_json(&prepared.summary, audio_checked)
        };
        Ok(PreparedBytes {
            delivery: prepared.bytes,
            original_sha256: prepared.original_sha256,
            delivery_sha256: prepared.sha256,
            audio_verified: prepared.audio_matches,
            scrub_summary_json,
            facts,
        })
    }
}

fn scrub_summary_json(summary: &swap_files::ScrubSummary, audio_checked: bool) -> String {
    serde_json::json!({
        "song_name": summary.song_name,
        "tracker_name": summary.tracker_name,
        "message_bytes": summary.message_bytes,
        "instrument_names": summary.instrument_names,
        "sample_names": summary.sample_names,
        "file_names": summary.file_names,
        "audio_checked": audio_checked,
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_passthrough_keeps_the_bytes() {
        let prepared = PassthroughPreparer
            .prepare(b"bytes", FileKind::Wav, "wav", &NameGuard::none())
            .unwrap();
        assert_eq!(prepared.delivery, b"bytes");
        assert_eq!(prepared.original_sha256, prepared.delivery_sha256);
        assert!(!prepared.audio_verified);
    }

    fn tagged_wav() -> Vec<u8> {
        let mut fmt = vec![1, 0, 1, 0];
        fmt.extend_from_slice(&8_000u32.to_le_bytes());
        fmt.extend_from_slice(&8_000u32.to_le_bytes());
        fmt.extend_from_slice(&[1, 0, 8, 0]);
        let mut body = b"WAVE".to_vec();
        for (id, chunk) in [
            (b"fmt ", fmt),
            (b"LIST", b"INFOIART\x0e\0\0\0Secret Artist\0".to_vec()),
            (b"data", vec![0x80; 64]),
        ] {
            body.extend_from_slice(id);
            body.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
            body.extend_from_slice(&chunk);
        }
        let mut bytes = b"RIFF".to_vec();
        bytes.extend_from_slice(&(body.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&body);
        bytes
    }

    #[test]
    fn an_audio_file_is_scrubbed_without_a_renderer() {
        let original = tagged_wav();
        let prepared = OpenMptPreparer::new(OpenMptRenderer::new("/nonexistent/openmpt123"))
            .prepare(&original, FileKind::Wav, "wav", &NameGuard::none())
            .unwrap();
        assert!(prepared.audio_verified);
        assert_ne!(prepared.delivery, original);
        assert!(
            !prepared
                .delivery
                .windows(13)
                .any(|window| window == b"Secret Artist")
        );
        assert_eq!(
            swap_files::wav_audio_data(&prepared.delivery).unwrap(),
            &[0x80; 64][..]
        );
        assert_eq!(prepared.original_sha256, sha256_hex(&original));
        assert_eq!(prepared.delivery_sha256, sha256_hex(&prepared.delivery));
        assert_eq!(prepared.scrub_summary_json, r#"{"removed":["LIST"]}"#);
    }

    #[test]
    fn an_ogg_file_is_refused() {
        let error = OpenMptPreparer::default()
            .prepare(b"OggS\0\x02", FileKind::Ogg, "ogg", &NameGuard::none())
            .unwrap_err();
        assert!(matches!(
            error,
            PrepareError::Scrub(swap_files::ScrubError::Unsupported(FileKind::Ogg))
        ));
    }

    #[test]
    fn a_zip_is_refused() {
        let error = OpenMptPreparer::default()
            .prepare(b"PK\x03\x04", FileKind::Zip, "zip", &NameGuard::none())
            .unwrap_err();
        assert!(matches!(
            error,
            PrepareError::Scrub(swap_files::ScrubError::Unsupported(FileKind::Zip))
        ));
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
        let preparer = OpenMptPreparer::unverified();
        assert!(!preparer.is_verified());
        let prepared = preparer
            .prepare(&bytes, FileKind::Mod, "mod", &NameGuard::none())
            .unwrap();
        assert!(!prepared.audio_verified);
        assert_ne!(prepared.original_sha256, prepared.delivery_sha256);
        assert!(prepared.scrub_summary_json.contains("\"song_name\":true"));
        assert!(
            prepared
                .scrub_summary_json
                .contains("\"audio_checked\":false")
        );
        assert!(prepared.delivery[..20].iter().all(|byte| *byte == 0));
    }

    // scenario: Metadata is scrubbed and checked
    #[test]
    fn a_module_is_scrubbed_and_audio_verified() {
        let Ok(renderer) = OpenMptRenderer::discover() else {
            return;
        };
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
        let prepared = OpenMptPreparer::new(renderer)
            .prepare(&bytes, FileKind::Mod, "mod", &NameGuard::none())
            .unwrap();
        assert!(prepared.audio_verified);
        assert_ne!(prepared.original_sha256, prepared.delivery_sha256);
        assert!(prepared.scrub_summary_json.contains("\"song_name\":true"));
        assert!(prepared.delivery[..20].iter().all(|byte| *byte == 0));
    }
}
