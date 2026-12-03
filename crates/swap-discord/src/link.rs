//! Direct file links in a DM (D-120).
//!
//! A participant can send a direct https link instead of an attachment. This
//! module finds the link in the message text and runs the checks that need no
//! network. The fetcher repeats the address check after DNS and after every
//! redirect. The link itself is never stored or forwarded.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use thiserror::Error;

/// The longest link the bot reads. A longer token is not a link.
pub const MAX_LINK_CHARS: usize = 2_048;

/// The most redirects the fetcher follows for one link.
pub const MAX_LINK_REDIRECTS: usize = 3;

/// The attachment id of a link. A Discord attachment id is a number, so this
/// id never collides with one.
pub const LINK_ATTACHMENT_ID: &str = "link";

/// Why the bot refuses a link before or during the download.
#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub enum LinkRefusal {
    /// Not a plain `https://host/...` link: another scheme, a login part, or
    /// no host.
    #[error("the link is not a plain https link")]
    NotHttps,
    /// A Discord CDN link. An attachment covers that case.
    #[error("the link points to Discord")]
    Discord,
    /// The host is a private, loopback, or link-local address.
    #[error("the link points to a private address")]
    PrivateAddress,
}

/// The first link in a message text, or `None`. The bot reads only one link
/// for each message. Discord's `<https://...>` form and trailing punctuation
/// are removed.
pub fn link_in(content: &str) -> Option<&str> {
    content.split_whitespace().find_map(|token| {
        let token = token.trim_start_matches(['<', '(', '"', '\'']);
        let token = token.trim_end_matches(['>', ')', '"', '\'', ',', '.', ';', '!', '?']);
        let lower = token.get(..8).map(str::to_ascii_lowercase);
        let is_link = lower.as_deref() == Some("https://")
            || lower
                .as_deref()
                .is_some_and(|start| start.starts_with("http://"));
        (is_link && token.len() <= MAX_LINK_CHARS).then_some(token)
    })
}

/// The host of an `https://` link, in lowercase, without a port. `None` when
/// the link is not a plain https link.
pub fn link_host(url: &str) -> Option<String> {
    if url.len() > MAX_LINK_CHARS || !url.get(..8)?.eq_ignore_ascii_case("https://") {
        return None;
    }
    let rest = &url[8..];
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') || authority.contains('\\') {
        return None;
    }
    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        let (host, after) = bracketed.split_once(']')?;
        if !(after.is_empty() || after.starts_with(':')) {
            return None;
        }
        host
    } else {
        authority.split(':').next().unwrap_or_default()
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty()
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':'))
    {
        return None;
    }
    Some(host)
}

/// The checks that need no network. `None` means the fetcher can try.
pub fn link_refusal(url: &str) -> Option<LinkRefusal> {
    let Some(host) = link_host(url) else {
        return Some(LinkRefusal::NotHttps);
    };
    if is_discord_host(&host) {
        return Some(LinkRefusal::Discord);
    }
    if host == "localhost" || host.ends_with(".localhost") {
        return Some(LinkRefusal::PrivateAddress);
    }
    if let Ok(ip) = host.parse::<IpAddr>()
        && !is_public_ip(ip)
    {
        return Some(LinkRefusal::PrivateAddress);
    }
    None
}

fn is_discord_host(host: &str) -> bool {
    ["discordapp.com", "discordapp.net", "discord.com"]
        .iter()
        .any(|domain| host == *domain || host.ends_with(&format!(".{domain}")))
}

/// True for an address on the public internet. Private, loopback,
/// link-local, shared, documentation, multicast, and reserved ranges are not
/// public.
pub fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_public_v4(ip),
        IpAddr::V6(ip) => is_public_v6(ip),
    }
}

fn is_public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || ip.is_multicast()
        || a == 0
        || (a == 100 && (64..128).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (b == 18 || b == 19))
        || a >= 240)
}

fn is_public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_v4(v4);
    }
    let segments = ip.segments();
    // NAT64 (64:ff9b::/96) carries an IPv4 address in the low 32 bits.
    if segments[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        let [.., high, low] = segments;
        return is_public_v4(Ipv4Addr::from((u32::from(high) << 16) | u32::from(low)));
    }
    !(ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_multicast()
        || (segments[0] & 0xfe00) == 0xfc00
        || (segments[0] & 0xffc0) == 0xfe80
        || (segments[0] == 0x2001 && segments[1] == 0x0db8))
}

