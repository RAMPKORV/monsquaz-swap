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

/// The whole message text when it is one link and nothing else, or `None`
/// (D-121). Whitespace and Discord's `<https://...>` form are allowed. A chat
/// message that holds a link among other words is not a file.
pub fn single_link(content: &str) -> Option<&str> {
    let mut tokens = content.split_whitespace();
    let token = tokens.next()?;
    if tokens.next().is_some() {
        return None;
    }
    link_in(token)
}

/// The link of a thread message that mentions the bot and holds only a link
/// (D-123). The bot has no Message Content intent, so Discord shows it the
/// text only because of the mention. Mention tokens (`<@id>`, `<@!id>`) are
/// removed; the rest follows the DM rule in [`single_link`].
pub fn thread_link(content: &str) -> Option<&str> {
    let is_mention = |token: &str| {
        token
            .strip_prefix("<@")
            .and_then(|rest| rest.strip_suffix('>'))
            .map(|id| id.trim_start_matches('!'))
            .is_some_and(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()))
    };
    let (mentions, rest): (Vec<&str>, Vec<&str>) = content
        .split_whitespace()
        .partition(|token| is_mention(token));
    match (mentions.is_empty(), rest.as_slice()) {
        (false, [token]) => link_in(token),
        _ => None,
    }
}

/// The parsed host of a link, as the HTTP client sees it. The `url` crate
/// turns `2130706433`, `0x7f000001`, `127.1` and `0177.0.0.1` into the IP
/// address `127.0.0.1`, so every check reads this form, never the raw text.
enum LinkHost {
    Name(String),
    Address(IpAddr),
}

/// A trailing dot in any form that a name resolver may drop. The URL parser
/// accepts the Unicode full stops in a name, so the check normalizes them too.
fn trim_trailing_dots(name: &str) -> &str {
    name.trim_end_matches(['.', '\u{3002}', '\u{ff0e}', '\u{ff61}', '\u{fe52}'])
}

fn parse_link(url: &str) -> Option<LinkHost> {
    if url.len() > MAX_LINK_CHARS {
        return None;
    }
    let parsed = url::Url::parse(url).ok()?;
    if parsed.scheme() != "https" || !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    match parsed.host()? {
        url::Host::Domain(name) => {
            let name = trim_trailing_dots(name).to_ascii_lowercase();
            if name.is_empty() {
                return None;
            }
            // A name with extra dots or a Unicode full stop still reads as
            // an address. Re-parse the trimmed name so the caller sees the
            // address form, never the raw text.
            match url::Host::parse(&name).ok()? {
                url::Host::Ipv4(ip) => Some(LinkHost::Address(IpAddr::V4(ip))),
                url::Host::Ipv6(ip) => Some(LinkHost::Address(IpAddr::V6(ip))),
                url::Host::Domain(_) => Some(LinkHost::Name(name)),
            }
        }
        url::Host::Ipv4(ip) => Some(LinkHost::Address(IpAddr::V4(ip))),
        url::Host::Ipv6(ip) => Some(LinkHost::Address(IpAddr::V6(ip))),
    }
}

/// The host of an `https://` link, in lowercase, without a port or
/// brackets. An address host is in its normal form. `None` when the link is
/// not a plain https link.
pub fn link_host(url: &str) -> Option<String> {
    Some(match parse_link(url)? {
        LinkHost::Name(name) => name,
        LinkHost::Address(ip) => ip.to_string(),
    })
}

