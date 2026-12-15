//! Event setup: the draft, create and delete, the pack, the seed round, late seeds, roster lock,
//! and start.

use std::fs;
use std::path::Path;

use serde::Serialize;
use swap_core::{EventState, RoundKind, RoundStatus};
use swap_db::delete::{EventDeleteError, delete_event_confirmed};
use swap_db::{AuditRepo, Db, EventRecord, EventRepo, MetaRepo, PackRepo, PlanRepo, RoundRepo};
use swap_engine::{
    EngineError, EventSettings, FillInFlow, Mode, SettingsLock, accept_late_seed, create_event_in,
    editable_fields, extend_seed_deadline, lock_roster, open_seed_round, pending_late_seeds,
    reject_late_seed, reopen_seed_round, start_event_accepting_gaps, start_event_with_channel,
    start_queue_event, stop_queue_event, update_event_settings, upload_pack,
};
use tauri::{AppHandle, Manager};

use super::{
    ACTION_NOT_RECORDED, EventDraftDto, EventSummaryDto, LateSeedDto, PackDto, PlanDataDto,
    RosterLockDto, SeedReviewDto, SetupDataDto, action_error, current_event, data_directory,
    format_local_time, late_seed_dto, now_nanos, now_secs, open_db, open_db_read, open_store,
    plan_data, read_settings, seed_reviews, summary,
};

/// The settings of an event from the setup form. The form carries the
/// schedule, the pack, and the queue settings. A field that the form does not
/// show keeps its value from `base` (MSW-202). No final round length means
/// the last round follows the round window (R2 M6).
fn settings_from_draft(draft: &EventDraftDto, base: &EventSettings) -> EventSettings {
    let mode = if draft.mode == "Queue" {
        Mode::Queue
    } else {
        Mode::Classic
    };
    EventSettings {
        mode,
        rounds: draft.rounds,
        claim_window_secs: (draft.claim_window_hours.max(1)) * 3600,
        round_window_secs: (draft.round_window_hours.max(1)) * 3600,
        group_mode: Some(draft.group_mode.clone()),
        group_count: Some(draft.group_count),
        group_size: Some(draft.group_size),
        rotation: Some(draft.rotation.clone()),
        schedule_visibility: Some(draft.schedule_visibility.clone()),
        handoff_policy: Some(draft.handoff_policy.clone()),
        queue_claims_per_participant: draft.queue_claims_per_participant,
        queue_release_time: Some(draft.queue_release_time.clone()),
        host_timezone: (!draft.host_timezone.trim().is_empty())
            .then(|| draft.host_timezone.clone()),
        // The claim reminder is a queue setting. A classic draft can still
        // carry a stale value after the host switches the mode (MSW-086).
        claim_reminder_secs: draft
            .claim_reminder_hours
            .filter(|_| mode == Mode::Queue)
            .map(|hours| hours * 3600),
        // No value follows the round window, also after the roster lock.
        final_round_window_secs: draft
            .final_round_window_hours
            .map(|hours| hours.max(1) * 3600),
        extension_policy: draft.extension_policy,
        auto_skip_grace_hours: draft.auto_skip_grace_hours.filter(|hours| *hours > 0),
        fill_in_window_secs: draft.fill_in_window_hours.unwrap_or(24) * 3600,
        fill_in_claim_window_secs: draft.fill_in_claim_window_hours.unwrap_or(6) * 3600,
        fill_in_flow: draft.fill_in_flow.unwrap_or_default(),
        status_post: draft.status_post.unwrap_or(base.status_post),
        // shortcut: the setup UI has no skip visibility control, add one when setup gains reveal options
        ..base.clone()
    }
}

pub(super) fn default_draft() -> EventDraftDto {
    EventDraftDto {
        name: String::new(),
        mode: "Classic".to_string(),
        rounds: None,
        claim_window_hours: 24,
        round_window_hours: 24,
        final_round_window_hours: None,
        group_mode: "Lookup".to_string(),
        group_count: 1,
        group_size: 5,
        rotation: "Participants".to_string(),
        schedule_visibility: "Hidden".to_string(),
        handoff_policy: "Strict".to_string(),
        queue_claims_per_participant: None,
        queue_release_time: "18:00".to_string(),
        host_timezone: "Europe/Stockholm".to_string(),
        claim_reminder_hours: Some(12),
        extension_policy: swap_engine::ExtensionPolicy::AskHost,
        auto_skip_grace_hours: None,
        fill_in_window_hours: Some(24),
        fill_in_claim_window_hours: Some(6),
        fill_in_flow: Some(FillInFlow::HostAppoints),
        status_post: Some(true),
        round_length_reason: "group_needs_time".to_string(),
    }
}

fn draft_from(event: &EventRecord, settings: &EventSettings) -> EventDraftDto {
    let settings = settings.clone().normalized();
    EventDraftDto {
        name: event.name.clone(),
        mode: match settings.mode {
            Mode::Classic => "Classic".to_string(),
            Mode::Queue => "Queue".to_string(),
        },
        rounds: settings.rounds,
        claim_window_hours: settings.claim_window_secs / 3600,
        round_window_hours: settings.round_window_secs / 3600,
        // A stored final length stays an explicit choice.
        final_round_window_hours: settings.final_round_window_secs.map(|secs| secs / 3600),
        group_mode: settings
            .group_mode
            .clone()
            .unwrap_or_else(|| "Lookup".to_string()),
        group_count: settings.group_count.unwrap_or(1),
        group_size: settings.group_size.unwrap_or(5),
        rotation: settings
            .rotation
            .clone()
            .unwrap_or_else(|| "Participants".to_string()),
        schedule_visibility: settings
            .schedule_visibility
            .clone()
            .unwrap_or_else(|| "Hidden".to_string()),
        handoff_policy: settings
            .handoff_policy
            .clone()
            .unwrap_or_else(|| "Strict".to_string()),
        queue_claims_per_participant: settings.queue_claims_per_participant,
        queue_release_time: settings
            .queue_release_time
            .clone()
            .unwrap_or_else(|| "18:00".to_string()),
        host_timezone: settings
            .host_timezone
            .clone()
            .unwrap_or_else(|| "UTC".to_string()),
        claim_reminder_hours: settings.claim_reminder_secs.map(|secs| secs / 3600),
        extension_policy: settings.extension_policy,
        auto_skip_grace_hours: settings.auto_skip_grace_hours,
        fill_in_window_hours: Some(settings.fill_in_window_secs / 3600),
        fill_in_claim_window_hours: Some(settings.fill_in_claim_window_secs / 3600),
        fill_in_flow: Some(settings.fill_in_flow),
        status_post: Some(settings.status_post),
        round_length_reason: "group_needs_time".to_string(),
    }
}

#[tauri::command]
pub async fn host_event_setup(app: AppHandle) -> Result<SetupDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let host_settings = read_settings(&app).unwrap_or_default();
        setup_data(&db, &host_settings.timezone)
    })
    .await
}

const MEGABYTE: u64 = 1024 * 1024;

