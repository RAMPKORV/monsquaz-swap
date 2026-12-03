//! Quarantine a delivered version (MSW-127).
//!
//! Intake checks every file. This module is the host action for a file that
//! already circulated. The version leaves the chain: the track falls back to
//! its previous good version as the current basis, and the reveal package and
//! the keepsakes leave the version out. The bytes stay in the content store.
//!
//! The current basis is the highest version that is not quarantined. A
//! quarantine therefore changes the basis only when the host quarantines the
//! highest live version. When no live version is left, the track is empty for
//! its round (MSW-110) and the confirm says so before the host confirms.
//!
//! The holder gets one plain DM. It names the track and no other person. The
//! quarantine is audited and the host can undo it. An unquarantine puts the
//! version back in the chain and writes a second audit entry.

use swap_core::AssignmentStatus;
use swap_db::{AssignmentRepo, AuditRepo, FileRecord, FileRepo, QuarantineRepo, TrackRepo};

use crate::delivery::{cancel_pending_file, enqueue_effect};
use crate::effects::Effect;
use crate::engine::{EngineError, begin, commit, load_event, parse_settings, require_open_event};
use crate::settings::Mode;

/// The reasons that the host can pick. The list is short on purpose: the host
/// says what happened, not why in a long sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum QuarantineReason {
    WrongFile,
    Policy,
    AuthorRequest,
    Other,
}

/// Every reason, in the order the host sees them.
pub const QUARANTINE_REASONS: [QuarantineReason; 4] = [
    QuarantineReason::WrongFile,
    QuarantineReason::Policy,
    QuarantineReason::AuthorRequest,
    QuarantineReason::Other,
];

impl QuarantineReason {
    /// The short value that the host command and the audit entry use.
    pub fn code(self) -> &'static str {
        match self {
            Self::WrongFile => "wrong file",
            Self::Policy => "policy",
            Self::AuthorRequest => "author request",
            Self::Other => "other",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        let raw = raw.trim().to_ascii_lowercase();
        QUARANTINE_REASONS
            .into_iter()
            .find(|reason| reason.code() == raw)
    }
}

/// What the confirm shows before the host quarantines a version.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuarantinePreview {
    pub track_code: String,
    pub version: u32,
    /// The person who sent the version. It is the one DM recipient.
    pub holder_id: String,
    /// The current basis before the action.
    pub basis_before: Option<u32>,
    /// The current basis after the action. None means the track is empty.
    pub basis_after: Option<u32>,
    /// The display round that the track becomes empty in. Only set when the
    /// action leaves no live version.
    pub empty_round: Option<u32>,
    /// True when the action leaves no live version for the track.
    pub becomes_hole: bool,
    /// The consequence in the words of the confirm.
    pub consequence: String,
}

/// The result of one quarantine command.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuarantineOutcome {
    pub track_code: String,
    pub version: u32,
    pub basis: Option<u32>,
    pub empty_round: Option<u32>,
    #[serde(skip)]
    pub effects: Vec<Effect>,
}

/// The result of one unquarantine command.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnquarantineOutcome {
    pub track_code: String,
    pub version: u32,
    /// The current basis after the version returns to the chain.
    pub basis: Option<u32>,
}

/// The one DM to the holder. It names the holder's own turn ("your Round 3
/// track", "your seed"), never a code or another person (D-113), and it says
/// what to send instead. It gives no blame.
pub fn quarantined_dm(turn: &str, continues: bool) -> String {
    let mut start = turn.to_string();
    start.replace_range(..1, &start[..1].to_uppercase());
    if continues {
        format!(
            "{start}: the host removed your version from the album. The track continues from the version before yours. Send a new file here and the host will add it."
        )
    } else {
        format!(
            "{start}: the host removed your version from the album. Send a new file here and the host will add it."
        )
    }
}

/// The holder's own name for the version: their seed, or their turn.
fn holder_turn(
    conn: &swap_db::Connection,
    event_id: &str,
    track_code: &str,
    holder_id: &str,
) -> String {
    let own_seed = swap_db::TrackRepo::get(conn, event_id, track_code)
        .ok()
        .flatten()
        .is_some_and(|track| track.owner_id == holder_id);
    let turn = swap_db::AssignmentRepo::list_for_event(conn, event_id)
        .unwrap_or_default()
        .into_iter()
        .filter(|turn| turn.participant_id == holder_id && turn.track_code == track_code)
        .max_by_key(|turn| turn.round);
    match turn {
        Some(turn) => crate::copy::turn_name(conn, &turn).your(),
        None if own_seed => "your seed".to_string(),
        None => "your track".to_string(),
    }
}

