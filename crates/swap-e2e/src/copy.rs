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
    use super::copy_defects;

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
