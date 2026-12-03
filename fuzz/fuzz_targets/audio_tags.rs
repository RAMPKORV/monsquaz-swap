//! Fuzz the audio tag scrub with in-memory bytes only (MSW-182).
//!
//! The first byte selects the audio kind; the rest is the file. The scrub
//! never reads outside the slice and must return an error, not panic. A scrub
//! that succeeds keeps the audio payload and is idempotent.
#![no_main]

use libfuzzer_sys::fuzz_target;
use swap_files::{FileKind, NameGuard, audio_payload, scrub_metadata};

const KINDS: [FileKind; 4] = [FileKind::Wav, FileKind::Flac, FileKind::Mp3, FileKind::Ogg];

fuzz_target!(|data: &[u8]| {
    let Some((selector, body)) = data.split_first() else {
        return;
    };
    let kind = KINDS[usize::from(*selector) % KINDS.len()];
    if let Ok(scrubbed) = scrub_metadata(body, kind, &NameGuard::none()) {
        assert_eq!(
            audio_payload(&scrubbed.bytes, kind).unwrap(),
            audio_payload(body, kind).unwrap()
        );
        let again = scrub_metadata(&scrubbed.bytes, kind, &NameGuard::none()).unwrap();
        assert_eq!(again.bytes, scrubbed.bytes);
    }
});
