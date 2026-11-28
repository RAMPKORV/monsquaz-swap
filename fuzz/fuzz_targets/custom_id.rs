//! Fuzz the Discord custom-ID codec with in-memory bytes only (MSW-135).
//!
//! Valid UTF-8 goes to the parser. Invalid UTF-8 is refused before the codec,
//! because Discord sends strings, not bytes.
#![no_main]

use libfuzzer_sys::fuzz_target;
use swap_discord::CustomId;

fuzz_target!(|data: &[u8]| {
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = CustomId::parse(text);
    }
});
