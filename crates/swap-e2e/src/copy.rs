//! Checks for text that the bot shows to participants.
//!
//! A participant reads every time in their own zone, so a message carries a
//! Discord timestamp (`<t:SECONDS:f>`), never a raw epoch and never a time
//! labelled UTC. A message never shows an unrendered `{placeholder}`.

/// The defects in one participant-facing message. Empty means the text passes.
pub fn copy_defects(text: &str) -> Vec<&'static str> {
    let mut defects = Vec::new();
    let plain = strip_timestamps(text);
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
    defects.dedup();
    defects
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
    let plain = strip_timestamps(text);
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

    /// The claim cap and the refused-seed copy: the participant reads a
    /// maximum and a reason, never an internal word.
    #[test]
    fn the_new_participant_copy_passes_the_guard() {
        for text in [
            "You will edit up to 8 tracks. They arrive one at a time. Want a lower limit?",
            "Pick the most tracks you want to edit. You can edit up to 8 tracks.",
            "Saved. You can edit up to 3 tracks. Now pick your region for quiet hours, or press Skip.",
            "This event has 8 editing rounds, so pick up to 8 tracks.",
            "Enter a whole number from 1 to 8.",
            "This event gives every person the same number of tracks. There is no lower limit to set.",
            "Signups are closed, so you cannot change the number of tracks now.",
            "You can edit up to 8 tracks; 2 so far.",
            "R15.it is 9.09 MiB. This swap accepts up to 8 MiB. Ask the host to raise the limit, or export with fewer samples.",
            "This swap accepts .it, .xm. R15.rar is a .rar file.",
            "R15.it is named .it but its content is .xm. Export it as .xm.",
            "The app cannot read R15.it as a tracker module. Export it again as .it.",
            "R15.it is empty. Export the track again, or send a different file.",
            "R15.zip is an archive the app cannot use. Send the module files, not a zip.",
        ] {
            assert_eq!(participant_copy_defects(text), Vec::<&str>::new(), "{text}");
        }
    }

    #[test]
    fn a_discord_timestamp_passes() {
        assert!(copy_defects("Claim before <t:1764412800:f> (<t:1764412800:R>).").is_empty());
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