pub(super) fn setup_data(db: &Db, host_timezone: &str) -> Result<SetupDataDto, String> {
    let Some(event) = current_event(db)? else {
        let mut draft = default_draft();
        draft.host_timezone = host_timezone.to_string();
        let bounds = swap_engine::round_length::min_length(&EventSettings::default());
        let formats: Vec<String> = swap_files::DEFAULT_EXTENSIONS
            .iter()
            .map(|value| (*value).to_string())
            .collect();
        let pack_preview = swap_engine::pack_preview("pack.zip", &formats);
        return Ok(SetupDataDto {
            first_run: true,
            event: None,
            draft,
            warnings: Vec::new(),
            locked: false,
            locked_when: None,
            editable: editable_keys(SettingsLock::Open),
            notice: None,
            min_exchange_rounds: 0,
            formats,
            pack_preview,
            round_length_min_hours: bounds / 3_600,
            round_length_max_hours: swap_engine::MAX_ROUND_SECS / 3_600,
            round_length_from_round: Some(2),
            round_length_locked_reason: None,
            max_file_mib: EventSettings::default().max_file_bytes / MEGABYTE,
        });
    };
    let settings: EventSettings = serde_json::from_str::<EventSettings>(&event.settings_json)
        .unwrap_or_default()
        .normalized();
    let lock = SettingsLock::of(event.state);
    let bound =
        swap_engine::round_length_bound(db, &event.id).map_err(|error| error.to_string())?;
    let mut editable = editable_keys(lock);
    // A paused signup is still joining: the queue never started.
    let paused_signup = event.state == EventState::Paused
        && RoundRepo::get(db.conn(), &event.id, 1)
            .map_err(|error| error.to_string())?
            .is_some_and(|round| round.status == RoundStatus::Open);
    // MSW-114: the length changes from the next unopened round. When no round
    // is left, the control is read-only and names the reason.
    let mut round_length_locked_reason = None;
    if editable.iter().any(|key| key == "round_length")
        && settings.mode == Mode::Queue
        && matches!(event.state, EventState::Active | EventState::Paused)
    {
        // D-033: a queue claim and edit window lock when the queue starts.
        // Both are editable in the schedule review, and neither is after the
        // start (R7 host M4).
        editable.retain(|key| key != "round_length" && key != "claim_window");
        round_length_locked_reason = Some(if paused_signup {
            "The event is paused, so the claim and edit windows stay. Resume to change them."
                .to_string()
        } else {
            "The queue has started, so the claim and edit windows stay.".to_string()
        });
    }
    // The final round length locks when the final round opens, not only at
    // the reveal.
    let last_round = RoundRepo::list_for_event(db.conn(), &event.id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .max_by_key(|round| round.round_no);
    if editable.iter().any(|key| key == "final_round_length")
        && last_round.is_some_and(|round| round.status != RoundStatus::Planned)
    {
        editable.retain(|key| key != "final_round_length");
        round_length_locked_reason.get_or_insert(
            "The final round has opened, so the final round length stays.".to_string(),
        );
    }
    if editable.iter().any(|key| key == "round_length") && bound.from_round.is_none() {
        editable.retain(|key| key != "round_length");
        round_length_locked_reason = Some(if lock == SettingsLock::Revealed {
            "The event is revealed, so the round length stays.".to_string()
        } else {
            "Every round is open or closed, so the round length stays.".to_string()
        });
    }
    Ok(SetupDataDto {
        first_run: false,
        event: Some(summary(db, &event)?),
        draft: draft_from(&event, &settings),
        warnings: Vec::new(),
        locked: lock != SettingsLock::Open,
        locked_when: if paused_signup {
            Some("The event is paused. Resume to change the settings.".to_string())
        } else {
            lock.when(settings.mode).map(str::to_string)
        },
        editable,
        notice: None,
        min_exchange_rounds: min_exchange_rounds(db, &event)?,
        formats: settings.track_extensions(),
        pack_preview: {
            let filename = PackRepo::get_for_event(db.conn(), &event.id)
                .ok()
                .flatten()
                .map(|pack| pack.filename)
                .unwrap_or_else(|| "pack.zip".to_string());
            swap_engine::pack_preview(&filename, &settings.track_extensions())
        },
        round_length_min_hours: bound.min_secs / 3_600,
        round_length_max_hours: bound.max_secs / 3_600,
        round_length_from_round: bound.from_round,
        round_length_locked_reason,
        max_file_mib: settings.max_file_bytes / MEGABYTE,
    })
}

/// The exchange rounds that the engine will not drop: the latest plan's
/// rounds, or the rounds that already opened, whichever is larger.
pub(super) fn min_exchange_rounds(db: &Db, event: &EventRecord) -> Result<u32, String> {
    let planned = PlanRepo::latest(db.conn(), &event.id)
        .map_err(|error| error.to_string())?
        .map(|plan| plan.rounds)
        .unwrap_or(0);
    let opened = RoundRepo::list_for_event(db.conn(), &event.id)
        .map_err(|error| error.to_string())?
        .iter()
        .filter(|round| round.kind == RoundKind::Exchange && round.status != RoundStatus::Planned)
        .count() as u32;
    Ok(planned.max(opened))
}

fn editable_keys(lock: SettingsLock) -> Vec<String> {
    editable_fields(lock)
        .into_iter()
        .map(str::to_string)
        .collect()
}

/// Save the current event settings. The engine owns the lock rules and the
/// audit entries (MSW-202).
#[tauri::command]
pub async fn host_update_event(
    app: AppHandle,
    draft: EventDraftDto,
) -> Result<SetupDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let host_settings = read_settings(&app).unwrap_or_default();
        let data = update_host_event(&db, draft, &host_settings.timezone);
        if data.is_ok() {
            #[cfg(feature = "live")]
            app.state::<crate::live_runtime::LiveRuntime>().wake();
        }
        data
    })
    .await
}

pub(super) fn update_host_event(
    db: &Db,
    draft: EventDraftDto,
    host_timezone: &str,
) -> Result<SetupDataDto, String> {
    let event = current_event(db)?
        .ok_or_else(|| "There is no event to change. Create one first.".to_string())?;
    let current: EventSettings = serde_json::from_str::<EventSettings>(&event.settings_json)
        .unwrap_or_default()
        .normalized();
    let next = settings_from_draft(&draft, &current);
    let reason = swap_engine::round_length::RoundLengthReason::parse(&draft.round_length_reason);
    let outcome = update_event_settings(
        db,
        &event.id,
        &draft.name,
        &next,
        "Host",
        reason,
        now_secs(),
    )
    .map_err(action_error)?;
    let mut data = setup_data(db, host_timezone)?;
    data.notice = outcome.notice;
    Ok(data)
}

#[tauri::command]
pub async fn host_create_event(
    app: AppHandle,
    draft: EventDraftDto,
) -> Result<EventSummaryDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        create_host_event(&db, draft)
    })
    .await
}

pub(super) fn create_host_event(db: &Db, draft: EventDraftDto) -> Result<EventSummaryDto, String> {
    create_host_event_with_secret(db, draft, None)
}

/// Create the host event. Tests and the UI fixture generator pass a fixed
/// secret so that track codes and the plan are reproducible.
pub(super) fn create_host_event_with_secret(
    db: &Db,
    draft: EventDraftDto,
    secret_hex: Option<&str>,
) -> Result<EventSummaryDto, String> {
    if draft.name.trim().is_empty() {
        return Err("the event name is empty".to_string());
    }
    let settings = settings_from_draft(&draft, &EventSettings::default());
    settings.validate().map_err(|error| error.to_string())?;
    let now = now_secs();
    let id = format!("evt-{}", now_nanos());
    // The event, its audit entry, and the current-event mark commit together
    // (MSW-147).
    let transaction = db
        .conn()
        .unchecked_transaction()
        .map_err(|error| error.to_string())?;
    create_event_in(
        &transaction,
        &id,
        &draft.name,
        now as u64,
        &settings,
        secret_hex,
        now,
    )
    .map_err(action_error)?;
    AuditRepo::insert(
        &transaction,
        &id,
        now,
        "Host",
        "Event created",
        Some(&draft.name),
        &serde_json::to_string(&settings).unwrap_or_else(|_| "{}".to_string()),
    )
    .map_err(|_| ACTION_NOT_RECORDED.to_string())?;
    MetaRepo::set(&transaction, "host.current_event", &id)
        .map_err(|_| ACTION_NOT_RECORDED.to_string())?;
    transaction
        .commit()
        .map_err(|_| ACTION_NOT_RECORDED.to_string())?;
    let event = EventRepo::get(db.conn(), &id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "the event was not stored".to_string())?;
    summary(db, &event)
}

/// The result of deleting the current event (MSW-152).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventDeleteDto {
    event_name: String,
    files_removed: usize,
    /// A local copy that the delete could not clear. The event data is gone.
    warning: Option<String>,
}

fn event_delete_error(error: EventDeleteError) -> String {
    match error {
        EventDeleteError::NotFound => {
            "MSW-EVENT-004: There is no event to delete.".to_string()
        }
        EventDeleteError::OpenRound => {
            "MSW-EVENT-002: The event has an open round. Finish the round, then delete the event."
                .to_string()
        }
        EventDeleteError::LiveOffer => {
            "MSW-EVENT-003: The event has a live offer. Finish the round, then delete the event."
                .to_string()
        }
        // An open Round 1 no longer refuses a delete (R4 M2).
        EventDeleteError::Db(_) => {
            "MSW-EVENT-005: The app could not delete the event. The app did not change the event data. Choose Delete event data again."
                .to_string()
        }
    }
}

/// Remove the blobs and previews that no other event references. Returns the
/// number of blobs removed and whether any file stayed behind.
fn remove_event_files(data: &Path, hashes: &[String]) -> (usize, bool) {
    let store = swap_files::BlobStore::new(data.join("files"));
    let mut files_removed = 0;
    let mut warning = false;
    for hash in hashes {
        match store.remove(hash) {
            Ok(true) => files_removed += 1,
            Ok(false) => {}
            Err(_) => warning = true,
        }
        let preview = data.join("previews").join(format!("{hash}.wav"));
        if let Err(error) = fs::remove_file(&preview)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            warning = true;
        }
    }
    (files_removed, warning)
}

