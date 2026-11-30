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

#[cfg(test)]
mod tests {
    use super::no_more_extensions;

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
}
