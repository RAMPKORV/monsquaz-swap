//! Fuzz the DM link parser and the offline link checks with in-memory text
//! only (D-120). No target opens a socket.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    if let Some(link) = swap_discord::single_link(text) {
        assert_eq!(swap_discord::link_in(text), Some(link));
    }
    // D-123: a thread link is one link token plus at least one mention, and
    // the link is a token of the text.
    if let Some(link) = swap_discord::link::thread_link(text) {
        assert!(text.contains("<@"), "{text}");
        assert!(link.len() <= swap_discord::link::MAX_LINK_CHARS);
        assert!(text.contains(link));
    }
    if let Some(link) = swap_discord::link_in(text) {
        assert!(link.len() <= swap_discord::link::MAX_LINK_CHARS);
        if swap_discord::link_refusal(link).is_none() {
            // An accepted link has a name host, never an address in any
            // form (M2): the parsed host does not read as an address, and
            // its last label is not a number.
            let host = swap_discord::link_host(link).expect("an accepted link has a host");
            assert!(host.parse::<std::net::IpAddr>().is_err(), "{host}");
            let last = host.rsplit('.').next().unwrap_or_default();
            assert!(!last.is_empty() && !last.chars().all(|c| c.is_ascii_digit()), "{host}");
            assert!(!last.starts_with("0x"), "{host}");
        }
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