/// The display round of a turn: R1 is the seed round in classic events.
fn display_round(mode: Mode, round: u32) -> u32 {
    match mode {
        Mode::Classic => round + 2,
        Mode::Queue => round + 1,
    }
}

/// The round that the version belongs to: the holder's submitted turn, else
/// the holder's latest turn on the track.
fn version_round(
    db: &swap_db::Db,
    event_id: &str,
    track_code: &str,
    holder_id: &str,
    mode: Mode,
) -> Result<Option<u32>, EngineError> {
    let assignments = AssignmentRepo::list_for_event(db.conn(), event_id)?;
    let submitted = assignments
        .iter()
        .filter(|assignment| {
            assignment.track_code == track_code
                && assignment.participant_id == holder_id
                && assignment.status == AssignmentStatus::Submitted
        })
        .max_by_key(|assignment| assignment.round);
    let any = assignments
        .iter()
        .filter(|assignment| {
            assignment.track_code == track_code && assignment.participant_id == holder_id
        })
        .max_by_key(|assignment| assignment.round);
    Ok(submitted
        .or(any)
        .map(|assignment| display_round(mode, assignment.round)))
}

/// The confirm sentence. It states the basis change, the empty track, and the
/// two exports, so the host reads the whole consequence before the confirm.
fn consequence_text(
    label: &str,
    version: u32,
    basis_before: Option<u32>,
    basis_after: Option<u32>,
    empty_round: Option<u32>,
) -> String {
    let mut text = format!("{label}, version {version}, leaves the album. ");
    match basis_after {
        Some(basis) if Some(basis) == basis_before => {
            text.push_str(&format!("Version {basis} stays the current basis. "));
        }
        Some(basis) => {
            text.push_str(&format!("Version {basis} becomes the current basis. "));
        }
        None => match empty_round {
            Some(round) => text.push_str(&format!(
                "No previous version: this track becomes empty in round {round}. "
            )),
            None => text.push_str("No previous version: this track becomes empty. "),
        },
    }
    text.push_str(&format!(
        "The reveal package and the keepsakes leave version {version} out."
    ));
    text
}

fn file_or_error(
    db: &swap_db::Db,
    event_id: &str,
    track_code: &str,
    version: u32,
) -> Result<FileRecord, EngineError> {
    FileRepo::list_for_track(db.conn(), event_id, track_code)?
        .into_iter()
        .find(|file| file.version == version)
        .ok_or_else(|| EngineError::QuarantineVersionNotFound {
            track: track_code.to_string(),
            version,
        })
}

fn basis_of(files: &[FileRecord]) -> Option<u32> {
    files.last().map(|file| file.version)
}

/// State the consequence of one quarantine without changing anything.
pub fn quarantine_preview(
    db: &swap_db::Db,
    event_id: &str,
    track_code: &str,
    version: u32,
) -> Result<QuarantinePreview, EngineError> {
    let event = load_event(db, event_id)?;
    require_open_event(&event, "quarantine")?;
    TrackRepo::get(db.conn(), event_id, track_code)?
        .ok_or_else(|| EngineError::TrackNotFound(track_code.to_string()))?;
    let file = file_or_error(db, event_id, track_code, version)?;
    if QuarantineRepo::get(db.conn(), event_id, track_code, version)?
        .is_some_and(|row| row.released_at.is_none())
    {
        return Err(EngineError::QuarantineAlready);
    }
    let settings = parse_settings(&event)?;
    let live = FileRepo::list_live_for_track(db.conn(), event_id, track_code)?;
    let basis_before = basis_of(&live);
    let basis_after = live
        .iter()
        .filter(|file| file.version != version)
        .map(|file| file.version)
        .max();
    let empty_round = if basis_after.is_none() {
        // The seed version belongs to R1 even though it has no assignment.
        version_round(db, event_id, track_code, &file.holder_id, settings.mode)?
            .or_else(|| (version == 1).then_some(1))
    } else {
        None
    };
    Ok(QuarantinePreview {
        track_code: track_code.to_string(),
        version,
        holder_id: file.holder_id.clone(),
        basis_before,
        basis_after,
        empty_round,
        becomes_hole: basis_after.is_none(),
        consequence: consequence_text(
            &crate::copy::track_label(db.conn(), event_id, track_code),
            version,
            basis_before,
            basis_after,
            empty_round,
        ),
    })
}

