//! File intake policy, module metadata scrub, A/B render validation, and the
//! content-addressed store.
//!
//! The scrub is conservative and format-aware. It removes identity text from
//! IT/MPTM/XM/S3M/MOD, rebuilds WAV/FLAC/MP3 without their tags, refuses Ogg,
//! and refuses a malformed header. The renderer runs in a
//! child process; a scrub is accepted only when the WAV audio data matches.

pub mod audio;
pub mod facts;
pub mod pack;
pub mod policy;
pub mod render;
pub mod scrub;
pub mod store;

pub use audio::audio_payload;
pub use facts::{InfoFacts, ModuleFacts, SampleFact, module_facts, parse_info};
pub use pack::{
    ModuleProfile, PackBaseline, PackReport, ReviewReason, SampleInfo, intake_report,
    module_profile, pack_baseline,
};
pub use policy::{
    DEFAULT_EXTENSIONS, DEFAULT_MAX_SIZE, FileError, FileKind, FilePolicy, MODULE_EXTENSIONS,
    PolicyOverrides, ValidatedFile, detect_kind, is_safe_extension, sha256_hex,
};
pub use render::{
    AbResult, LocatedRenderer, ModuleRenderer, OpenMptRenderer, PREVIEW_SECONDS, PrepareError,
    PreparedDelivery, RenderError, RendererOrigin, compare_audio, executable_on_path,
    prepare_audio, prepare_module, prepare_module_unverified, render_preview, renderer_file_name,
    renderer_version, select_renderer, wav_audio_data,
};
pub use scrub::{NameGuard, ScrubError, ScrubSummary, Scrubbed, scrub_metadata};
pub use store::{BlobStore, StoreError, StoredBlob};
