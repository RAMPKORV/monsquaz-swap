//! Fuzz the DM link parser and the offline link checks with in-memory text
//! only (D-120). No target opens a socket.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    if let Some(link) = swap_discord::link_in(text) {
        assert!(link.len() <= swap_discord::link::MAX_LINK_CHARS);
        let _ = swap_discord::link_refusal(link);
        let file = swap_discord::DmAttachment::link(link);
        assert!(file.is_link());
        assert!(file.filename.len() <= 80);
        assert!(
            file.filename
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        );
        assert!(!file.filename.starts_with('.'));
    }
    if let Some(host) = swap_discord::link_host(text) {
        assert!(!host.is_empty());
        assert!(!host.contains('/') && !host.contains('@') && !host.contains('?'));
    }
});