/// Take one version out of the chain. The bytes stay. The holder gets one DM.
pub fn quarantine(
    db: &swap_db::Db,
    event_id: &str,
    track_code: &str,
    version: u32,
    reason: &str,
    now: i64,
) -> Result<QuarantineOutcome, EngineError> {
    let reason = QuarantineReason::parse(reason).ok_or(EngineError::QuarantineReasonUnknown)?;
    let preview = quarantine_preview(db, event_id, track_code, version)?;
    let file = file_or_error(db, event_id, track_code, version)?;
    let continues = preview.basis_after.is_some();
    let dm = Effect::Dm {
        user_id: file.holder_id.clone(),
        content: quarantined_dm(
            &holder_turn(db.conn(), event_id, track_code, &file.holder_id),
            continues,
        ),
        file_ask: true,
    };

    let transaction = begin(db)?;
    let current = swap_db::EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    require_open_event(&current, "quarantine")?;
    if !QuarantineRepo::quarantine(
        &transaction,
        event_id,
        track_code,
        version,
        reason.code(),
        now,
    )? {
        return Err(EngineError::QuarantineAlready);
    }
    // A copy that waits in the outbox must not reach anyone after this.
    cancel_pending_file(&transaction, track_code, &file.sha256, now)?;
    enqueue_effect(&transaction, event_id, &dm, now)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Track quarantined",
        Some(&crate::copy::track_label(
            &transaction,
            event_id,
            track_code,
        )),
        &serde_json::json!({
            "trackCode": track_code,
            "version": version,
            "reason": reason.code(),
            "holderId": file.holder_id,
            "previousVersion": preview.basis_after,
            "becomesHole": preview.becomes_hole,
            "emptyRound": preview.empty_round,
        })
        .to_string(),
    )?;
    commit(transaction)?;

    Ok(QuarantineOutcome {
        track_code: track_code.to_string(),
        version,
        basis: preview.basis_after,
        empty_round: preview.empty_round,
        effects: vec![dm],
    })
}

/// Put the version back in the chain. The audit keeps both actions.
pub fn unquarantine(
    db: &swap_db::Db,
    event_id: &str,
    track_code: &str,
    version: u32,
    now: i64,
) -> Result<UnquarantineOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_open_event(&event, "unquarantine")?;
    TrackRepo::get(db.conn(), event_id, track_code)?
        .ok_or_else(|| EngineError::TrackNotFound(track_code.to_string()))?;
    let file = file_or_error(db, event_id, track_code, version)?;

    let transaction = begin(db)?;
    let current = swap_db::EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    require_open_event(&current, "unquarantine")?;
    if !QuarantineRepo::release(&transaction, event_id, track_code, version, now)? {
        return Err(EngineError::QuarantineNotActive);
    }
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Track unquarantined",
        Some(&crate::copy::track_label(
            &transaction,
            event_id,
            track_code,
        )),
        &serde_json::json!({
            "trackCode": track_code,
            "version": version,
            "holderId": file.holder_id,
        })
        .to_string(),
    )?;
    let basis = FileRepo::list_live_for_track(&transaction, event_id, track_code)?
        .last()
        .map(|file| file.version);
    commit(transaction)?;

    Ok(UnquarantineOutcome {
        track_code: track_code.to_string(),
        version,
        basis,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_reason_round_trips_through_its_code() {
        for reason in QUARANTINE_REASONS {
            assert_eq!(QuarantineReason::parse(reason.code()), Some(reason));
        }
        assert_eq!(
            QuarantineReason::parse("Wrong File"),
            Some(QuarantineReason::WrongFile)
        );
        assert_eq!(QuarantineReason::parse("because"), None);
    }

    #[test]
    fn the_confirm_names_the_new_basis() {
        let text = consequence_text("Mira's track", 3, Some(3), Some(2), None);
        assert_eq!(
            text,
            "Mira's track, version 3, leaves the album. Version 2 becomes the current basis. The reveal package and the keepsakes leave version 3 out."
        );
    }

    #[test]
    fn the_confirm_names_the_empty_round() {
        let text = consequence_text("Mira's track", 1, Some(1), None, Some(2));
        assert!(text.contains("No previous version: this track becomes empty in round 2."));
    }

    #[test]
    fn the_holder_dm_gives_no_blame_and_no_name() {
        let text = quarantined_dm("your Round 3 track", true);
        assert!(text.starts_with("Your Round 3 track: the host removed your version"));
        assert!(text.contains("Send a new file here"));
        assert!(!text.contains("wrong"));
    }
}
