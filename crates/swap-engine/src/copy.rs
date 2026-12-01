//! Participant copy that more than one place sends.

/// Put the event name first, so two swaps stay apart in a DM list (MSW-251).
/// A message that already names the event keeps its text.
pub(crate) fn name_event(event_name: &str, content: &str) -> String {
    let name = event_name.trim();
    if name.is_empty() || content.starts_with(name) {
        content.to_string()
    } else {
        format!("{name}: {content}")
    }
}

/// The answer when a turn has no extension left. A deadline that has already
/// passed is not a future action.
pub(crate) fn no_more_extensions(track_code: &str, due_at: i64, now: i64) -> String {
    if due_at > now {
        format!(
            "No more extensions for track {track_code}. Send what you have before <t:{due_at}:f>."
        )
    } else {
        format!(
            "No more extensions for track {track_code}. The edit deadline has passed. Send what you have here."
        )
    }
}

/// The answer when the host does not take a seed.
pub(crate) const SEED_NOT_ADDED: &str =
    "The host could not add your seed. You can still get a track to edit later. It arrives here.";

/// The three rules that every join-shaped DM states (D-104): the join DM, the
/// welcome of a person the host adds, and the late-seed receipt. One short
/// block, three sentences. It names nothing that the host can see.
pub fn join_rules() -> &'static str {
    "Three rules: your name stays secret until the reveal. You never get the track you seeded. Your name appears in the credits at the end."
}

/// The second-account rule in every join-shaped DM (MSW-302). The join card in
/// the channel says the same sentence, so a person who joins from the DM alone
/// reads it too.
pub fn second_account_rule() -> &'static str {
    "A second account counts as you only after the host links it."
}

/// `/swap join` when the participants are fixed (MSW-302). The host add is the
/// only way in, so the refusal names it.
pub fn join_refused_closed() -> &'static str {
    "There is no signup event open now. Ask the host to add you."
}

/// A seed DM with no event that takes a seed (MSW-302). The host add is the
/// only way in, so the refusal names it.
pub fn seed_refused_no_event() -> &'static str {
    "There is no active swap event for you. Ask the host to add you."
}

/// The one DM that a person who became a fill-in gets at the lock and at the
/// host add (MSW-302). It names the role, forbids a seed, and undoes the seed
/// ask in a starter pack that arrived before the lock.
pub fn fill_in_notice() -> &'static str {
    "You are a fill-in. Do not send a seed; a track may arrive when no one else can take it. If your starter pack asks for a seed, ignore that."
}

/// The confirmation before a skip on the track card (D-107). It names the two
/// costs: the turn is gone, and unsent work is lost.
pub fn skip_confirm(track_code: &str) -> String {
    format!(
        "Skip track {track_code}? Your turn is burned and the track goes on to the next person. Work you have not sent is lost."
    )
}

/// The answer when a person asks the host to restore them, twice (D-107).
pub fn restore_asked() -> &'static str {
    "You asked the host to restore you. You get a message here when the host decides."
}

/// The DM after one missed offer under the strike and cooldown preset
/// (MSW-299). It names the strike and its 24 h cost, then the way back.
pub fn offer_expired_cooldown(until: i64) -> String {
    format!(
        "Your offer expired. A missed offer is a strike: your next offer can come <t:{until}:R>, 24 hours from now. The Claim and Skip buttons in the old offer do nothing."
    )
}

/// The DM after a second missed offer pauses the person (MSW-299). The way
/// back is the participant's own command, not a host action.
pub fn offer_expired_paused() -> &'static str {
    "Your offer expired. That is the second strike, so your offers are paused. Press Resume on your track card, or type /swap resume."
}

/// The DM when the host decides what happens after a missed offer (MSW-299).
/// The copy does not promise an automatic next offer, because a person holds
/// the next step.
pub fn offer_expired_host_decides(track_code: &str) -> String {
    format!(
        "Your offer for track {track_code} expired. The host decides the next step; you will hear here."
    )
}

/// A file size in MB, as the interface says it. The
/// participant compares it with the limit in the same sentence (MSW-200).
pub fn megabytes(bytes: u64) -> String {
    let value = bytes as f64 / (1024.0 * 1024.0);
    if (value - value.round()).abs() < 0.05 {
        format!("{} MB", value.round() as u64)
    } else {
        format!("{value:.1} MB")
    }
}

/// The seeded formats of the event as one list: ".it, .xm or .wav".
pub fn format_list(allowed: &[String]) -> String {
    let formats: Vec<String> = allowed
        .iter()
        .map(|extension| format!(".{}", extension.trim_start_matches('.')))
        .collect();
    match formats.split_last() {
        None => "a track file".to_string(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} or {last}", rest.join(", ")),
    }
}

/// Each refused-seed sentence names the fact and the one change to make
/// (MSW-200). The participant never reads a generic "not allowed".
pub fn seed_refused_too_large(size: u64, limit: u64) -> String {
    format!(
        "That file is {}. This event takes up to {}. Send a smaller file.",
        megabytes(size),
        megabytes(limit)
    )
}

pub fn seed_refused_empty() -> String {
    "That file is empty. Export the track again and send the new file.".to_string()
}