/// Delete the current event from this computer. The database rows go first,
/// inside one transaction. Then the app removes the blobs that no other event
/// uses, their previews, and the app's own recovery copies. The backup folder
/// that the host selected is an export and stays unchanged.
#[tauri::command]
pub async fn host_delete_event(
    app: AppHandle,
    typed_name: String,
) -> Result<EventDeleteDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| event_delete_error(EventDeleteError::NotFound))?;
        let report = delete_event_confirmed(&db, &event.id, &typed_name, now_secs())
            .map_err(|error| {
                // The DB maps a live-work refusal to text. The host keeps its
                // error codes for the dialog and passes the name check through.
                if error.contains("open round") {
                    event_delete_error(EventDeleteError::OpenRound)
                } else if error.contains("live offer") {
                    event_delete_error(EventDeleteError::LiveOffer)
                } else {
                    error
                }
            })?;
        let data = data_directory(&app)?;

        let (files_removed, mut warning) =
            remove_event_files(&data, &report.removable_blobs);
        if swap_db::backup::delete_event_from_recovery_copies(&data, &report.event_id).is_err() {
            warning = true;
        }
        if swap_db::backup::remove_staged_restore(&data, "monsquaz.db").is_err() {
            warning = true;
        }

        Ok(EventDeleteDto {
            event_name: report.event_name,
            files_removed,
            warning: warning.then(|| {
                "The event is deleted. The app could not clear one local copy. Check that this computer has free space, then restart the app."
                    .to_string()
            }),
        })
    })
    .await
}

#[tauri::command]
pub async fn host_start_queue_event(app: AppHandle) -> Result<QueueStartDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let started = start_host_queue(&db)?;
        // The first batch queued its offers: the bot sends them now, not at
        // its next tick.
        if started.offers > 0 {
            #[cfg(feature = "live")]
            app.state::<crate::live_runtime::LiveRuntime>().wake();
        }
        Ok(started)
    })
    .await
}

/// Start the queue. The one path for the app and for the e2e bridge, so the
/// two cannot disagree about what the start returns.
pub(crate) fn start_host_queue(db: &Db) -> Result<QueueStartDto, String> {
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    let wave = start_queue_event(db, &event.id, now_secs()).map_err(action_error)?;
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    Ok(QueueStartDto {
        event: summary(db, &event)?,
        offers: wave.offers,
    })
}

/// The started queue and its first batch (MSW-279): the start sends that
/// batch, so the host learns how many offers went out.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueStartDto {
    #[serde(flatten)]
    event: EventSummaryDto,
    offers: usize,
}

/// D-125: the stopped queue. Open offers and claimed turns finish. The count
/// is what the host confirmed, so the result names the same number.
#[tauri::command]
pub async fn host_stop_queue(app: AppHandle) -> Result<QueueStopDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let stopped = stop_host_queue(&db)?;
        // The stop queues a DM for every open turn and the title asks. The bot
        // sends them now, not at its next tick.
        if stopped.open_turns > 0 || stopped.titles_asked > 0 {
            #[cfg(feature = "live")]
            app.state::<crate::live_runtime::LiveRuntime>().wake();
        }
        Ok(stopped)
    })
    .await
}

/// Stop the queue. The one path for the app and for the e2e bridge, so the
/// host shows the counts that the engine stopped.
pub(crate) fn stop_host_queue(db: &Db) -> Result<QueueStopDto, String> {
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    let outcome = stop_queue_event(db, &event.id, now_secs()).map_err(action_error)?;
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    Ok(QueueStopDto {
        event: summary(db, &event)?,
        tracks_out: outcome.tracks_out,
        open_turns: outcome.open_turns,
        titles_asked: outcome.titles_asked,
        title_due_at: outcome.title_due_at,
        already_stopped: outcome.already_stopped,
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueStopDto {
    #[serde(flatten)]
    event: EventSummaryDto,
    /// The tracks that never reached the end of the queue.
    pub(super) tracks_out: usize,
    /// Turns that stay open after the stop; their people were told.
    pub(super) open_turns: usize,
    /// Final editors that got a title ask (D-125).
    pub(super) titles_asked: usize,
    /// The deadline of the title round, in UTC seconds.
    pub(super) title_due_at: Option<i64>,
    /// True when the queue was already stopped; nothing changed.
    pub(super) already_stopped: bool,
}

/// The host error codes for a starter pack upload (MSW-203).
pub(crate) const CODE_PACK_TOO_LARGE: &str = "MSW-PACK-001";

pub(crate) const CODE_PACK_TYPE: &str = "MSW-PACK-002";

pub(crate) const CODE_PACK_TWO_FORMATS: &str = "MSW-PACK-004";

pub(crate) const CODE_PACK_LOCKED: &str = "MSW-PACK-005";

pub(crate) const CODE_PACK_SEED_OPEN: &str = "MSW-PACK-006";

pub(crate) const CODE_PACK_EMPTY: &str = "MSW-PACK-008";

pub(crate) const CODE_PACK_UNREADABLE: &str = "MSW-PACK-009";

/// The host error codes for a seed round action (MSW-203).
pub(crate) const CODE_SEED_OPEN: &str = "MSW-SEED-001";

pub(crate) const CODE_SEED_CLOSE: &str = "MSW-SEED-002";

pub(crate) const CODE_SEED_EXTEND: &str = "MSW-SEED-003";

fn pack_mib(bytes: u64) -> String {
    // One size form: "20 MB", and one decimal only when the file needs it.
    let size = format!("{:.1}", bytes as f64 / (1024.0 * 1024.0));
    format!("{} MB", size.strip_suffix(".0").unwrap_or(&size))
}

/// The host sentence for a pack upload failure: the cause, then the fix, and
/// the stable code. It names no path and no token.
fn pack_upload_error(error: EngineError, event: &EventRecord) -> String {
    let settings: EventSettings = serde_json::from_str(&event.settings_json).unwrap_or_default();
    let label = "starter pack";
    match error {
        EngineError::File(swap_files::FileError::TooLarge { size, max }) => format!(
            "{CODE_PACK_TOO_LARGE}: The file is {} and the limit is {}, so choose a smaller one.",
            pack_mib(size),
            pack_mib(max)
        ),
        EngineError::File(swap_files::FileError::Empty) => format!(
            "{CODE_PACK_EMPTY}: The file is empty, so choose a file that has samples or a module."
        ),
        EngineError::PackTypeRejected { extension } => {
            let chosen = if extension.is_empty() {
                "a file with no extension".to_string()
            } else {
                format!("a .{extension} file")
            };
            format!(
                "{CODE_PACK_TYPE}: A starter pack is a module, a zip, or one .wav/.flac/.mp3/.ogg file, not {chosen}."
            )
        }
        EngineError::PackTwoFormats { first, second } => format!(
            "{CODE_PACK_TWO_FORMATS}: The {label} zip has a .{first} module and a .{second} module, and one pack takes one format, so keep one format."
        ),
        EngineError::PackZipUnreadable => format!(
            "{CODE_PACK_UNREADABLE}: The zip cannot be opened, so choose the file again or make a new zip."
        ),
        EngineError::PackLocked { locked_at } => format!(
            "{CODE_PACK_LOCKED}: The {label} locked on {} when Round 1 opened, and this event keeps it, so use a new event to change it.",
            format_local_time(
                locked_at,
                settings.host_timezone.as_deref().unwrap_or("UTC")
            )
        ),
        EngineError::PackSeedRoundOpen => format!(
            "{CODE_PACK_SEED_OPEN}: Joining has already opened, and the {label} cannot change after it, so use a new event to change it."
        ),
        other => other.to_string(),
    }
}

/// The host sentence for a seed round open failure: the cause, then the fix.
/// D-122: rounds mode names Round 1; the queue names joining.
fn seed_open_error(error: EngineError, mode: Mode) -> String {
    let (step, lower) = step_names(mode);
    match error {
        EngineError::WrongEventState {
            state: EventState::Signup,
            ..
        } => format!("{CODE_SEED_OPEN}: {step} is already open, so the event can take seeds."),
        EngineError::WrongEventState { .. } => format!(
            "{CODE_SEED_OPEN}: The event has moved past {lower}, so {lower} cannot open again."
        ),
        EngineError::SeedRoundNotOpen => {
            format!("{CODE_SEED_OPEN}: The deadline must be in the future, so choose a later time.")
        }
        other => other.to_string(),
    }
}

/// The stored mode of an event.
fn event_mode(event: &EventRecord) -> Mode {
    serde_json::from_str::<EventSettings>(&event.settings_json)
        .unwrap_or_default()
        .mode
}

/// "Round 1" in rounds mode, "Joining"/"joining" in the queue (D-116).
fn step_names(mode: Mode) -> (&'static str, &'static str) {
    if mode == Mode::Queue {
        ("Joining", "joining")
    } else {
        ("Round 1", "Round 1")
    }
}

/// The host sentence for a seed round close failure: the cause, then the fix.
fn seed_close_error(error: EngineError, mode: Mode) -> String {
    let close = super::mission::close_verb(mode);
    match error {
        EngineError::SeedMinimum { seeds, minimum } => format!(
            "{CODE_SEED_CLOSE}: At least {minimum} seeds are needed and there are {seeds}, so wait for more seeds."
        ),
        EngineError::NoSeededTracks => format!(
            "{CODE_SEED_CLOSE}: The event has no seeded tracks, so wait for seeds before you {close}."
        ),
        EngineError::NoParticipants => format!(
            "{CODE_SEED_CLOSE}: The event has no active participants, so wait for people to join before you {close}."
        ),
        EngineError::LateSeedsPending { count } => format!(
            "{CODE_SEED_CLOSE}: {count} late seeds wait for a decision, so accept or decline each one."
        ),
        EngineError::WrongEventState { .. } => format!(
            "{CODE_SEED_CLOSE}: {} is not open, so you cannot fix the participants yet.",
            step_names(mode).0
        ),
        other => other.to_string(),
    }
}

/// The host sentence for a seed deadline move failure: the cause, then the fix.
fn seed_extend_error(error: EngineError, mode: Mode) -> String {
    let (step, lower) = step_names(mode);
    match error {
        EngineError::SeedRoundClosed => {
            format!("{CODE_SEED_EXTEND}: {step} is closed, so its deadline cannot move.")
        }
        EngineError::SeedRoundNotOpen => {
            format!("{CODE_SEED_EXTEND}: {step} is not open, so there is no deadline to move.")
        }
        EngineError::WrongEventState {
            state: EventState::Draft,
            ..
        } => {
            format!("{CODE_SEED_EXTEND}: {step} is not open yet, so there is no deadline to move.")
        }
        EngineError::WrongEventState { .. } => format!(
            "{CODE_SEED_EXTEND}: The event has moved past {lower}, so its deadline cannot move."
        ),
        other => other.to_string(),
    }
}

#[tauri::command]
pub async fn host_upload_pack(app: AppHandle, path: String) -> Result<PackDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let store = open_store(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let source = Path::new(&path);
        let filename = source
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| "the pack file has no name".to_string())?;
        let bytes = fs::read(source).map_err(|error| error.to_string())?;
        let outcome = upload_pack(&db, &store, &event.id, filename, &bytes, now_secs())
            .map_err(|error| pack_upload_error(error, &event))?;
        Ok(PackDto {
            id: outcome.id,
            filename: filename.to_string(),
            sha256: outcome.sha256,
            size: outcome.size,
            locked: false,
        })
    })
    .await
}

