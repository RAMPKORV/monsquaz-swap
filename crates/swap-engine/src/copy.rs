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