/// The checks that need no network. `None` means the fetcher can try. A link
/// with an address instead of a name is always refused: a file host has a
/// name, and an address skips the DNS check in the fetcher.
pub fn link_refusal(url: &str) -> Option<LinkRefusal> {
    let host = match parse_link(url) {
        None => return Some(LinkRefusal::NotHttps),
        Some(LinkHost::Address(_)) => return Some(LinkRefusal::PrivateAddress),
        Some(LinkHost::Name(name)) => name,
    };
    if is_discord_host(&host) {
        return Some(LinkRefusal::Discord);
    }
    if host == "localhost" || host.ends_with(".localhost") {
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

fn v4_from(high: u16, low: u16) -> Ipv4Addr {
    Ipv4Addr::from((u32::from(high) << 16) | u32::from(low))
}

/// Only global unicast (2000::/3) is public, less its special blocks. An
/// address that carries an IPv4 address is judged by that address.
fn is_public_v6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_v4(v4);
    }
    let segments = ip.segments();
    // NAT64 (64:ff9b::/96) carries an IPv4 address in the low 32 bits.
    if segments[..6] == [0x64, 0xff9b, 0, 0, 0, 0] {
        return is_public_v4(v4_from(segments[6], segments[7]));
    }
    // 6to4 (2002::/16) carries an IPv4 address in bits 16 to 47.
    if segments[0] == 0x2002 {
        return is_public_v4(v4_from(segments[1], segments[2]));
    }
    // ISATAP places an IPv4 address in the interface identifier, after a
    // `0000` or `0200` marker. A host with an ISATAP interface routes the
    // address to the embedded IPv4, so judge it by that address.
    let isatap = (segments[4] == 0 || segments[4] == 0x0200) && segments[5] == 0x5efe;
    if isatap && !is_public_v4(v4_from(segments[6], segments[7])) {
        return false;
    }
    let global_unicast = (segments[0] & 0xe000) == 0x2000;
    // 2001::/23 holds Teredo (2001::/32) and other IETF special blocks.
    let ietf_special = segments[0] == 0x2001 && segments[1] < 0x0200;
    let documentation = (segments[0] == 0x2001 && segments[1] == 0x0db8)
        || (segments[0] == 0x3fff && segments[1] < 0x1000);
    global_unicast && !ietf_special && !documentation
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
    let start = clean.len().saturating_sub(80);
    let clean = clean[start..].trim_start_matches('.');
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
        assert_eq!(link_refusal("https://"), Some(LinkRefusal::NotHttps));
        assert_eq!(
            link_refusal("https://:443/a.it"),
            Some(LinkRefusal::NotHttps)
        );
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

    // scenario: The bot refuses a link to a private address
    #[test]
    fn an_address_in_any_form_is_refused() {
        for url in [
            "https://2130706433/a.it",
            "https://0x7f000001/a.it",
            "https://127.1/a.it",
            "https://0177.0.0.1:8443/a.it",
            "https://10.1/a.it",
            "https://0xa.1.2.3/a.it",
            "https://127.0.0.1./a.it",
            "https://127.0.0.1../a.it",
            "https://10.1../a.it",
            "https://2130706433../a.it",
            "https://0x7f000001../a.it",
            "https://127.0.0.1\u{3002}\u{3002}/a.it",
            "https://[::7f00:1]/a.it",
            "https://[2002:7f00:1::]/a.it",
            "https://[2001::1]/a.it",
            "https://[fec0::1]/a.it",
            "https://[64:ff9b::a00:1]/a.it",
            // A public address is refused too: a file host has a name.
            "https://93.184.216.34/a.it",
            "https://[2606:4700::1111]/a.it",
        ] {
            assert_eq!(
                link_refusal(url),
                Some(LinkRefusal::PrivateAddress),
                "{url}"
            );
        }
        assert_eq!(
            link_host("https://2130706433/a.it").as_deref(),
            Some("127.0.0.1")
        );
        assert_eq!(link_host("https://[::1]:8443/").as_deref(), Some("::1"));
        assert_eq!(
            link_host("https://Files.Example.COM./a").as_deref(),
            Some("files.example.com")
        );
        assert_eq!(
            link_host("https://127.0.0.1../a").as_deref(),
            Some("127.0.0.1")
        );
    }

    #[test]
    fn public_addresses_are_public() {
        for public in [
            "93.184.216.34",
            "2606:4700::1111",
            "2002:5db8:d822::1",
            "64:ff9b::5db8:d822",
            "2001:4860:1:1:0:5efe:5db8:d822",
            "2001:4860:1:1:200:5efe:5db8:d822",
        ] {
            assert!(is_public_ip(public.parse().unwrap()), "{public}");
        }
        for private in [
            "64:ff9b::7f00:1",
            "64:ff9b:1::1",
            "::",
            "::1",
            "::7f00:1",
            "::5db8:d822",
            "::ffff:10.0.0.1",
            "2001:4860:1:1:0:5efe:a00:1",
            "2001:4860:1:1:200:5efe:a9fe:a9fe",
            "fe80::5efe:a00:1",
            "fe80::200:5efe:a00:1",
            "2002:c0a8:1::1",
            "2002:7f00:1::",
            "2001::1",
            "2001:0:4136:e378::1",
            "2001:db8::1",
            "3fff::1",
            "fc00::1",
            "fd12::1",
            "fe80::1",
            "fec0::1",
            "ff02::1",
            "100::1",
        ] {
            assert!(!is_public_ip(private.parse().unwrap()), "{private}");
        }
    }

    #[test]
    fn only_a_message_that_is_one_link_carries_a_link() {
        assert_eq!(
            single_link("  <https://files.example.com/a.it>\n"),
            Some("https://files.example.com/a.it")
        );
        assert_eq!(
            single_link("https://files.example.com/a.it"),
            Some("https://files.example.com/a.it")
        );
        assert_eq!(
            single_link("inspired by https://files.example.com/a.it"),
            None
        );
        assert_eq!(
            single_link("https://a.example/a.it https://b.example/b.it"),
            None
        );
        assert_eq!(single_link(""), None);
    }

    #[test]
    fn a_dm_without_an_attachment_carries_one_link_file() {
        use crate::{DmAttachment, InboundDm, MessageId};
        let link = InboundDm {
            author_id: None,
            message_id: MessageId::new("m-1"),
            content: " <https://files.example.com/a.it>\n".to_string(),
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

        let chat = InboundDm {
            author_id: None,
            message_id: MessageId::new("m-2"),
            content: "inspired by https://files.example.com/a.it".to_string(),
            attachments: Vec::new(),
        };
        assert!(chat.files().is_empty(), "a link among words is not a file");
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
        // A dot before the 80-character cut must not survive as a leading dot.
        let boundary = format!("https://e.example/{}.{}", "a".repeat(100), "b".repeat(79));
        let name = link_filename(&boundary);
        assert!(!name.starts_with('.'), "{name}");
        assert!(name.len() <= 80, "{name}");
    }
}
