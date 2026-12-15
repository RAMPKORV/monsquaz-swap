//! Pack review during seed intake (MSW-124).
//!
//! Every seed is compared with the starter pack from setup. A difference — an
//! added instrument, an added sample, an altered sample, or another module type
//! — is a review mark for the host, never a refusal. The marks are one card per
//! event. The host keeps the seed or asks for a new one, and the audit log
//! records the decision. A seed that matches the pack is never reported. A
//! participant never sees a mark: only the host card carries the reason.
//!
//! The marks live in the audit log, so the card is derived from stored
//! decisions and needs no new table.

use std::collections::BTreeSet;

use serde_json::Value;
use swap_core::{EventState, RoundStatus};
use swap_db::{AuditRecord, AuditRepo, Db, RoundRepo};
use swap_files::policy::detect_kind;
use swap_files::{BlobStore, PackReport, intake_report, module_profile, pack_baseline, sha256_hex};
use thiserror::Error;

use crate::delivery::{DeliveryError, PendingDelivery, enqueue_pending};
use crate::engine::{EngineError, event_pack, load_event, parse_settings};
use crate::settings::Mode;

pub const REVIEW_ACTION: &str = "Seed pack review";
pub const KEEP_ACTION: &str = "Seed pack kept";
pub const RESEND_ACTION: &str = "Seed pack resent";
pub const CLEARED_ACTION: &str = "Seed pack review cleared";

/// The DM that asks a person for a new seed. It carries no reason: the mark is
/// host-only, so a participant sees an ask and never the pack comparison.
pub const RESEND_DM: &str =
    "The host asks you to send your seed file again. Send it in this chat when you can.";

