//! Participant copy that more than one place sends.

/// The answer when a turn has no extension left.
pub(crate) fn no_more_extensions(track_code: &str, due_at: i64) -> String {
    format!(
        "No more extensions for track {track_code}. Send what you have before <t:{due_at}:f>, or ask the host."
    )
}

/// The answer when the host does not take a seed.
pub(crate) const SEED_NOT_ADDED: &str =
    "The host could not add your seed. You can still get a track to edit later. It arrives here.";