#[tauri::command]
pub async fn host_open_seed_round(
    app: AppHandle,
    deadline_at: i64,
    channel_id: Option<String>,
) -> Result<EventSummaryDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        open_seed_round(
            &db,
            &event.id,
            deadline_at,
            channel_id.as_deref(),
            now_secs(),
        )
        .map_err(|error| seed_open_error(error, event_mode(&event)))?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        summary(&db, &event)
    })
    .await
}

#[tauri::command]
pub async fn host_extend_seed_deadline(
    app: AppHandle,
    deadline_at: i64,
) -> Result<EventSummaryDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        extend_seed_deadline(&db, &event.id, deadline_at, now_secs())
            .map_err(|error| seed_extend_error(error, event_mode(&event)))?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        summary(&db, &event)
    })
    .await
}

#[tauri::command]
pub async fn host_reopen_seed_round(
    app: AppHandle,
    deadline_at: i64,
) -> Result<ReopenSeedRoundDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let outcome = reopen_seed_round(&db, &event.id, deadline_at, now_secs())
            .map_err(|error| error.to_string())?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        Ok(ReopenSeedRoundDto {
            event: summary(&db, &event)?,
            voided_plan: outcome.voided_plan,
        })
    })
    .await
}

/// D-124: the reopen answer names the draft plan that the engine voided, so
/// the host sees which schedule was set aside.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReopenSeedRoundDto {
    event: EventSummaryDto,
    voided_plan: Option<u32>,
}

#[tauri::command]
pub async fn host_pending_late_seeds(app: AppHandle) -> Result<Vec<LateSeedDto>, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let now = now_secs();
        pending_late_seeds(&db, &event.id)
            .map_err(|error| error.to_string())?
            .into_iter()
            .map(|seed| late_seed_dto(&db, seed, now))
            .collect()
    })
    .await
}

#[tauri::command]
pub async fn host_decide_late_seed(
    app: AppHandle,
    id: String,
    accept: bool,
    reason: Option<String>,
) -> Result<EventSummaryDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        if accept {
            accept_late_seed(&db, &event.id, &id, now_secs()).map_err(|error| error.to_string())?;
        } else {
            reject_late_seed(
                &db,
                &event.id,
                &id,
                reason.as_deref().unwrap_or("not a fit for this event"),
                now_secs(),
            )
            .map_err(|error| error.to_string())?;
        }
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        summary(&db, &event)
    })
    .await
}

/// Keep one starter pack review mark, or ask that person for a new seed
/// (MSW-124). The answer is the remaining open marks, so the card always shows
/// what is still open.
#[tauri::command]
pub async fn host_decide_seed_review(
    app: AppHandle,
    track_code: String,
    keep: bool,
) -> Result<Vec<SeedReviewDto>, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        swap_engine::decide_seed_review(&db, &event.id, &track_code, keep, "Host", now_secs())
            .map_err(|error| error.to_string())?;
        seed_reviews(&db, &event.id)
    })
    .await
}

/// Post the join message to the announcement channel (MSW-240). The copy is the
/// one the host read on mission control. The answer is false when this text is
/// already posted.
#[tauri::command]
pub async fn host_post_join_message(app: AppHandle, content: String) -> Result<bool, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let settings = read_settings(&app).unwrap_or_default();
        let channel = settings.announcement_channel_id.trim().to_string();
        if channel.is_empty() {
            return Err("Map the announcement channel in Settings first.".to_string());
        }
        let queued = swap_engine::post_join_message(&db, &event.id, &channel, &content, now_secs())
            .map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        Ok(queued)
    })
    .await
}

#[tauri::command]
pub async fn host_lock_roster(app: AppHandle) -> Result<RosterLockDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        lock_host_roster(&db)
    })
    .await
}

pub(super) fn lock_host_roster(db: &Db) -> Result<RosterLockDto, String> {
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    let now = now_secs();
    let mode = event_mode(&event);
    let outcome = lock_roster(db, &event.id, now).map_err(|error| seed_close_error(error, mode))?;
    Ok(RosterLockDto {
        active: outcome.active,
        dropped: outcome.dropped,
    })
}

#[tauri::command]
pub async fn host_start_event(
    app: AppHandle,
    accept_gaps: Option<bool>,
) -> Result<PlanDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let settings = read_settings(&app).unwrap_or_default();
        let channel = settings.announcement_channel_id.trim().to_string();
        let result = start_host_event_with_channel(
            &db,
            if channel.is_empty() {
                None
            } else {
                Some(channel.as_str())
            },
            accept_gaps.unwrap_or(false),
        );
        if result.is_ok() {
            #[cfg(feature = "live")]
            app.state::<crate::live_runtime::LiveRuntime>().wake();
        }
        result
    })
    .await
}