#[derive(Debug, Error)]
pub enum SeedReviewError {
    #[error(transparent)]
    Db(#[from] swap_db::DbError),
    #[error(transparent)]
    Store(#[from] swap_files::StoreError),
    #[error(transparent)]
    Engine(#[from] EngineError),
    #[error(transparent)]
    Delivery(#[from] DeliveryError),
    #[error("that seed has no open review: {0}")]
    NotOpen(String),
    /// D-125: after the first step closes, the pack review ask is disabled.
    #[error("{0}")]
    ResendBlocked(String),
}

/// Why the host cannot ask for a new seed now (D-125). `None` means the ask
/// is open. The reason names the step that the host must reopen first.
pub fn resend_blocked_reason(
    db: &Db,
    event_id: &str,
    now: i64,
) -> Result<Option<String>, SeedReviewError> {
    let event = load_event(db, event_id)?;
    let queue = parse_settings(&event)?.mode == Mode::Queue;
    let Some(round) = RoundRepo::get(db.conn(), event_id, 1)? else {
        return Ok(None);
    };
    if round.status == RoundStatus::Open {
        // A passed deadline refuses a new seed, and a pause freezes it.
        if event.state != EventState::Paused && round.deadline_at.is_some_and(|at| at <= now) {
            return Ok(Some(if queue {
                "The joining deadline passed. Reopen joining before you ask for a new seed."
                    .to_string()
            } else {
                "The Round 1 deadline passed. Reopen Round 1 before you ask for a new seed."
                    .to_string()
            }));
        }
        return Ok(None);
    }
    Ok(Some(if queue {
        "Joining is closed. Reopen joining before you ask for a new seed.".to_string()
    } else {
        "Round 1 is closed. Reopen Round 1 before you ask for a new seed.".to_string()
    }))
}

/// One open review mark. It names the person and the track for the host, and it
/// never leaves the host surface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedReview {
    pub track_code: String,
    pub user_id: String,
    pub display_name: String,
    pub sha256: String,
    /// One sentence per difference.
    pub reasons: Vec<String>,
    /// One line that tells the host what to do.
    pub fix: String,
    pub flagged_at: i64,
}

impl SeedReview {
    /// One line of the host decision card.
    pub fn card_line(&self) -> String {
        // D-113: the host names the track by its seed owner.
        format!(
            "{}: {} {}",
            crate::copy::possessive_seed(&self.display_name),
            self.reasons.join(" "),
            self.fix
        )
    }
}

/// What one decision did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeedReviewOutcome {
    pub track_code: String,
    pub user_id: String,
    pub kept: bool,
}

/// One stored seed that the host may review.
#[derive(Debug, Clone, Copy)]
pub struct SeedIntake<'a> {
    pub track_code: &'a str,
    pub user_id: &'a str,
    pub display_name: &'a str,
    pub filename: &'a str,
    pub bytes: &'a [u8],
}

/// Check one stored seed against the pack. Return the new mark, or `None` when
/// the seed needs no review. A pack that is missing, a pack type that compares
/// nothing, and a module that this app cannot read are not marks: the refusal
/// path owns an unreadable file (MSW-200).
pub fn record_seed_review(
    db: &Db,
    store: &BlobStore,
    event_id: &str,
    intake: &SeedIntake<'_>,
    now: i64,
) -> Result<Option<SeedReview>, SeedReviewError> {
    let SeedIntake {
        track_code,
        user_id,
        display_name,
        filename,
        bytes,
    } = *intake;
    load_event(db, event_id)?;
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
    let sha256 = sha256_hex(bytes);
    let open = seed_reviews(db, event_id)?;
    let existing = open.iter().find(|review| review.track_code == track_code);
    if !report.needs_review() {
        // A new seed that matches the pack supersedes an older mark.
        if existing.is_some() {
            AuditRepo::insert(
                db.conn(),
                event_id,
                now,
                "worker",
                CLEARED_ACTION,
                Some(track_code),
                &serde_json::json!({
                    "trackCode": track_code,
                    "userId": user_id,
                    "sha256": sha256,
                    "reason": "The new seed matches the starter pack.",
                })
                .to_string(),
            )?;
        }
        return Ok(None);
    }
    if existing.is_some_and(|review| review.sha256 == sha256) {
        return Ok(None);
    }
    AuditRepo::insert(
        db.conn(),
        event_id,
        now,
        "worker",
        REVIEW_ACTION,
        Some(track_code),
        &review_detail(
            track_code,
            user_id,
            display_name,
            &sha256,
            &report,
            "The seed differs from the starter pack. The host decides.",
        ),
    )?;
    Ok(Some(SeedReview {
        track_code: track_code.to_string(),
        user_id: user_id.to_string(),
        display_name: display_name.to_string(),
        sha256,
        reasons: report.reasons(),
        fix: report.fix(),
        flagged_at: now,
    }))
}

/// The open review marks of one event, newest first. A track with a decision
/// since its mark is closed.
pub fn seed_reviews(db: &Db, event_id: &str) -> Result<Vec<SeedReview>, SeedReviewError> {
    let mut decided = BTreeSet::new();
    let mut reviews = Vec::new();
    for record in AuditRepo::list_for_event(db.conn(), event_id)? {
        if !is_review_action(&record.action) {
            continue;
        }
        let Some(track_code) = record.subject.clone() else {
            continue;
        };
        if !decided.insert(track_code.clone()) {
            continue;
        }
        if record.action == REVIEW_ACTION
            && let Some(review) = review_from_audit(&record)
        {
            reviews.push(review);
        }
    }
    Ok(reviews)
}

fn is_review_action(action: &str) -> bool {
    matches!(
        action,
        REVIEW_ACTION | KEEP_ACTION | RESEND_ACTION | CLEARED_ACTION
    )
}

/// Keep one reviewed seed, or ask the person for a new one. Both decisions are
/// audited with the person who decided, and the card closes.
pub fn decide_seed_review(
    db: &Db,
    event_id: &str,
    track_code: &str,
    keep: bool,
    decided_by: &str,
    now: i64,
) -> Result<SeedReviewOutcome, SeedReviewError> {
    let reviews = seed_reviews(db, event_id)?;
    let review = reviews
        .iter()
        .find(|review| review.track_code == track_code)
        .ok_or_else(|| SeedReviewError::NotOpen(track_code.to_string()))?;
    let decided_by = decided_by.trim();
    let decided_by = if decided_by.is_empty() {
        "Host"
    } else {
        decided_by
    };
    let action = if keep { KEEP_ACTION } else { RESEND_ACTION };
    if !keep && let Some(reason) = resend_blocked_reason(db, event_id, now)? {
        return Err(SeedReviewError::ResendBlocked(reason));
    }
    let reason = if keep {
        "The host kept the seed."
    } else {
        "The host asked for a new seed."
    };
    // The ask names the window it is judged by, paused clock included.
    let resend = if keep {
        String::new()
    } else {
        let clock = crate::engine::deadline_clock(db.conn(), event_id, now)?;
        let shift = (now - clock).max(0);
        match RoundRepo::get(db.conn(), event_id, 1)?
            .and_then(|round| round.deadline_at)
            .filter(|at| *at > clock)
        {
            Some(at) => format!("{RESEND_DM} Send it before <t:{}:f>.", at + shift),
            None => RESEND_DM.to_string(),
        }
    };
    let transaction = crate::engine::begin(db)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        decided_by,
        action,
        Some(track_code),
        &serde_json::json!({
            "trackCode": track_code,
            "userId": review.user_id,
            "sha256": review.sha256,
            "decidedBy": decided_by,
            "reason": reason,
        })
        .to_string(),
    )?;
    if !keep {
        enqueue_pending(
            &transaction,
            event_id,
            &PendingDelivery::Dm {
                user_id: review.user_id.clone(),
                content: resend.clone(),
                file_ask: true,
            },
            now,
        )?;
    }
    crate::engine::commit(transaction)?;
    Ok(SeedReviewOutcome {
        track_code: track_code.to_string(),
        user_id: review.user_id.clone(),
        kept: keep,
    })
}

/// The host card for the current marks. Empty when the event has none.
pub fn review_card(reviews: &[SeedReview]) -> String {
    if reviews.is_empty() {
        return String::new();
    }
    let mut text = if reviews.len() == 1 {
        "Starter pack review: 1 seed needs a decision.\n".to_string()
    } else {
        format!(
            "Starter pack review: {} seeds need a decision.\n",
            reviews.len()
        )
    };
    for review in reviews {
        text.push_str("• ");
        text.push_str(&review.card_line());
        text.push('\n');
    }
    text
}

fn review_detail(
    track_code: &str,
    user_id: &str,
    display_name: &str,
    sha256: &str,
    report: &PackReport,
    reason: &str,
) -> String {
    serde_json::json!({
        "trackCode": track_code,
        "userId": user_id,
        "displayName": display_name,
        "sha256": sha256,
        "reasons": report.reasons(),
        "fix": report.fix(),
        "reason": reason,
    })
    .to_string()
}

fn review_from_audit(record: &AuditRecord) -> Option<SeedReview> {
    let detail: Value = serde_json::from_str(&record.detail_json).ok()?;
    Some(SeedReview {
        track_code: detail.get("trackCode")?.as_str()?.to_string(),
        user_id: detail.get("userId")?.as_str()?.to_string(),
        display_name: detail.get("displayName")?.as_str()?.to_string(),
        sha256: detail.get("sha256")?.as_str()?.to_string(),
        reasons: detail
            .get("reasons")?
            .as_array()?
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        fix: detail.get("fix")?.as_str()?.to_string(),
        flagged_at: record.at,
    })
}