/// A safe file name from the last path part of a link. Only letters, digits,
/// `.`, `_`, and `-` stay; the name holds at most 80 characters. The intake
/// still checks the bytes.
pub fn link_filename(url: &str) -> String {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .get(8..)
        .unwrap_or_default();
    let last = path.split_once('/').map_or("", |(_, path)| path);
    let last = last.rsplit('/').next().unwrap_or_default();
    let clean: String = last
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let clean = clean.trim_start_matches('.');
    let start = clean.len().saturating_sub(80);
    let clean = &clean[start..];
    if clean.is_empty() {
        "link.bin".to_string()
    } else {
        clean.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_link_in_a_message_is_found() {
        assert_eq!(
            link_in("here it is: <https://files.example.com/a.it>."),
            Some("https://files.example.com/a.it")
        );
        assert_eq!(
            link_in("HTTPS://x.example/a.xm and https://y.example/b.xm"),
            Some("HTTPS://x.example/a.xm")
        );
        assert_eq!(
            link_in("http://x.example/a.xm"),
            Some("http://x.example/a.xm")
        );
        assert_eq!(link_in("no link here, ftp://x"), None);
        assert_eq!(link_in(""), None);
    }

    #[test]
    fn only_a_plain_public_https_link_passes() {
        assert_eq!(link_refusal("https://files.example.com/a.it?dl=1"), None);
        assert_eq!(
            link_refusal("http://files.example.com/a.it"),
            Some(LinkRefusal::NotHttps)
        );
        assert_eq!(
            link_refusal("https://user:pw@files.example.com/a.it"),
            Some(LinkRefusal::NotHttps)
        );
        assert_eq!(link_refusal("https:///a.it"), Some(LinkRefusal::NotHttps));
        assert_eq!(
            link_refusal("https://cdn.discordapp.com/attachments/1/2/a.it"),
            Some(LinkRefusal::Discord)
        );
        assert_eq!(
            link_refusal("https://media.discordapp.net/a.it"),
            Some(LinkRefusal::Discord)
        );
        for private in [
            "https://localhost/a.it",
            "https://127.0.0.1/a.it",
            "https://10.1.2.3:8443/a.it",
            "https://192.168.0.1/a.it",
            "https://169.254.169.254/latest",
            "https://[::1]/a.it",
            "https://[fe80::1]/a.it",
            "https://[::ffff:127.0.0.1]/a.it",
            "https://[fd00::1]/a.it",
            "https://100.64.0.1/a.it",
            "https://0.0.0.0/a.it",
        ] {
            assert_eq!(
                link_refusal(private),
                Some(LinkRefusal::PrivateAddress),
                "{private}"
            );
        }
    }

    #[test]
    fn public_addresses_are_public() {
        assert!(is_public_ip("93.184.216.34".parse().unwrap()));
        assert!(is_public_ip("2606:4700::1111".parse().unwrap()));
        assert!(!is_public_ip("64:ff9b::7f00:1".parse().unwrap()));
    }

    #[test]
    fn a_dm_without_an_attachment_carries_one_link_file() {
        use crate::{DmAttachment, InboundDm, MessageId};
        let link = InboundDm {
            message_id: MessageId::new("m-1"),
            content: "here: https://files.example.com/a.it".to_string(),
            attachments: Vec::new(),
        };
        let files = link.files();
        assert_eq!(files.len(), 1);
        assert!(files[0].is_link());
        assert_eq!(files[0].filename, "a.it");

        let attached = DmAttachment {
            id: "1".to_string(),
            filename: "b.it".to_string(),
            size: 1,
            url: "https://cdn.discordapp.com/attachments/1/2/b.it".to_string(),
        };
        let both = InboundDm {
            attachments: vec![attached.clone()],
            ..link
        };
        assert_eq!(both.files(), vec![attached], "an attachment wins");
    }

    #[test]
    fn a_link_filename_is_safe() {
        assert_eq!(
            link_filename("https://files.example.com/x/My%20Song.it?dl=1"),
            "My_20Song.it"
        );
        assert_eq!(link_filename("https://files.example.com/"), "link.bin");
        assert_eq!(link_filename("https://files.example.com"), "link.bin");
        assert_eq!(link_filename("https://e.example/../..%2f.it"), "_2f.it");
        assert!(link_filename(&format!("https://e.example/{}.it", "a".repeat(200))).len() <= 80);
    }
}
