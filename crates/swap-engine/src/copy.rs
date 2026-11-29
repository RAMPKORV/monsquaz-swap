//! Participant copy that more than one place sends.

use swap_files::FileError;

use crate::engine::EngineError;
use crate::settings::EventSettings;

/// The answer when a turn has no extension left.
pub(crate) fn no_more_extensions(track_code: &str, due_at: i64) -> String {
    format!(
        "No more extensions for track {track_code}. Send what you have before <t:{due_at}:f>, or ask the host."
    )
}

/// The answer when the host does not take a seed.
pub(crate) const SEED_NOT_ADDED: &str =
    "The host could not add your seed. You can still get a track to edit later. It arrives here.";

/// One plain sentence for one refused seed. It names the fact and the fix, so
/// the participant can act without asking the host what went wrong. The host
/// alert repeats it.
pub(crate) fn seed_refusal(file: &str, error: &EngineError, settings: &EventSettings) -> String {
    let formats = settings
        .allowed_extensions
        .iter()
        .map(|extension| format!(".{extension}"))
        .collect::<Vec<_>>()
        .join(", ");
    let format = extension_of(file)
        .map(|extension| format!(".{extension}"))
        .unwrap_or_else(|| formats.clone());
    match error {
        EngineError::File(FileError::TooLarge { size, max }) => format!(
            "{file} is {}. This swap accepts up to {}. Ask the host to raise the limit, or export with fewer samples.",
            mib(*size),
            mib(*max)
        ),
        EngineError::File(FileError::UnsupportedExtension(extension)) => {
            format!("This swap accepts {formats}. {file} is a .{extension} file.")
        }
        EngineError::File(FileError::TypeMismatch {
            extension,
            detected,
        }) => {
            let detected = detected
                .extension()
                .map(|extension| format!(".{extension}"))
                .unwrap_or_else(|| "other".to_string());
            format!(
                "{file} is named .{extension} but its content is {detected}. Export it as {detected}."
            )
        }
        EngineError::File(FileError::Empty) => {
            format!("{file} is empty. Export the track again, or send a different file.")
        }
        EngineError::File(FileError::UnsafeArchive(_)) => {
            format!("{file} is an archive the app cannot use. Send the module files, not a zip.")
        }
        EngineError::File(FileError::InvalidName) => {
            "The app cannot use the name of that file. Export the track again with a plain name."
                .to_string()
        }
        // An unreadable module, a missing extension, or an unknown type.
        _ => {
            format!("The app cannot read {file} as a tracker module. Export it again as {format}.")
        }
    }
}

/// The host alert for one refused seed: who, which file, why, and the two
/// actions that help.
pub(crate) fn refused_seed_alert(display_name: &str, user_id: &str, reason: &str) -> String {
    format!(
        "Seed refused for {display_name} ({user_id}).\n{reason}\nHost actions: ask {display_name} to export the track again, or change the format and size limits in Settings."
    )
}

fn extension_of(file: &str) -> Option<String> {
    file.rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .filter(|extension| !extension.is_empty())
}

/// A size in MiB with at most two decimals, for a person to read.
fn mib(bytes: u64) -> String {
    let value = bytes as f64 / (1024.0 * 1024.0);
    let text = format!("{value:.2}");
    format!("{} MiB", text.trim_end_matches('0').trim_end_matches('.'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use swap_files::FileKind;

    fn settings() -> EventSettings {
        EventSettings {
            max_file_bytes: 8 * 1024 * 1024,
            allowed_extensions: vec!["it".to_string(), "xm".to_string()],
            ..EventSettings::default()
        }
    }

    #[test]
    fn a_large_seed_names_the_size_the_limit_and_two_fixes() {
        let text = seed_refusal(
            "R15.it",
            &EngineError::File(FileError::TooLarge {
                size: 9_532_000,
                max: 8 * 1024 * 1024,
            }),
            &settings(),
        );
        assert_eq!(
            text,
            "R15.it is 9.09 MiB. This swap accepts up to 8 MiB. Ask the host to raise the limit, or export with fewer samples."
        );
    }

    #[test]
    fn a_wrong_extension_names_the_allowed_list_and_the_file() {
        let text = seed_refusal(
            "R15.rar",
            &EngineError::File(FileError::UnsupportedExtension("rar".to_string())),
            &settings(),
        );
        assert_eq!(text, "This swap accepts .it, .xm. R15.rar is a .rar file.");
    }

    #[test]
    fn a_content_mismatch_names_the_detected_module_and_the_export() {
        let text = seed_refusal(
            "R15.it",
            &EngineError::File(FileError::TypeMismatch {
                extension: "it".to_string(),
                detected: FileKind::Xm,
            }),
            &settings(),
        );
        assert_eq!(
            text,
            "R15.it is named .it but its content is .xm. Export it as .xm."
        );
    }

    #[test]
    fn an_unreadable_seed_names_the_export_format() {
        let text = seed_refusal(
            "R15.it",
            &EngineError::Prepare(swap_files::PrepareError::Render(
                swap_files::RenderError::Failed("unreadable".to_string()),
            )),
            &settings(),
        );
        assert_eq!(
            text,
            "The app cannot read R15.it as a tracker module. Export it again as .it."
        );
    }

    #[test]
    fn empty_and_zip_seeds_keep_their_own_sentence() {
        let empty = seed_refusal("R15.it", &EngineError::File(FileError::Empty), &settings());
        assert_eq!(
            empty,
            "R15.it is empty. Export the track again, or send a different file."
        );
        let zip = seed_refusal(
            "R15.zip",
            &EngineError::File(FileError::UnsafeArchive("too many entries".to_string())),
            &settings(),
        );
        assert_eq!(
            zip,
            "R15.zip is an archive the app cannot use. Send the module files, not a zip."
        );
    }

    #[test]
    fn a_size_below_one_mib_keeps_its_decimals() {
        assert_eq!(mib(512 * 1024), "0.5 MiB");
        assert_eq!(mib(20 * 1024 * 1024), "20 MiB");
    }
}