pub(super) fn start_host_event_with_channel(
    db: &Db,
    channel_id: Option<&str>,
    accept_gaps: bool,
) -> Result<PlanDataDto, String> {
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    let now = now_secs();
    let settings: swap_engine::EventSettings =
        serde_json::from_str(&event.settings_json).unwrap_or_default();
    // The engine writes the state change and the "Event started" audit entry
    // in one transaction (MSW-147).
    if settings.mode == swap_engine::Mode::Queue {
        start_queue_event(db, &event.id, now).map_err(action_error)?;
    } else if accept_gaps {
        start_event_accepting_gaps(db, &event.id, channel_id, now).map_err(action_error)?;
    } else {
        start_event_with_channel(db, &event.id, channel_id, now).map_err(action_error)?;
    }
    plan_data(db)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::tests::{seed_person, seed_track, test_db};
    use crate::host::{
        ACTION_NOT_RECORDED, EventDraftDto, SettingsDto, audit_log, current_event,
        generate_host_plan, people_data, plan_data, repair_host_groups, set_participant_paused,
        summary,
    };
    use std::fs;
    use std::path::PathBuf;
    use swap_core::{EventState, RoundKind, RoundStatus};
    use swap_db::{AuditRepo, Db, EventRecord, EventRepo, MetaRepo, PlanRepo, RoundRepo};
    use swap_engine::{EngineError, EventSettings, Mode, next_queue_release};

    // R4 M1 / D-122: a rounds-mode error names Round 1, the queue names joining.
    #[test]
    fn the_round_1_errors_name_the_step_of_the_mode() {
        let wrong = || EngineError::WrongEventState {
            action: "test",
            state: EventState::Active,
            expected: "signup",
        };
        let rounds = [
            seed_open_error(wrong(), Mode::Classic),
            seed_close_error(wrong(), Mode::Classic),
            seed_extend_error(EngineError::SeedRoundClosed, Mode::Classic),
            seed_extend_error(wrong(), Mode::Classic),
        ];
        for text in &rounds {
            assert!(text.contains("Round 1"), "{text}");
            assert!(!text.to_lowercase().contains("joining"), "{text}");
        }
        assert!(seed_extend_error(EngineError::SeedRoundClosed, Mode::Queue).contains("Joining"));
    }

    fn pack_event(name: &str, _pack_type: &str, _required: bool) -> (Db, PathBuf, EventRecord) {
        let (db, directory) = test_db(name);
        let summary = create_host_event(
            &db,
            EventDraftDto {
                name: "Pack errors".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        let event = EventRepo::get(db.conn(), &summary.id).unwrap().unwrap();
        (db, directory, event)
    }

    #[test]
    fn a_large_pack_error_names_the_size_the_limit_and_a_smaller_file() {
        let (_, _, event) = pack_event("pack-too-large", "Module template + samples", true);
        let text = pack_upload_error(
            EngineError::File(swap_files::FileError::TooLarge {
                size: 24 * 1024 * 1024,
                max: 20 * 1024 * 1024,
            }),
            &event,
        );
        assert!(text.starts_with(CODE_PACK_TOO_LARGE), "{text}");
        assert!(
            text.contains("The file is 24 MB and the limit is 20 MB"),
            "{text}"
        );
        assert!(text.contains("choose a smaller one"), "{text}");
        assert!(!text.contains('/'), "the sentence has no path: {text}");
    }

    #[test]
    fn a_wrong_kind_error_names_the_accepted_kinds() {
        let (_, _, event) = pack_event("pack-wrong-kind", "Module template + samples", true);
        let text = pack_upload_error(
            EngineError::PackTypeRejected {
                extension: "pdf".to_string(),
            },
            &event,
        );
        assert!(text.starts_with(CODE_PACK_TYPE), "{text}");
        assert!(
            text.contains("a module, a zip, or one .wav/.flac/.mp3/.ogg file"),
            "{text}"
        );
        assert!(text.contains("not a .pdf file"), "{text}");
    }

    #[test]
    fn a_zip_with_two_formats_names_both_formats() {
        let (_, _, event) = pack_event("pack-two-formats", "Module template + samples", true);
        let text = pack_upload_error(
            EngineError::PackTwoFormats {
                first: "mod".to_string(),
                second: "xm".to_string(),
            },
            &event,
        );
        assert!(text.starts_with(CODE_PACK_TWO_FORMATS), "{text}");
        assert!(text.contains("a .mod module and a .xm module"), "{text}");
        assert!(text.contains("keep one format"), "{text}");
    }

    #[test]
    fn a_locked_pack_error_names_the_time_and_the_pack_that_stays() {
        let (_, _, event) = pack_event("pack-locked", "Module template + samples", true);
        let text = pack_upload_error(
            EngineError::PackLocked {
                locked_at: 1_700_000_000,
            },
            &event,
        );
        assert!(text.starts_with(CODE_PACK_LOCKED), "{text}");
        assert!(text.contains("locked on 14 Nov, 23:13"), "{text}");
        assert!(text.contains("this event keeps it"), "{text}");
        assert!(text.contains("use a new event"), "{text}");
    }

    #[test]
    fn a_pack_after_the_seed_round_opens_names_where_to_change_it() {
        let (_, _, event) = pack_event("pack-seed-open", "Module template + samples", true);
        let text = pack_upload_error(EngineError::PackSeedRoundOpen, &event);
        assert!(text.starts_with(CODE_PACK_SEED_OPEN), "{text}");
        assert!(text.contains("Joining has already opened"), "{text}");
        assert!(text.contains("use a new event"), "{text}");
    }

    #[test]
    fn an_empty_pack_error_names_the_empty_file() {
        let (_, _, event) = pack_event("pack-empty", "Module template + samples", true);
        let text = pack_upload_error(EngineError::File(swap_files::FileError::Empty), &event);
        assert!(text.starts_with(CODE_PACK_EMPTY), "{text}");
        assert!(text.contains("The file is empty"), "{text}");
        assert!(text.contains("choose a file"), "{text}");
    }

    // scenario: An unreadable pack zip is refused
    #[test]
    fn an_unreadable_pack_error_names_the_zip() {
        let (_, _, event) = pack_event("pack-unreadable", "Module template + samples", true);
        let text = pack_upload_error(EngineError::PackZipUnreadable, &event);
        assert!(text.starts_with(CODE_PACK_UNREADABLE), "{text}");
        assert!(text.contains("zip cannot be opened"), "{text}");
        assert!(text.contains("choose the file again"), "{text}");
    }

    #[test]
    fn the_queue_settings_round_trip_through_the_host_dto() {
        let (db, _directory) = test_db("queue-expiry-settings");
        let draft = EventDraftDto {
            name: "Queue Settings".to_string(),
            mode: "Queue".to_string(),
            host_timezone: "America/New_York".to_string(),
            claim_reminder_hours: Some(6),
            queue_release_time: "21:30".to_string(),
            ..default_draft()
        };
        let created = create_host_event(&db, draft).unwrap();
        let event = EventRepo::get(db.conn(), &created.id).unwrap().unwrap();
        let settings: EventSettings = serde_json::from_str(&event.settings_json).unwrap();
        assert_eq!(settings.host_timezone.as_deref(), Some("America/New_York"));
        assert_eq!(settings.claim_reminder_secs, Some(6 * 3_600));

        let setup = setup_data(&db, "Europe/Stockholm").unwrap();
        assert_eq!(setup.draft.host_timezone, "America/New_York");
        assert_eq!(setup.draft.claim_reminder_hours, Some(6));

        let bad = EventDraftDto {
            name: "Bad Reminder".to_string(),
            mode: "Queue".to_string(),
            claim_window_hours: 6,
            claim_reminder_hours: Some(6),
            ..default_draft()
        };
        assert!(create_host_event(&db, bad).is_err());
    }

    #[test]
    fn the_setup_reports_the_exchange_rounds_that_cannot_be_dropped() {
        let (db, _directory) = test_db("setup-min-rounds");
        create_host_event(
            &db,
            EventDraftDto {
                name: "Rounds Floor".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        assert_eq!(
            setup_data(&db, "Europe/Stockholm")
                .unwrap()
                .min_exchange_rounds,
            0
        );

        let event = current_event(&db).unwrap().unwrap();
        PlanRepo::insert(
            db.conn(),
            &swap_db::PlanRecord {
                event_id: event.id.clone(),
                version: 1,
                seed: 7,
                rounds: 1,
                settings_json: "{}".to_string(),
                committed_at: 100,
                reason: None,
            },
        )
        .unwrap();
        assert_eq!(
            setup_data(&db, "Europe/Stockholm")
                .unwrap()
                .min_exchange_rounds,
            1
        );

        // Two rounds already opened: the plan may say 1, the floor is 2.
        for (round_no, status, closed_at) in [
            (2, RoundStatus::Open, None),
            (3, RoundStatus::Closed, Some(150)),
        ] {
            RoundRepo::insert(
                db.conn(),
                &swap_db::EventRoundRecord {
                    event_id: event.id.clone(),
                    round_no,
                    kind: RoundKind::Exchange,
                    status,
                    opened_at: Some(100),
                    closed_at,
                    deadline_at: Some(200),
                    original_deadline_at: Some(200),
                    final_round: false,
                    deadline_moves: 0,
                },
            )
            .unwrap();
        }
        assert_eq!(
            setup_data(&db, "Europe/Stockholm")
                .unwrap()
                .min_exchange_rounds,
            2
        );
    }

    // scenario: Setup saves the current event
    #[test]
    fn the_setup_saves_the_current_event_and_never_creates_another() {
        let (db, directory) = test_db("setup-save");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Winter Swap".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        let setup = setup_data(&db, "Europe/Stockholm").unwrap();
        assert!(!setup.locked);
        assert_eq!(setup.locked_when, None);
        assert!(setup.editable.contains(&"rounds".to_string()));

        let saved = update_host_event(
            &db,
            EventDraftDto {
                name: "Spring Swap".to_string(),
                rounds: Some(4),
                ..default_draft()
            },
            "Europe/Stockholm",
        )
        .unwrap();

        assert_eq!(saved.notice, None);
        assert_eq!(saved.draft.name, "Spring Swap");
        assert_eq!(saved.draft.rounds, Some(4));
        assert_eq!(saved.event.map(|event| event.id), Some(created.id.clone()));
        let count: i64 = db
            .conn()
            .query_row("SELECT COUNT(*) FROM events", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 1, "a save never creates a second event");
        // One audit entry for each changed field: the name and the rounds.
        let changed: Vec<String> = AuditRepo::list_for_event(db.conn(), &created.id)
            .unwrap()
            .into_iter()
            .filter(|entry| entry.action.starts_with("Settings changed:"))
            .map(|entry| entry.action)
            .collect();
        assert_eq!(changed.len(), 2, "{changed:?}");
        assert!(
            changed.iter().any(|action| action.contains("name")),
            "{changed:?}"
        );
        assert!(
            changed.iter().any(|action| action.contains("rounds")),
            "{changed:?}"
        );
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_setup_reports_the_lock_and_the_editable_fields() {
        let (db, directory) = test_db("setup-locked");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Winter Swap".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        EventRepo::set_state(
            db.conn(),
            &created.id,
            swap_core::EventState::ScheduleReview,
            100,
        )
        .unwrap();

        let setup = setup_data(&db, "Europe/Stockholm").unwrap();
        assert!(setup.locked);
        assert_eq!(setup.locked_when.as_deref(), Some("after Round 1 closes"));
        assert_eq!(
            setup.editable,
            vec![
                "round_length",
                "final_round_length",
                "claim_window",
                "extension_policy",
                "auto_skip"
            ]
        );

        let error = update_host_event(
            &db,
            EventDraftDto {
                name: "Winter Swap".to_string(),
                rounds: Some(4),
                ..default_draft()
            },
            "Europe/Stockholm",
        )
        .unwrap_err();
        assert_eq!(error, "The rounds cannot change after Round 1 closes.");
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // D-033/D-126: both queue windows stay editable in the schedule review
    // and lock when the queue starts. The setup names that reason.
    #[test]
    fn a_started_queue_locks_the_claim_and_edit_windows() {
        let (db, directory) = test_db("queue-window-lock");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Queue Windows".to_string(),
                mode: "Queue".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        EventRepo::set_state(
            db.conn(),
            &created.id,
            swap_core::EventState::ScheduleReview,
            100,
        )
        .unwrap();
        let review = setup_data(&db, "Europe/Stockholm").unwrap();
        assert!(review.editable.contains(&"claim_window".to_string()));
        assert!(review.editable.contains(&"round_length".to_string()));

        EventRepo::set_state(db.conn(), &created.id, swap_core::EventState::Active, 101).unwrap();
        let started = setup_data(&db, "Europe/Stockholm").unwrap();
        assert!(!started.editable.contains(&"claim_window".to_string()));
        assert!(!started.editable.contains(&"round_length".to_string()));
        assert_eq!(
            started.round_length_locked_reason.as_deref(),
            Some("The queue has started, so the claim and edit windows stay.")
        );
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_setup_after_lock_saves_the_round_length() {
        let (db, directory) = test_db("setup-locked-save");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Winter Swap".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        EventRepo::set_state(db.conn(), &created.id, swap_core::EventState::Active, 100).unwrap();

        let saved = update_host_event(
            &db,
            EventDraftDto {
                name: "Winter Swap".to_string(),
                round_window_hours: 36,
                ..default_draft()
            },
            "Europe/Stockholm",
        )
        .unwrap();

        assert_eq!(saved.draft.round_window_hours, 36);
        assert!(saved.locked);
        let entries = AuditRepo::list_for_event(db.conn(), &created.id).unwrap();
        let change = entries
            .iter()
            .find(|entry| entry.action == "Round length changed")
            .unwrap_or_else(|| panic!("{entries:?}"));
        assert_eq!(change.subject.as_deref(), Some("R2"));
        let detail: serde_json::Value = serde_json::from_str(&change.detail_json).unwrap();
        assert_eq!(detail["oldSecs"], 24 * 3_600);
        assert_eq!(detail["newSecs"], 36 * 3_600);
        assert_eq!(detail["reason"], "group_needs_time");
        assert!(entries.iter().all(|entry| entry.actor == "Host"));
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_setup_names_the_round_length_bound_and_the_round_it_starts_from() {
        let (db, directory) = test_db("setup-round-bound");
        create_host_event(
            &db,
            EventDraftDto {
                name: "Winter Swap".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        let setup = setup_data(&db, "Europe/Stockholm").unwrap();
        assert_eq!(setup.round_length_min_hours, 24);
        assert_eq!(setup.round_length_max_hours, 336);
        assert_eq!(setup.round_length_from_round, Some(2));
        assert_eq!(setup.round_length_locked_reason, None);
        assert!(setup.draft.round_length_reason == "group_needs_time");

        // Once every round is open, the control stays but names the reason.
        let event = current_event(&db).unwrap().unwrap();
        EventRepo::set_state(db.conn(), &event.id, swap_core::EventState::Active, 100).unwrap();
        RoundRepo::insert(
            db.conn(),
            &swap_db::EventRoundRecord {
                event_id: event.id.clone(),
                round_no: 2,
                kind: RoundKind::Exchange,
                status: RoundStatus::Open,
                opened_at: Some(100),
                closed_at: None,
                deadline_at: None,
                original_deadline_at: None,
                final_round: true,
                deadline_moves: 0,
            },
        )
        .unwrap();
        let setup = setup_data(&db, "Europe/Stockholm").unwrap();
        assert!(!setup.editable.contains(&"round_length".to_string()));
        assert_eq!(setup.round_length_from_round, None);
        assert_eq!(
            setup.round_length_locked_reason.as_deref(),
            Some("Every round is open or closed, so the round length stays.")
        );

        // A revealed event hides the change card, so it names no reason.
        EventRepo::set_state(db.conn(), &event.id, swap_core::EventState::Reveal, 100).unwrap();
        let setup = setup_data(&db, "Europe/Stockholm").unwrap();
        assert!(setup.editable.is_empty());
        assert_eq!(setup.round_length_from_round, None);
        assert_eq!(setup.round_length_locked_reason, None);
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: A classic event ignores the queue claim reminder
    #[test]
    fn a_classic_event_ignores_a_stale_invalid_reminder() {
        let (db, directory) = test_db("classic-reminder");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Classic Reminder".to_string(),
                claim_window_hours: 6,
                claim_reminder_hours: Some(6),
                ..default_draft()
            },
        )
        .unwrap();
        let event = EventRepo::get(db.conn(), &created.id).unwrap().unwrap();
        let settings: EventSettings = serde_json::from_str(&event.settings_json).unwrap();
        assert_eq!(settings.mode, Mode::Classic);
        assert_eq!(settings.claim_reminder_secs, None);

        let setup = setup_data(&db, "Europe/Stockholm").unwrap();
        assert_eq!(setup.draft.claim_reminder_hours, None);

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: An old event uses UTC for the release
    #[test]
    fn a_pre_014_queue_event_uses_the_utc_release_anchor() {
        let (db, _directory) = test_db("old-queue-event");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Old Queue".to_string(),
                mode: "Queue".to_string(),
                host_timezone: "Europe/Stockholm".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        let old_json = serde_json::json!({
            "mode": "async",
            "claim_window_secs": 21_600
        })
        .to_string();
        db.conn()
            .execute(
                "UPDATE events SET settings_json = ?1 WHERE id = ?2",
                [old_json.as_str(), created.id.as_str()],
            )
            .unwrap();

        let setup = setup_data(&db, "Europe/Stockholm").unwrap();
        assert_eq!(setup.draft.host_timezone, "UTC");
        assert_eq!(setup.draft.claim_reminder_hours, None);
        let release = next_queue_release(&db, &created.id, 1_768_435_200).unwrap();
        assert_eq!(release.next_wave, 1);
        assert_eq!(
            release.next_at, 1_768_500_000,
            "the first batch is 18:00 UTC on 15 January 2026"
        );
    }

    // scenario: Rotate both is refused
    #[test]
    fn rotate_both_is_refused_and_the_event_keeps_its_rotation() {
        let (db, directory) = test_db("rotate-both");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Groups".to_string(),
                group_count: 2,
                group_size: 5,
                rotation: "Track pools".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        assert_eq!(created.rotation, "Track pools");
        let error = create_host_event(
            &db,
            EventDraftDto {
                name: "Groups again".to_string(),
                group_count: 2,
                group_size: 5,
                rotation: "Both".to_string(),
                ..default_draft()
            },
        )
        .unwrap_err();
        assert!(error.contains("rotation"), "{error}");
        let current = current_event(&db).unwrap().unwrap();
        assert_eq!(current.id, created.id);
        assert_eq!(summary(&db, &current).unwrap().rotation, "Track pools");
        let _ = fs::remove_dir_all(directory);
    }

    #[test]
    fn the_setup_people_and_plan_commands_read_the_same_event() {
        let (db, directory) = test_db("event-round-trip");
        let draft = EventDraftDto {
            name: "Test Rotation".to_string(),
            rounds: Some(2),
            group_count: 2,
            group_size: 2,
            ..default_draft()
        };
        let created = create_host_event(&db, draft).unwrap();
        assert_eq!(created.name, "Test Rotation");
        // No seeds yet: the cap of 2 is not a plan.
        assert_eq!(created.exchange_cap, Some(2));
        assert_eq!(created.exchange_rounds, 0);

        let setup = setup_data(&db, "Europe/Stockholm").unwrap();
        assert!(!setup.first_run);
        assert_eq!(setup.event.as_ref().unwrap().name, "Test Rotation");
        assert_eq!(setup.draft.name, "Test Rotation");

        let people = people_data(&db).unwrap();
        assert_eq!(people.event.as_ref().unwrap().name, "Test Rotation");
        assert!(people.rows.is_empty());

        let plan = plan_data(&db).unwrap();
        assert_eq!(plan.status, "No plan");
        assert_eq!(plan.exchange_rounds, 0);
        assert_eq!(plan.tracks, 0);

        seed_person(&db, &created.id, "u-alice", "Alice");
        seed_person(&db, &created.id, "u-bob", "Bob");
        seed_track(&db, &created.id, "A1", "u-alice");
        seed_track(&db, &created.id, "B1", "u-bob");

        let people = people_data(&db).unwrap();
        assert_eq!(people.rows.len(), 2);
        assert_eq!(people.rows[0].seed_track.as_deref(), Some("A1"));
        assert_eq!(people.rows[1].seed_track.as_deref(), Some("B1"));

        let paused = set_participant_paused(&db, "u-alice", true).unwrap();
        assert_eq!(paused.rows[0].status, "Paused");
        let resumed = set_participant_paused(&db, "u-alice", false).unwrap();
        assert_eq!(resumed.rows[0].status, "Ready");
        let entries = audit_log(&db, &SettingsDto::default()).unwrap();
        assert_eq!(entries[0].action, "Participant resumed");
        assert_eq!(entries[1].action, "Participant paused");

        PlanRepo::insert(
            db.conn(),
            &swap_db::PlanRecord {
                event_id: created.id.clone(),
                version: 1,
                seed: 7,
                rounds: 2,
                settings_json: "{}".to_string(),
                committed_at: 100,
                reason: None,
            },
        )
        .unwrap();
        for (round, track, person) in [(0, "A1", "u-bob"), (0, "B1", "u-alice")] {
            PlanRepo::insert_assignment(
                db.conn(),
                &swap_db::PlanAssignmentRecord {
                    event_id: created.id.clone(),
                    plan_version: 1,
                    round,
                    track_code: track.to_string(),
                    participant_id: person.to_string(),
                },
            )
            .unwrap();
        }

        let plan = plan_data(&db).unwrap();
        assert_eq!(plan.status, "Draft");
        assert_eq!(plan.matrix.len(), 2);
        assert_eq!(plan.graph.edges.len(), 2);
        assert!(
            plan.graph
                .edges
                .iter()
                .any(|edge| edge.track_code == "A1" && edge.participant_name == "Bob")
        );
        assert!(
            plan.matrix
                .iter()
                .find(|track| track.track_code == "A1")
                .unwrap()
                .cells
                .iter()
                .any(|cell| cell.participant_name == "Bob")
        );
        assert!(plan.groups.is_empty());

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    /// Make the next audit entry with this action fail, to prove that the
    /// change and its audit entry commit together (MSW-147).
    fn fail_audit(db: &Db, action: &str) {
        db.conn()
            .execute_batch(&format!(
                "DROP TRIGGER IF EXISTS inject_audit_failure;
                 CREATE TRIGGER inject_audit_failure BEFORE INSERT ON audit_log
                 WHEN NEW.action = '{action}'
                 BEGIN SELECT RAISE(ABORT, 'injected audit failure'); END;"
            ))
            .unwrap();
    }

    fn heal_audit(db: &Db) {
        db.conn()
            .execute_batch("DROP TRIGGER inject_audit_failure")
            .unwrap();
    }

    // scenario: A failed audit entry leaves no partial change
    #[test]
    fn a_failed_audit_entry_leaves_no_partial_host_write() {
        let (db, directory) = test_db("partial-writes");

        fail_audit(&db, "Event created");
        let draft = EventDraftDto {
            name: "Atomic Create".to_string(),
            ..default_draft()
        };
        assert_eq!(
            create_host_event(&db, draft).unwrap_err(),
            ACTION_NOT_RECORDED
        );
        let events: i64 = db
            .conn()
            .query_row("SELECT COUNT(*) FROM events", [], |row| row.get(0))
            .unwrap();
        assert_eq!(events, 0);
        assert!(
            MetaRepo::get(db.conn(), "host.current_event")
                .unwrap()
                .is_none()
        );
        heal_audit(&db);

        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Atomic Groups".to_string(),
                rounds: Some(4),
                group_mode: "Manual".to_string(),
                group_count: 2,
                group_size: 4,
                ..default_draft()
            },
        )
        .unwrap();
        for index in 0..10 {
            let id = format!("u-{index:02}");
            seed_person(&db, &created.id, &id, &format!("Person {index:02}"));
            seed_track(&db, &created.id, &format!("T{index:02}"), &id);
        }
        lock_host_roster(&db).unwrap();

        fail_audit(&db, "Schedule generated");
        assert_eq!(generate_host_plan(&db).unwrap_err(), ACTION_NOT_RECORDED);
        assert!(PlanRepo::latest(db.conn(), &created.id).unwrap().is_none());
        heal_audit(&db);
        generate_host_plan(&db).unwrap();

        fail_audit(&db, "Groups repaired");
        assert_eq!(repair_host_groups(&db).unwrap_err(), ACTION_NOT_RECORDED);
        assert_eq!(
            PlanRepo::latest(db.conn(), &created.id)
                .unwrap()
                .unwrap()
                .version,
            1
        );
        heal_audit(&db);

        fail_audit(&db, "Event started");
        assert_eq!(
            start_host_event_with_channel(&db, None, false).unwrap_err(),
            ACTION_NOT_RECORDED
        );
        assert_eq!(
            EventRepo::get(db.conn(), &created.id)
                .unwrap()
                .unwrap()
                .state,
            EventState::ScheduleReview
        );
        heal_audit(&db);
        start_host_event_with_channel(&db, None, false).unwrap();

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: A failed audit entry leaves no partial change
    #[test]
    fn a_failed_audit_entry_leaves_an_queue_event_unstarted() {
        let (db, directory) = test_db("partial-queue-start");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Atomic Queue".to_string(),
                mode: "Queue".to_string(),
                rounds: Some(3),
                ..default_draft()
            },
        )
        .unwrap();
        for index in 0..4 {
            let id = format!("u-{index:02}");
            seed_person(&db, &created.id, &id, &format!("Person {index:02}"));
            seed_track(&db, &created.id, &format!("T{index:02}"), &id);
        }
        lock_host_roster(&db).unwrap();
        fail_audit(&db, "Event started");
        assert_eq!(
            start_host_event_with_channel(&db, None, false).unwrap_err(),
            ACTION_NOT_RECORDED
        );
        assert_eq!(
            EventRepo::get(db.conn(), &created.id)
                .unwrap()
                .unwrap()
                .state,
            EventState::ScheduleReview
        );

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // D-125: the host stops the queue through the app, not only the engine.
    #[test]
    fn the_host_stops_a_queue_and_names_the_tracks_that_were_out() {
        let (db, directory) = test_db("host-stop-queue");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Stopped Queue".to_string(),
                mode: "Queue".to_string(),
                rounds: Some(3),
                ..default_draft()
            },
        )
        .unwrap();
        for index in 0..4 {
            let id = format!("u-{index:02}");
            seed_person(&db, &created.id, &id, &format!("Person {index:02}"));
            seed_track(&db, &created.id, &format!("T{index:02}"), &id);
        }
        lock_host_roster(&db).unwrap();
        let started = start_host_queue(&db).unwrap();
        assert!(started.offers > 0, "the first batch went out");
        let stopped = stop_host_queue(&db).unwrap();
        assert_eq!(stopped.tracks_out, 4);
        assert_eq!(stopped.open_turns, 4);
        assert_eq!(stopped.titles_asked, 0, "no one submitted a final edit yet");
        let due = stopped
            .title_due_at
            .expect("the stop opens the title round");
        assert!(
            due >= now_secs() + 23 * 3600 && due <= now_secs() + 25 * 3600,
            "the title window is 24 hours"
        );
        assert!(
            !swap_engine::queue_done(&db, &created.id, now_secs() + 60).unwrap(),
            "open turns keep the stopped queue open (D-126)"
        );
        // A second stop changes nothing and sends no second message.
        let again = stop_host_queue(&db).unwrap();
        assert!(again.already_stopped);

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_bad_draft_does_not_create_an_event() {
        let (db, directory) = test_db("bad-draft");
        let draft = EventDraftDto {
            name: "   ".to_string(),
            ..default_draft()
        };
        assert!(create_host_event(&db, draft).is_err());
        assert!(setup_data(&db, "Europe/Stockholm").unwrap().first_run);
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // D-117 removes the schedule commitment. The start still posts one
    // announcement and writes one audit entry.
    #[test]
    fn starting_an_event_posts_the_announcement() {
        use swap_db::DeliveryRepo;

        let (db, directory) = test_db("start-commitment");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Locked Swap".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        for (id, name, code) in [
            ("u-alice", "Alice", "A1"),
            ("u-bob", "Bob", "B1"),
            ("u-carol", "Carol", "C1"),
        ] {
            seed_person(&db, &created.id, id, name);
            seed_track(&db, &created.id, code, id);
        }
        lock_host_roster(&db).unwrap();
        generate_host_plan(&db).unwrap();
        assert_eq!(DeliveryRepo::count_pending(db.conn()).unwrap(), 0);

        let started = start_host_event_with_channel(&db, Some("announce"), false).unwrap();
        assert!(started.committed);
        let pending = DeliveryRepo::pending(db.conn(), 10).unwrap();
        assert_eq!(
            pending
                .iter()
                .filter(|delivery| delivery.kind == "channel")
                .count(),
            1,
            "one announcement"
        );
        let channel = pending
            .iter()
            .find(|delivery| delivery.kind == "channel")
            .unwrap();
        assert!(
            channel
                .payload
                .windows("announce".len())
                .any(|window| window == b"announce")
        );

        let entries = AuditRepo::list_for_event(db.conn(), &created.id).unwrap();
        let entry = entries
            .iter()
            .find(|entry| entry.action == "Event started")
            .unwrap();
        assert_eq!(entry.subject.as_deref(), Some("Plan v1"));
        let detail: serde_json::Value = serde_json::from_str(&entry.detail_json).unwrap();
        assert!(detail.get("commitment").is_none());
        assert_eq!(detail["announced"], true);

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_event_delete_removes_its_blobs_and_previews_and_keeps_the_other_event_files() {
        let directory = tempfile::tempdir().unwrap();
        let data = directory.path();
        let removed = "a".repeat(64);
        let kept = "b".repeat(64);
        for hash in [&removed, &kept] {
            let folder = data.join("files").join(&hash[..2]);
            fs::create_dir_all(&folder).unwrap();
            fs::write(folder.join(hash), b"blob").unwrap();
        }
        fs::create_dir_all(data.join("previews")).unwrap();
        fs::write(data.join("previews").join(format!("{removed}.wav")), b"wav").unwrap();
        fs::write(data.join("previews").join(format!("{kept}.wav")), b"wav").unwrap();

        let (files_removed, warning) = remove_event_files(data, std::slice::from_ref(&removed));

        assert_eq!(files_removed, 1);
        assert!(!warning);
        assert!(
            !data
                .join("files")
                .join(&removed[..2])
                .join(&removed)
                .exists()
        );
        assert!(
            !data
                .join("previews")
                .join(format!("{removed}.wav"))
                .exists()
        );
        assert!(data.join("files").join(&kept[..2]).join(&kept).exists());
        assert!(data.join("previews").join(format!("{kept}.wav")).exists());
    }

    fn stored_settings(db: &Db, event_id: &str) -> EventSettings {
        let event = EventRepo::get(db.conn(), event_id).unwrap().unwrap();
        serde_json::from_str(&event.settings_json).unwrap()
    }

    // D-118: the extensions policy and the auto-skip opt-in round-trip.
    #[test]
    fn the_extension_policy_and_auto_skip_round_trip() {
        let (db, directory) = test_db("extension-policy");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Policy".to_string(),
                rounds: Some(2),
                extension_policy: swap_engine::ExtensionPolicy::AutoFirstSixHours,
                auto_skip_grace_hours: Some(12),
                ..default_draft()
            },
        )
        .unwrap();
        let settings = stored_settings(&db, &created.id);
        assert_eq!(
            settings.extension_policy,
            swap_engine::ExtensionPolicy::AutoFirstSixHours
        );
        assert_eq!(settings.auto_skip_grace_hours, Some(12));
        let setup = setup_data(&db, "UTC").unwrap();
        assert_eq!(
            setup.draft.extension_policy,
            swap_engine::ExtensionPolicy::AutoFirstSixHours
        );
        assert_eq!(setup.draft.auto_skip_grace_hours, Some(12));
        let json = serde_json::to_value(&setup.draft).unwrap();
        assert_eq!(json["extensionPolicy"], "auto_first_six_hours");
        assert_eq!(json["autoSkipGraceHours"], 12);
        // A default event keeps every missed turn for the host.
        let (db2, directory2) = test_db("extension-default");
        let plain = create_host_event(
            &db2,
            EventDraftDto {
                name: "Plain".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        let settings = stored_settings(&db2, &plain.id);
        assert_eq!(
            settings.extension_policy,
            swap_engine::ExtensionPolicy::AskHost
        );
        assert_eq!(settings.auto_skip_grace_hours, None);
        fs::remove_dir_all(directory).unwrap();
        fs::remove_dir_all(directory2).unwrap();
    }

    // D-117: a new event starts with no pack and no requirement.
    #[test]
    fn a_new_event_has_no_pack_and_saves_the_final_round() {
        let (db, directory) = test_db("fixed-choices");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Fixed".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        // D-117: no upload yet, so the event has no pack.
        assert!(!created.has_pack);
        assert!(created.pack_id.is_none());

        // D-118: the final round length is a real setting. The create path
        // stores it.
        let (db2, directory2) = test_db("final-round");
        let longer = create_host_event(
            &db2,
            EventDraftDto {
                name: "Final".to_string(),
                rounds: Some(2),
                final_round_window_hours: Some(48),
                ..default_draft()
            },
        )
        .unwrap();
        assert_eq!(
            stored_settings(&db2, &longer.id).final_round_window_secs,
            Some(48 * 3600)
        );
        fs::remove_dir_all(directory2).unwrap();
        fs::remove_dir_all(directory).unwrap();
    }

    // R2 M6: a host who changes only the round window gets an equal final
    // round. The draft stores no final length until the host edits it.
    #[test]
    fn the_final_round_follows_the_round_window_by_default() {
        assert_eq!(default_draft().final_round_window_hours, None);
        let (db, directory) = test_db("final-follows");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Follows".to_string(),
                rounds: Some(2),
                round_window_hours: 72,
                ..default_draft()
            },
        )
        .unwrap();
        let stored = stored_settings(&db, &created.id);
        assert_eq!(stored.final_round_window_secs, None);
        assert_eq!(stored.final_round_secs(), 72 * 3600);
        let event = EventRepo::get(db.conn(), &created.id).unwrap().unwrap();
        assert_eq!(draft_from(&event, &stored).final_round_window_hours, None);
        // A stored value, also one equal to the round window, stays explicit.
        let explicit = EventSettings {
            final_round_window_secs: Some(72 * 3600),
            ..stored
        };
        assert_eq!(
            draft_from(&event, &explicit).final_round_window_hours,
            Some(72)
        );
        fs::remove_dir_all(directory).unwrap();
    }
}
