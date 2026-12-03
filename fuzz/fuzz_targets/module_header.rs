//! Fuzz the module-header parser with in-memory bytes only (MSW-135).
//!
//! The first byte selects the module kind; the rest is the file. The scrub
//! never reads or writes outside the slice and must return an error, not panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use swap_files::{FileKind, NameGuard, scrub_metadata};

const KINDS: [FileKind; 7] = [
    FileKind::It,
    FileKind::Mptm,
    FileKind::Xm,
    FileKind::S3m,
    FileKind::Mtm,
    FileKind::SixSixNine,
    FileKind::Mod,
];

fuzz_target!(|data: &[u8]| {
    let Some((selector, body)) = data.split_first() else {
        return;
    };
    let kind = KINDS[usize::from(*selector) % KINDS.len()];
    if let Ok(scrubbed) = scrub_metadata(body, kind, &NameGuard::none()) {
        assert_eq!(scrubbed.bytes.len(), body.len());
    }
});
