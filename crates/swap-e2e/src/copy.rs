//! Checks for text that the bot shows to participants.
//!
//! A participant reads every time in their own zone, so a message carries a
//! Discord timestamp (`<t:SECONDS:f>`), never a raw epoch and never a time
//! labelled UTC. A message never shows an unrendered `{placeholder}`, prints
//! one deadline twice, or repeats a sentence.

use std::collections::HashSet;

/// The defects in one participant-facing message. Empty means the text passes.
pub fn copy_defects(text: &str) -> Vec<&'static str> {
    let mut defects = Vec::new();
    let plain = strip_mentions(&strip_timestamps(text));
    let tokens: Vec<&str> = plain
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .collect();
    for pair in tokens.windows(2) {
        if pair[1] == "UTC" && pair[0].chars().all(|c| c.is_ascii_digit()) {
            defects.push("a time labelled UTC");
        }
    }
    // A whole numeric token of nine digits or more is an epoch second. A hex
    // digest is one token with letters in it, so it never matches.
    if tokens
        .iter()
        .any(|token| token.len() >= 9 && token.chars().all(|c| c.is_ascii_digit()))
    {
        defects.push("a raw epoch number");
    }
    if has_placeholder(&plain) {
        defects.push("an unrendered {placeholder}");
    }
    if repeats_a_deadline(text) {
        defects.push("the same deadline twice");
    }
    if repeats_a_sentence(text) {
        defects.push("a repeated sentence");
    }
    defects.dedup();
    defects
}

/// True when one Discord timestamp value appears more than once. The same
/// deadline may not be printed in two forms in one message.
fn repeats_a_deadline(text: &str) -> bool {
    let mut seen = HashSet::new();
    for epoch in timestamps(text) {
        if !seen.insert(epoch) {
            return true;
        }
    }
    false
}

fn timestamps(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("<t:") {
        let tail = &rest[start + 3..];
        let Some(end) = tail.find('>') else {
            break;
        };
        let inner = &tail[..end];
        out.push(inner.split(':').next().unwrap_or(inner));
        rest = &tail[end + 1..];
    }
    out
}

/// True when two sentences in one message are the same text.
fn repeats_a_sentence(text: &str) -> bool {
    let mut seen = HashSet::new();
    for raw in text.split(['.', '!', '?', '\n']) {
        let sentence = raw
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        if sentence.len() < 8 {
            continue;
        }
        if !seen.insert(sentence) {
            return true;
        }
    }
    false
}

/// Words of the domain model that a participant never needs to learn. The host
/// app and the host channel can use them; a participant DM and a public post
/// cannot.
const INTERNAL_WORDS: &[&str] = &[
    "handoff",
    "assignment",
    "seen",
    "wave",
    "release",
    "cap",
    "commitment",
    "roster",
];

/// The defects in one message that a participant reads: the checks of
/// [`copy_defects`] and no internal word.
pub fn participant_copy_defects(text: &str) -> Vec<&'static str> {
    let mut defects = copy_defects(text);
    // The offer copy names the invariant in the owner's words: "counts as
    // seen". That one phrase is allowed; the word stays internal elsewhere.
    let plain = strip_timestamps(text).replace("counts as seen", "counts as used");
    let internal = plain
        .split(|c: char| !c.is_ascii_alphanumeric())
        // A track code is upper case letters and digits, such as `CAPS7`.
        .filter(|token| {
            !token
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
        })
        .map(str::to_lowercase)
        .any(|token| {
            INTERNAL_WORDS
                .iter()
                .any(|word| token == *word || token.strip_suffix('s') == Some(word))
        });
    if internal || plain.to_lowercase().contains("fill-in") {
        defects.push("an internal word");
    }
    defects
}

/// A channel, user, or role mention carries a long numeric id. It is not a
/// time, so the epoch scan ignores it.
fn strip_mentions(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        let tail = &rest[start + 1..];
        match tail.find('>') {
            Some(end) => rest = &tail[end + 1..],
            None => {
                out.push('<');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

fn strip_timestamps(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("<t:") {
        out.push_str(&rest[..start]);
        match rest[start..].find('>') {
            Some(end) => rest = &rest[start + end + 1..],
            None => {
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

fn has_placeholder(text: &str) -> bool {
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        let tail = &rest[start + 1..];
        if let Some(end) = tail.find('}') {
            let name = &tail[..end];
            if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return true;
            }
        }
        rest = tail;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::{copy_defects, participant_copy_defects};

    #[test]
    fn an_internal_word_fails_participant_copy() {
        for text in [
            "This assignment has used its extensions.",
            "The next offer can come with the next release.",
            "The host starts the event after the roster locks.",
            "Your season: 3 tracks seen.",
            "Commitment: abc.",
            "If the host needs a fill-in, the bot sends you an offer.",
            "You reached your handoff cap.",
            "Wave 2 is out.",
        ] {
            assert_eq!(
                participant_copy_defects(text),
                vec!["an internal word"],
                "{text}"
            );
        }
    }

    #[test]
    fn plain_participant_copy_passes() {
        assert!(
            participant_copy_defects(
                "You skipped track S7F3A. Someone else gets it. Claim before <t:1764412800:f>."
            )
            .is_empty()
        );
        // A track code is upper case and never one of the words.
        assert!(participant_copy_defects("Track CAPS7: done").is_empty());
    }

    #[test]
    fn a_channel_mention_is_not_a_raw_epoch() {
        assert!(
            copy_defects("Every track, every title, and all credits are in <#900000000000000012>.")
                .is_empty()
        );
    }

    #[test]
    fn a_discord_timestamp_passes() {
        assert!(copy_defects("Claim before <t:1764412800:f>.").is_empty());
    }

    #[test]
    fn the_same_deadline_twice_fails() {
        assert_eq!(
            copy_defects("Claim before <t:1764412800:f> (<t:1764412800:R>)."),
            vec!["the same deadline twice"]
        );
        // Two different times, such as an outage window, are not one deadline.
        assert!(
            copy_defects("The bot was offline from <t:1764412800:f> to <t:1764416400:f>.")
                .is_empty()
        );
    }

    #[test]
    fn a_repeated_sentence_fails() {
        assert_eq!(
            copy_defects("Your file is in. Send your seed here. Send your seed here."),
            vec!["a repeated sentence"]
        );
        // Short labels repeat without reading as a repeated instruction.
        assert!(copy_defects("Claim. Skip.").is_empty());
    }

    #[test]
    fn a_raw_epoch_and_a_utc_time_fail() {
        assert_eq!(
            copy_defects("Due at 1764412800 UTC."),
            vec!["a time labelled UTC", "a raw epoch number"]
        );
    }

    #[test]
    fn a_placeholder_fails() {
        assert_eq!(
            copy_defects("Choose between {minimum} and 20."),
            vec!["an unrendered {placeholder}"]
        );
    }

    #[test]
    fn a_sha256_is_not_an_epoch() {
        // A hex digest has letters between its digits, so no long digit run.
        assert!(copy_defects("SHA-256: 3f2a9c0b1234567890aa").is_empty());
    }
}
