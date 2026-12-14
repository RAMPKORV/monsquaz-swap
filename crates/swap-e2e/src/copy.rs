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
/// True when one time appears twice in one style, or more than twice. The
/// owner's deadline form `<t:X:F> (<t:X:R>)` names one time in two styles
/// (item 8), so it passes.
fn repeats_a_deadline(text: &str) -> bool {
    let mut seen = HashSet::new();
    let mut count: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for (epoch, style) in timestamps(text) {
        *count.entry(epoch).or_default() += 1;
        if !seen.insert((epoch, style)) || count[epoch] > 2 {
            return true;
        }
    }
    false
}

fn timestamps(text: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("<t:") {
        let tail = &rest[start + 3..];
        let Some(end) = tail.find('>') else {
            break;
        };
        let inner = &tail[..end];
        let mut parts = inner.split(':');
        let epoch = parts.next().unwrap_or(inner);
        out.push((epoch, parts.next().unwrap_or("f")));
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
    // The offer used to name the invariant in the owner's words: "counts as
    // seen". An old queued message may still say it; the word stays internal
    // everywhere else.
    let plain = strip_timestamps(text).replace("counts as seen", "counts as used");
    // D-086: a slash command carries no options. `/swap status` is the one
    // command a participant message can name (MSW-251); any other is a
    // syntax to memorise.
    if has_other_slash_command(&plain) {
        defects.push("a slash command");
    }
    // The deadline message used to say "press a time button" while the button
    // said Extend (MSW-251).
    if plain.to_lowercase().contains("time button") {
        defects.push("a button that does not exist");
    }
    // MSW-200: a refused seed must name the reason. The old sentence taught
    // nothing, so this exact sentence cannot come back.
    if plain
        .to_lowercase()
        .contains("not allowed. check the format and size")
    {
        defects.push("a refusal with no reason");
    }
    // The reveal DM deliberately names each track and its code. Every other
    // participant DM names a track by its title, or by "track" and the code.
    if !is_reveal_dm(text) && has_bare_track_code(&plain) {
        defects.push("a bare track code");
    }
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

/// The defects in one participant DM: the copy checks, and the event name in
/// the first line so two swaps stay apart in a phone's notification list
/// (MSW-251).
pub fn participant_dm_defects(text: &str, event_name: &str) -> Vec<&'static str> {
    let mut defects = participant_copy_defects(text);
    if !text.starts_with(event_name) {
        defects.push("no event name");
    }
    defects
}

/// True when the text names a slash command besides `/swap status`.
fn has_other_slash_command(text: &str) -> bool {
    let mut rest = text;
    while let Some(start) = rest.find("/swap ") {
        let tail = &rest[start + "/swap ".len()..];
        let command: String = tail
            .chars()
            .take_while(|character| character.is_ascii_alphabetic())
            .collect();
        if command != "status" {
            return true;
        }
        rest = tail;
    }
    false
}

/// The reveal DM starts with this sentence. It names titles and track codes,
/// so the code check allows it (D-045: the reveal publishes them).
fn is_reveal_dm(text: &str) -> bool {
    text.contains("the reveal is here.")
}

/// True when a track code stands alone. A code after "track" or "round" is
/// context for a reader; a bare code is syntax to memorise.
fn has_bare_track_code(text: &str) -> bool {
    let tokens: Vec<&str> = text
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .collect();
    tokens.iter().enumerate().any(|(index, token)| {
        if !looks_like_track_code(token) {
            return false;
        }
        !matches!(
            index
                .checked_sub(1)
                .and_then(|previous| tokens.get(previous))
                .map(|previous| previous.to_ascii_lowercase())
                .as_deref(),
            Some("track" | "round" | "code")
        )
    })
}

/// A code is 5 or 6 upper-case characters and digits. The app makes codes
/// that start with `S`; a legacy or test code carries a digit.
fn looks_like_track_code(token: &str) -> bool {
    let upper = token
        .chars()
        .all(|character| character.is_ascii_uppercase() || character.is_ascii_digit());
    if !upper || !(5..=6).contains(&token.len()) {
        return false;
    }
    (token.len() == 6 && token.starts_with('S'))
        || (token.chars().any(|c| c.is_ascii_digit())
            && token.chars().any(|c| c.is_ascii_uppercase()))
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
    use super::{copy_defects, participant_copy_defects, participant_dm_defects};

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
    fn a_slash_command_fails_participant_copy() {
        assert_eq!(
            participant_copy_defects("Run /swap join in the server."),
            vec!["a slash command"]
        );
        // /swap status is the one command a participant message can name.
        assert!(
            participant_copy_defects(
                "You will edit up to 4 tracks. Change that any time with /swap status."
            )
            .is_empty()
        );
    }

    #[test]
    fn a_button_label_that_does_not_exist_fails() {
        assert_eq!(
            participant_copy_defects(
                "The deadline has passed. Send your file, or press a time button for more time."
            ),
            vec!["a button that does not exist"]
        );
    }

    #[test]
    fn a_participant_dm_without_the_event_name_fails() {
        assert_eq!(
            participant_dm_defects(
                "A track for you. Claim it by <t:1764412800:f>.",
                "Test Swap"
            ),
            vec!["no event name"]
        );
        assert!(
            participant_dm_defects(
                "Test Swap: A track for you. Claim it by <t:1764412800:f>.",
                "Test Swap"
            )
            .is_empty()
        );
        // The reveal DM names the event in its first sentence.
        assert!(
            participant_dm_defects("Test Swap is live — the reveal is here.", "Test Swap")
                .is_empty()
        );
    }

    #[test]
    fn a_bare_track_code_fails_and_a_named_track_passes() {
        assert_eq!(
            participant_copy_defects("Due at S7F3A. Send it."),
            vec!["a bare track code"]
        );
        assert!(
            participant_copy_defects("You skipped track S7F3A. Someone else gets it.").is_empty()
        );
        // The reveal DM names titles, codes, and the seed owner on purpose
        // (D-105), in the one shape that the engine builds.
        assert!(
            participant_copy_defects(
                "Test Swap is live — the reveal is here.\n\nYou edited:\n• **Midnight Draft** — started by Mira.\n• Track S7F3A — started by Jonas."
            )
            .is_empty()
        );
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
    fn the_starter_pack_copy_passes() {
        let text = "Starter pack pack.zip. Use a tracker such as OpenMPT (free, openmpt.org). A tracker is a music app that edits these files.\n1. Open the zip and load the template in your tracker.\n2. Make one track and export it as .it.\n3. Send that one file here before <t:1764412800:f>.";
        assert_eq!(participant_copy_defects(text), Vec::<&str>::new());
    }

    #[test]
    fn the_offer_says_what_doing_nothing_costs() {
        // The offer is one line. The private explanation holds the outcome
        // of doing nothing, after the cost of a skip.
        let offer = "A track for you. Claim it by <t:1764412800:f>.";
        assert_eq!(copy_defects(offer), Vec::<&str>::new());
        let explanation = "Claim it and the file arrives. Change it, send it back. Skip uses your turn: you never get this track again. If you do nothing, the offer expires and you lose nothing.";
        assert_eq!(participant_copy_defects(explanation), Vec::<&str>::new());
    }

    #[test]
    fn a_reveal_dm_with_titles_and_the_seed_owner_passes() {
        let text = "Sunday Swap is live — the reveal is here.\n\nYou edited:\n• **Midnight Draft** — started by Mira.\n• Track S7F3A — started by Jonas.\n\nEvery track and all credits are in <#900000000000000012>. A track without a title keeps its code.";
        assert_eq!(participant_copy_defects(text), Vec::<&str>::new());
    }

    #[test]
    fn a_vague_seed_refusal_fails_the_guard() {
        // MSW-200: the old sentence named no reason, so it must not return.
        assert_eq!(
            participant_copy_defects("That seed file is not allowed. Check the format and size."),
            vec!["a refusal with no reason"]
        );
    }

    #[test]
    fn every_seed_refusal_sentence_passes_the_guard() {
        use swap_engine::copy::{
            seed_refused_archive, seed_refused_audio, seed_refused_empty, seed_refused_extension,
            seed_refused_mismatch, seed_refused_name, seed_refused_no_extension, seed_refused_tags,
            seed_refused_too_large, seed_refused_unknown, seed_refused_unreadable,
        };
        let formats = ["it".to_string(), "xm".to_string(), "wav".to_string()];
        for text in [
            seed_refused_too_large(9_961_472, 8_388_608),
            seed_refused_empty(),
            seed_refused_no_extension(&formats),
            seed_refused_extension("ogg", &formats),
            seed_refused_unknown(),
            seed_refused_mismatch("it", "an XM module", "xm", &formats),
            seed_refused_name(),
            seed_refused_archive(),
            seed_refused_unreadable(),
            seed_refused_tags(),
            seed_refused_audio(),
        ] {
            assert_eq!(
                participant_copy_defects(&text),
                Vec::<&str>::new(),
                "{text}"
            );
        }
    }

    #[test]
    fn a_discord_timestamp_passes() {
        assert!(copy_defects("Claim before <t:1764412800:f>.").is_empty());
    }

    #[test]
    fn the_same_deadline_twice_fails() {
        // The owner's form names one time in two styles (item 8).
        assert!(copy_defects("Due <t:1764412800:F> (<t:1764412800:R>).").is_empty());
        assert_eq!(
            copy_defects("Claim before <t:1764412800:f>. Due <t:1764412800:f>."),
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
