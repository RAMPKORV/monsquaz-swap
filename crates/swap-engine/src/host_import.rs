//! Host import with explicit overrides (MSW-118).
//!
//! The host can add a file for a participant after the deadline. The same
//! intake applies (MSW-201). When the policy refuses the file, the host may
//! import it anyway, once, after an explicit override. The override names the
//! rule and a short reason. The audit log records both. Nothing is remembered
//! for the next file: policy runs again.
//!
//! An unreadable or corrupt file is not a policy choice. The host cannot
//! override it; the participant must send it again.

use swap_db::{AssignmentRepo, Db, FileRepo};
use swap_files::{
    BlobStore, FileError, intake_report, module_profile, pack_baseline, policy::detect_kind,
};

use crate::engine::{EngineError, event_pack, load_event, parse_settings};
use crate::settings::{EventSettings, PackType};

/// The policy rule that the host overrides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportRule {
    /// The file is over the event's size cap.
    SizeCap,
    /// The file is another module type than the event's format.
    Format,
    /// The starter pack check flags a sample or an instrument.
    PackCheck,
}

impl ImportRule {
    pub const ALL: [Self; 3] = [Self::SizeCap, Self::Format, Self::PackCheck];

    /// The stable value in the audit log and the host command.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SizeCap => "size cap",
            Self::Format => "event format",
            Self::PackCheck => "starter pack check",
        }
    }

    /// The words in the confirm and the handover sheet.
    pub fn label(self) -> &'static str {
        match self {
            Self::SizeCap => "the size cap",
            Self::Format => "the event format",
            Self::PackCheck => "the starter pack check",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|rule| rule.as_str() == value.trim())
    }
}

/// The short list of reasons that the host picks from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportReason {
    ParticipantCannotFix,
    FileIsCorrect,
    Other,
}

impl ImportReason {
    pub const ALL: [Self; 3] = [Self::ParticipantCannotFix, Self::FileIsCorrect, Self::Other];

    /// The stable value in the audit log and the host command.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::ParticipantCannotFix => "participant cannot fix it",
            Self::FileIsCorrect => "file is correct",
            Self::Other => "other",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|reason| reason.as_str() == value.trim())
    }
}

/// One explicit override for one import. It is never stored as a setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostImportOverride {
    pub rule: ImportRule,
    pub reason: ImportReason,
}

/// Why the policy refuses one file, with the facts that the confirm shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportRefusal {
    pub rule: ImportRule,
    pub detail: String,
}

impl ImportRefusal {
    /// The question that the host answers before the import.
    pub fn question(&self) -> String {
        format!(
            "This file breaks {}. {} Import it anyway?",
            self.rule.label(),
            self.detail
        )
    }
}

/// The policy refusal for one file, or `None` when the file passes.
///
/// The host calls this before the confirm, so the confirm names the exact
/// rule. An unreadable file returns an error: it is not a policy choice.
pub fn host_import_refusal(
    db: &Db,
    store: &BlobStore,
    event_id: &str,
    user_id: &str,
    filename: &str,
    bytes: &[u8],
) -> Result<Option<ImportRefusal>, EngineError> {
    let event = load_event(db, event_id)?;
    let settings = parse_settings(&event)?;
    let assignment = AssignmentRepo::latest_for_participant(db.conn(), event_id, user_id)?
        .ok_or(EngineError::NoActiveAssignment)?;
    let current = FileRepo::list_live_for_track(db.conn(), event_id, &assignment.track_code)?
        .pop()
        .ok_or_else(|| EngineError::NoFile(assignment.track_code.clone()))?;
    evaluate(
        db,
        store,
        &settings,
        event_id,
        filename,
        bytes,
        &current.extension,
    )
}

/// The policy checks for one host import. Size and format are policy choices;
/// a corrupt file is not.
pub(crate) fn evaluate(
    db: &Db,
    store: &BlobStore,
    settings: &EventSettings,
    event_id: &str,
    filename: &str,
    bytes: &[u8],
    current_extension: &str,
) -> Result<Option<ImportRefusal>, EngineError> {
    let policy = settings.file_policy();
    let validated = match policy.validate(filename, bytes) {
        Ok(validated) => validated,
        Err(FileError::TooLarge { size, max }) => {
            return Ok(Some(ImportRefusal {
                rule: ImportRule::SizeCap,
                detail: format!("The file is {size} bytes and the limit is {max} bytes."),
            }));
        }
        Err(FileError::UnsupportedExtension(extension)) => {
            // Another module type is a format choice. A non-module file is
            // unreadable, not a policy choice.
            if detect_kind(bytes, &extension).is_module() {
                return Ok(Some(ImportRefusal {
                    rule: ImportRule::Format,
                    detail: format!(
                        "The event takes .{current_extension} files and this is a .{extension} file."
                    ),
                }));
            }
            return Err(EngineError::HostImportUnreadable(format!(
                "The .{extension} file type is not a module."
            )));
        }
        Err(error) => return Err(EngineError::HostImportUnreadable(error.to_string())),
    };
    if validated.extension != current_extension {
        return Ok(Some(ImportRefusal {
            rule: ImportRule::Format,
            detail: format!(
                "This track takes .{current_extension} files and this is a .{} file.",
                validated.extension
            ),
        }));
    }
    if let Some(detail) = pack_check(db, store, settings, event_id, filename, bytes)? {
        return Ok(Some(ImportRefusal {
            rule: ImportRule::PackCheck,
            detail,
        }));
    }
    Ok(None)
}

/// The starter pack comparison. A flag is a policy refusal for an import, so
/// the host can override it with a reason. A pack that is missing, a pack type
/// that compares nothing, and a module that the app cannot read add no flag.
fn pack_check(
    db: &Db,
    store: &BlobStore,
    settings: &EventSettings,
    event_id: &str,
    filename: &str,
    bytes: &[u8],
) -> Result<Option<String>, EngineError> {
    if !matches!(
        settings.pack_type(),
        PackType::TemplateSamples | PackType::SamplesOnly
    ) {
        return Ok(None);
    }
    let Some(pack) = event_pack(db.conn(), event_id)? else {
        return Ok(None);
    };
    let pack_bytes = store.read(&pack.sha256)?;
    let Some(baseline) = pack_baseline(&pack.filename, &pack_bytes) else {
        return Ok(None);
    };
    let extension = filename
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default();
    let kind = detect_kind(bytes, &extension);
    let Some(profile) = module_profile(bytes, kind) else {
        return Ok(None);
    };
    let report = intake_report(&baseline, &profile);
    if !report.needs_review() {
        return Ok(None);
    }
    Ok(Some(report.reasons().join(" ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wire_values_round_trip() {
        for rule in ImportRule::ALL {
            assert_eq!(ImportRule::parse(rule.as_str()), Some(rule));
        }
        for reason in ImportReason::ALL {
            assert_eq!(ImportReason::parse(reason.as_str()), Some(reason));
        }
        assert_eq!(ImportRule::parse("size_cap"), None);
        assert_eq!(ImportReason::parse("because"), None);
    }

    #[test]
    fn the_confirm_names_the_rule_and_the_facts() {
        let refusal = ImportRefusal {
            rule: ImportRule::SizeCap,
            detail: "The file is 200 bytes and the limit is 128 bytes.".to_string(),
        };
        assert_eq!(
            refusal.question(),
            "This file breaks the size cap. The file is 200 bytes and the limit is 128 bytes. Import it anyway?"
        );
    }
}
