//! Fuzz the attachment intake policy with in-memory bytes only (MSW-135).
//!
//! The target uses the zip branch: a traversal name, a symlink entry, a bomb,
//! and a malformed archive must all return an error, not panic.
#![no_main]

use libfuzzer_sys::fuzz_target;
use swap_files::FilePolicy;

fuzz_target!(|data: &[u8]| {
    let _ = FilePolicy::default().validate("pack.zip", data);
});
