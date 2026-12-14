//! Host decisions: open a round, deadlines, extensions, expiry, outage, pause, and fill-in turns.

use serde::Serialize;
use swap_db::{AssignmentRepo, Db};
use swap_engine::{
    assign_fill_in, decide_expiry, fill_in_review, move_round_deadline, open_round,
    pass_fill_in_unchanged, pause_event, resume_event,
};
use tauri::{AppHandle, Manager};

use super::{
    EventSummaryDto, PauseEventDto, RoundOpenDto, current_event, now_secs, open_db, open_db_read,
    read_settings, summary,
};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FillInCandidateDto {
    participant_id: String,
    display_name: String,
    seen: usize,
    cap: u32,
    /// "volunteer" or "extra_turn" (D-050).
    tier: &'static str,
    edits: usize,
    /// D-123: the person pressed Step in, so they rank higher.
    step_in: bool,
}

impl FillInCandidateDto {
    /// The candidate with the person's Step in opt-in (D-123).
    pub(super) fn read(db: &Db, event_id: &str, candidate: swap_engine::FillInCandidate) -> Self {
        let mut dto = Self::from(candidate);
        dto.step_in = swap_db::ParticipantRepo::step_in(db.conn(), event_id, &dto.participant_id)
            .unwrap_or(false);
        dto
    }
}

impl From<swap_engine::FillInCandidate> for FillInCandidateDto {
    fn from(candidate: swap_engine::FillInCandidate) -> Self {
        Self {
            tier: match candidate.tier {
                swap_engine::FillInTier::Volunteer => "volunteer",
                swap_engine::FillInTier::ExtraTurn => "extra_turn",
            },
            edits: candidate.edits,
            participant_id: candidate.participant_id,
            display_name: candidate.display_name,
            seen: candidate.seen,
            cap: candidate.cap,
            step_in: false,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FillInIneligibleDto {
    participant_id: String,
    display_name: String,
    seen: usize,
    cap: u32,
    edits: usize,
    reason: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FillInReviewDto {
    candidates: Vec<FillInCandidateDto>,
    ineligible: Vec<FillInIneligibleDto>,
    passable: bool,
}

#[tauri::command]
pub async fn host_fill_in_review(
    app: AppHandle,
    track_code: String,
    round_no: u32,
) -> Result<FillInReviewDto, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let review = fill_in_review(&db, &event.id, &track_code, round_no, now_secs())
            .map_err(|error| error.to_string())?;
        Ok(FillInReviewDto {
            candidates: review
                .candidates
                .into_iter()
                .map(|candidate| FillInCandidateDto::read(&db, &event.id, candidate))
                .collect(),
            ineligible: review
                .ineligible
                .into_iter()
                .map(|person| FillInIneligibleDto {
                    participant_id: person.participant_id,
                    display_name: person.display_name,
                    seen: person.seen,
                    cap: person.cap,
                    edits: person.edits,
                    reason: person.reason,
                })
                .collect(),
            passable: review.passable,
        })
    })
    .await
}

#[tauri::command]
pub async fn host_assign_fill_in(
    app: AppHandle,
    track_code: String,
    round_no: u32,
    participant_id: String,
    due_at: Option<i64>,
) -> Result<(), String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        assign_fill_in(
            &db,
            &event.id,
            &track_code,
            round_no,
            &participant_id,
            due_at,
            now_secs(),
        )
        .map_err(|error| error.to_string())?;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn host_pass_fill_in(
    app: AppHandle,
    track_code: String,
    round_no: u32,
) -> Result<(), String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        pass_fill_in_unchanged(&db, &event.id, &track_code, round_no, now_secs())
            .map_err(|error| error.to_string())
    })
    .await
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FillInListDto {
    offered_to: Option<String>,
    status: String,
    decision_opened: bool,
}

#[tauri::command]
pub async fn host_start_fill_in_list(
    app: AppHandle,
    track_code: String,
    round_no: u32,
    participant_ids: Vec<String>,
) -> Result<FillInListDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let outcome = swap_engine::start_fill_in_list(
            &db,
            &event.id,
            &track_code,
            round_no,
            &participant_ids,
            now_secs(),
        )
        .map_err(|error| error.to_string())?;
        Ok(FillInListDto {
            offered_to: outcome.offered_to,
            status: outcome.status,
            decision_opened: outcome.decision_opened,
        })
    })
    .await
}

#[tauri::command]
pub async fn host_move_round_deadline(
    app: AppHandle,
    round_no: u32,
    deadline_at: i64,
    reason: String,
) -> Result<EventSummaryDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        move_round_deadline(&db, &event.id, round_no, deadline_at, &reason, now_secs())
            .map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        {
            let users: Vec<String> = AssignmentRepo::list_active(db.conn(), &event.id)
                .map(|rows| rows.into_iter().map(|row| row.participant_id).collect())
                .unwrap_or_default();
            app.state::<crate::live_runtime::LiveRuntime>()
                .refresh_cards(&event.id, &users);
        }
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        summary(&db, &event)
    })
    .await
}

/// Pause the whole event (MSW-113). The answer carries the reason when the
/// call was a no-op, so the host sees why nothing changed.
#[tauri::command]
pub async fn host_pause_event(app: AppHandle) -> Result<PauseEventDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let outcome = pause_event(&db, &event.id, now_secs()).map_err(|error| error.to_string())?;
        // The pause freezes every deadline. Refresh the cards now, as the
        // resume does, so no card keeps a time that has already passed.
        #[cfg(feature = "live")]
        if outcome.changed {
            let users: Vec<String> = AssignmentRepo::list_active(db.conn(), &event.id)
                .map(|rows| rows.into_iter().map(|row| row.participant_id).collect())
                .unwrap_or_default();
            app.state::<crate::live_runtime::LiveRuntime>()
                .refresh_cards(&event.id, &users);
            app.state::<crate::live_runtime::LiveRuntime>().wake();
        }
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        Ok(PauseEventDto {
            changed: outcome.changed,
            reason: outcome.reason,
            shift_secs: outcome.shift_secs,
            event: summary(&db, &event)?,
        })
    })
    .await
}