pub fn seed_refused_no_extension() -> String {
    "That file name has no extension. Give it the extension your tracker uses, such as .it."
        .to_string()
}

pub fn seed_refused_extension(extension: &str, allowed: &[String]) -> String {
    format!(
        "This event does not take .{} files. Send {} instead.",
        extension,
        format_list(allowed)
    )
}

pub fn seed_refused_unknown() -> String {
    "The app does not know that file type. Export the track from your tracker again and send the new file."
        .to_string()
}

pub fn seed_refused_mismatch(extension: &str, detected: &str, detected_extension: &str) -> String {
    format!(
        "The file content is {detected}, but the name ends in .{extension}. Rename it to .{detected_extension}, or export the track again."
    )
}

pub fn seed_refused_name() -> String {
    "The app cannot use that file name. Rename the file and send it again.".to_string()
}

pub fn seed_refused_archive() -> String {
    "The app cannot open that archive safely. Send the track file itself, not a zip.".to_string()
}

pub fn seed_refused_unreadable() -> String {
    "The app cannot read that file. Export the track again from your tracker and send it."
        .to_string()
}

pub fn seed_refused_tags() -> String {
    "The app cannot remove the tags from that file. Export the track again and send it.".to_string()
}

pub fn seed_refused_audio() -> String {
    "The app cannot check the audio in that file. Export it again and send the new file."
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_future_deadline_names_one_time() {
        let text = no_more_extensions("S7F3A", 1_764_412_800, 1_764_400_000);
        assert_eq!(
            text,
            "No more extensions for track S7F3A. Send what you have before <t:1764412800:f>."
        );
        assert_eq!(text.matches("<t:").count(), 1);
    }

    #[test]
    fn a_past_deadline_says_it_passed() {
        let text = no_more_extensions("S7F3A", 1_764_400_000, 1_764_412_800);
        assert_eq!(
            text,
            "No more extensions for track S7F3A. The edit deadline has passed. Send what you have here."
        );
        assert!(!text.contains("<t:"));
    }

    #[test]
    fn a_size_names_the_actual_value_and_the_limit() {
        assert_eq!(megabytes(9_961_472), "9.5 MB");
        assert_eq!(megabytes(8_388_608), "8 MB");
        assert_eq!(
            seed_refused_too_large(9_961_472, 8_388_608),
            "That file is 9.5 MB. This event takes up to 8 MB. Send a smaller file."
        );
    }

    // scenario: The join DM states the three rules
    #[test]
    fn the_join_rules_name_secrecy_no_own_track_and_the_credit() {
        let rules = join_rules();
        assert!(
            rules.contains("your name stays secret until the reveal"),
            "{rules}"
        );
        assert!(
            rules.contains("You never get the track you seeded."),
            "{rules}"
        );
        assert!(
            rules.contains("Your name appears in the credits at the end."),
            "{rules}"
        );
        // D-104: the block says nothing about what the host can see.
        assert!(!rules.to_lowercase().contains("host"), "{rules}");
        assert!(
            second_account_rule().contains("the host links it"),
            "{}",
            second_account_rule()
        );
    }

    // scenario: A missed offer names the strike and its cost
    #[test]
    fn a_strike_names_the_cost_and_the_button_that_no_longer_works() {
        let text = offer_expired_cooldown(1_764_412_800);
        assert!(text.contains("strike"), "{text}");
        assert!(text.contains("24 hours"), "{text}");
        assert!(text.contains("<t:1764412800:R>"), "{text}");
        assert!(text.contains("do nothing"), "{text}");
        assert!(offer_expired_paused().contains("/swap resume"));
        assert!(!offer_expired_paused().contains("the host resumes you"));
        assert_eq!(
            offer_expired_host_decides("S7F3A"),
            "Your offer for track S7F3A expired. The host decides the next step; you will hear here."
        );
    }

    // scenario: A skip from the card asks before it burns the turn
    #[test]
    fn a_skip_confirm_names_the_burned_turn_and_the_lost_work() {
        let text = skip_confirm("S7F3A");
        assert!(text.starts_with("Skip track S7F3A?"), "{text}");
        assert!(text.contains("turn is burned"), "{text}");
        assert!(text.contains("the next person"), "{text}");
        assert!(text.contains("Work you have not sent is lost."), "{text}");
    }

    // scenario: A join after the lock names the host add
    #[test]
    fn both_join_refusals_name_the_host_add() {
        for text in [join_refused_closed(), seed_refused_no_event()] {
            assert!(text.ends_with("Ask the host to add you."), "{text}");
        }
    }

    #[test]
    fn a_fill_in_is_told_not_to_send_a_seed_and_to_ignore_the_pack() {
        let text = fill_in_notice();
        assert!(text.starts_with("You are a fill-in."), "{text}");
        assert!(text.contains("Do not send a seed"), "{text}");
        assert!(text.contains("ignore that"), "{text}");
    }

    #[test]
    fn a_format_list_reads_as_one_sentence() {
        assert_eq!(format_list(&[]), "a track file");
        assert_eq!(format_list(&["it".to_string()]), ".it");
        assert_eq!(
            format_list(&["it".to_string(), "xm".to_string(), "wav".to_string()]),
            ".it, .xm or .wav"
        );
    }
}