/// Resume the whole event (MSW-113). Every open deadline moves by the pause
/// length. The answer carries the reason when the call was a no-op.
#[tauri::command]
pub async fn host_resume_event(app: AppHandle) -> Result<PauseEventDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let outcome =
            resume_event(&db, &event.id, now_secs()).map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        if outcome.changed {
            let users: Vec<String> = AssignmentRepo::list_active(db.conn(), &event.id)
                .map(|rows| rows.into_iter().map(|row| row.participant_id).collect())
                .unwrap_or_default();
            app.state::<crate::live_runtime::LiveRuntime>()
                .refresh_cards(&event.id, &users);
            app.state::<crate::live_runtime::LiveRuntime>().wake();
        }
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        Ok(PauseEventDto {
            changed: outcome.changed,
            reason: outcome.reason,
            shift_secs: outcome.shift_secs,
            event: summary(&db, &event)?,
        })
    })
    .await
}

#[tauri::command]
pub async fn host_open_round(app: AppHandle, round: u32) -> Result<RoundOpenDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let now = now_secs();
        let outcome = open_round(&db, &event.id, round, now).map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        Ok(RoundOpenDto {
            round,
            offers: outcome.offers,
        })
    })
    .await
}

#[tauri::command]
pub async fn host_decide_extension(
    app: AppHandle,
    decision_id: String,
    approve: bool,
    reason: String,
) -> Result<String, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        // The decision card names the turn. Read it before the decision
        // closes it, so an approved extension edits that person's card.
        let owner = swap_db::HostDecisionRepo::get(db.conn(), &decision_id)
            .ok()
            .flatten()
            .and_then(|decision| decision.assignment_id)
            .and_then(|assignment_id| {
                AssignmentRepo::get(db.conn(), assignment_id.as_str())
                    .ok()
                    .flatten()
                    .map(|turn| (turn.event_id, turn.participant_id))
            });
        let outcome =
            swap_engine::decide_extension(&db, &decision_id, approve, &reason, now_secs())
                .map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        {
            if let Some((event_id, participant_id)) = owner {
                app.state::<crate::live_runtime::LiveRuntime>()
                    .refresh_cards(&event_id, &[participant_id]);
            }
            app.state::<crate::live_runtime::LiveRuntime>().wake();
        }
        Ok(match outcome.status {
            swap_engine::ExtensionStatus::Approved => "approved",
            swap_engine::ExtensionStatus::Refused => "refused",
            swap_engine::ExtensionStatus::PendingHost => "pending",
        }
        .to_string())
    })
    .await
}

#[tauri::command]
pub async fn host_decide_deadline(
    app: AppHandle,
    assignment_id: String,
    action: String,
    hours: i64,
    reason: String,
) -> Result<(), String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        swap_engine::decide_deadline(&db, &assignment_id, &action, hours, &reason, now_secs())
            .map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        {
            if let Ok(Some(turn)) = AssignmentRepo::get(db.conn(), &assignment_id) {
                app.state::<crate::live_runtime::LiveRuntime>()
                    .refresh_cards(&turn.event_id, &[turn.participant_id]);
            }
            app.state::<crate::live_runtime::LiveRuntime>().wake();
        }
        Ok(())
    })
    .await
}

/// The host accepts the welcome-back card: every deadline that the outage
/// held moves forward by the outage length (D-054).
pub(super) fn outage_length(seconds: i64) -> String {
    let minutes = (seconds.max(0) + 59) / 60;
    match (minutes / 60, minutes % 60) {
        (0, 1) => "1 minute".to_string(),
        (0, minutes) => format!("{minutes} minutes"),
        (1, 0) => "1 hour".to_string(),
        (hours, 0) => format!("{hours} hours"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

#[tauri::command]
pub async fn host_extend_after_outage(
    app: AppHandle,
    decision_id: String,
) -> Result<usize, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let moved = swap_engine::extend_after_outage(&db, &decision_id, now_secs())
            .map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        {
            let users: Vec<String> = AssignmentRepo::list_active(db.conn(), &event.id)
                .map(|rows| rows.into_iter().map(|row| row.participant_id).collect())
                .unwrap_or_default();
            app.state::<crate::live_runtime::LiveRuntime>()
                .refresh_cards(&event.id, &users);
            app.state::<crate::live_runtime::LiveRuntime>().wake();
        }
        Ok(moved)
    })
    .await
}

#[tauri::command]
pub async fn host_send_outage_note(app: AppHandle, decision_id: String) -> Result<bool, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let settings = read_settings(&app).unwrap_or_default();
        let channel = settings.announcement_channel_id.trim().to_string();
        if channel.is_empty() {
            return Err("Map the announcement channel in Settings first.".to_string());
        }
        let queued = swap_engine::send_outage_note(&db, &decision_id, &channel, now_secs())
            .map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        Ok(queued)
    })
    .await
}

#[tauri::command]
pub async fn host_decide_expiry(
    app: AppHandle,
    decision_id: String,
    action: String,
) -> Result<(), String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        decide_expiry(&db, &decision_id, &action, now_secs()).map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        Ok(())
    })
    .await
}
