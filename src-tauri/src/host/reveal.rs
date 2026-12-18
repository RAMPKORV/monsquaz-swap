//! The reveal: publish blockers, the reveal package, titles, notes, and the exports.

use std::fs;

use serde::Serialize;
use swap_core::AssignmentStatus;
use swap_db::{AssignmentRepo, AuditRepo, Db, FileRepo, ParticipantRepo, PlanRepo, RoundRepo};
use swap_engine::{
    AlbumArtInfo, CreditEntry, EngineError, EventSettings, MAX_ALBUM_ART_BYTES, Mode, TrackCredits,
    add_track_comment, album_art, handover_sheet, redact_track_comment, remove_album_art,
    reveal_delivering, reveal_package, reveal_zip, set_track_title, unresolved_turns,
    upload_album_art,
};
use tauri::{AppHandle, Manager};

use super::{
    PublishBlockerDto, RevealDto, RevealEntryDto, RevealPackageDto, RevealShowCommentDto,
    RevealShowCreditDto, RevealShowStatsDto, RevealShowTrackDto, RevealShowVersionDto,
    RevealTrackDto, UnresolvedTurnDto, current_event, now_secs, open_db, open_db_read, open_store,
    read_settings, track_label, track_owners,
};

/// The handover sheet in host words. R3 #9: the host calls the mode
/// "Rounds" everywhere (D-119), never the stored "Classic".
pub(crate) fn host_handover(
    db: &swap_db::Db,
    event_id: &str,
    now: i64,
) -> Result<HostHandoverDto, String> {
    let mut sheet = handover_sheet(db, event_id, now).map_err(|error| error.to_string())?;
    if sheet.header.mode == "Classic" {
        sheet.header.mode = "Rounds".to_string();
    }
    // D-123: the engine marks a turn whose file arrived late.
    let late_ids =
        AssignmentRepo::late_ids(db.conn(), event_id).map_err(|error| error.to_string())?;
    let late_cells = AssignmentRepo::list_for_event(db.conn(), event_id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .filter(|assignment| late_ids.contains(&assignment.id))
        .map(|assignment| crate::handover_export::LateCell {
            round: assignment.round + 2,
            track_code: assignment.track_code,
        })
        .collect();
    Ok(HostHandoverDto { sheet, late_cells })
}

/// The engine's handover sheet plus the late cells (D-123).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostHandoverDto {
    #[serde(flatten)]
    pub(crate) sheet: swap_engine::HandoverSheet,
    pub(crate) late_cells: Vec<crate::handover_export::LateCell>,
}

#[tauri::command]
pub async fn host_handover_sheet(app: AppHandle) -> Result<HostHandoverDto, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        host_handover(&db, &event.id, now_secs())
    })
    .await
}

/// Save the sheet through the path that the save dialog returned.
#[tauri::command]
pub async fn host_export_handover(
    app: AppHandle,
    path: String,
    format: String,
) -> Result<(), String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let sheet = host_handover(&db, &event.id, now_secs())?;
        let text = match format.as_str() {
            "csv" => crate::handover_export::handover_csv(&sheet.sheet, &sheet.late_cells),
            "html" => {
                // The page promises the event zone. The app default is only
                // a fallback for an event that has none.
                let event_zone =
                    serde_json::from_str::<swap_engine::EventSettings>(&event.settings_json)
                        .ok()
                        .and_then(|settings| settings.host_timezone);
                let timezone = event_zone.unwrap_or_else(|| {
                    read_settings(&app)
                        .map(|settings| settings.timezone)
                        .unwrap_or_else(|_| "UTC".to_string())
                });
                crate::handover_export::handover_html(&sheet.sheet, &timezone, &sheet.late_cells)
            }
            other => return Err(format!("unknown handover format: {other}")),
        };
        fs::write(&path, text).map_err(|error| error.to_string())
    })
    .await
}

/// MSW-125/126: what each download button can do now, and why not.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportReadinessDto {
    reveal_zip: Option<String>,
    runbook: Option<String>,
    keepsakes: Option<String>,
}

/// Read the blocker for each album export. The UI disables the button and
/// repeats the sentence, so a disabled control always names its reason.
#[tauri::command]
pub async fn host_export_readiness(app: AppHandle) -> Result<ExportReadinessDto, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        export_readiness(&db)
    })
    .await
}

/// The keepsake blocker in host words. D-113: the label is the seed owner's
/// track, such as "Mira's track", never the internal track code.
fn missing_audio_reason(labels: &[String]) -> String {
    format!("The final audio is missing for {}.", labels.join(", "))
}

pub(super) fn export_readiness(db: &Db) -> Result<ExportReadinessDto, String> {
    let Some(event) = current_event(db)? else {
        let reason = Some("There is no event yet.".to_string());
        return Ok(ExportReadinessDto {
            reveal_zip: reason.clone(),
            runbook: reason.clone(),
            keepsakes: reason,
        });
    };
    let plan = PlanRepo::latest(db.conn(), &event.id).map_err(|error| error.to_string())?;
    // D-124: a queue event has no schedule. The runbook and its offline plan
    // work without one, so only rounds mode needs the plan first.
    let mode = serde_json::from_str::<EventSettings>(&event.settings_json)
        .map(|settings| settings.mode)
        .unwrap_or(Mode::Classic);
    if plan.is_none() && mode == Mode::Classic {
        let reason = Some("The schedule is not generated yet.".to_string());
        return Ok(ExportReadinessDto {
            reveal_zip: None,
            runbook: reason.clone(),
            keepsakes: reason,
        });
    }
    // A keepsake batch fails when a submitted track has no final audio. The
    // check mirrors the export: a track whose live files are all empty has no
    // final file. A fully quarantined track is a hole, not a missing file.
    let assignments =
        AssignmentRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let mut missing = std::collections::BTreeSet::new();
    for assignment in assignments
        .iter()
        .filter(|assignment| assignment.status == AssignmentStatus::Submitted)
    {
        if missing.contains(&assignment.track_code) {
            continue;
        }
        let live = FileRepo::list_live_for_track(db.conn(), &event.id, &assignment.track_code)
            .map_err(|error| error.to_string())?;
        let all = FileRepo::list_for_track(db.conn(), &event.id, &assignment.track_code)
            .map_err(|error| error.to_string())?;
        if live.is_empty() && all.is_empty() {
            missing.insert(assignment.track_code.clone());
        }
    }
    let keepsakes = if missing.is_empty() {
        None
    } else {
        // D-113: the host reads the seed owner's name, never the track code.
        let owners = track_owners(db, &event.id);
        Some(missing_audio_reason(
            &missing
                .into_iter()
                .map(|code| track_label(&owners, &code))
                .collect::<Vec<_>>(),
        ))
    };
    Ok(ExportReadinessDto {
        reveal_zip: None,
        runbook: None,
        keepsakes,
    })
}

/// Save the runbook ZIP: one Markdown page and one printable page.
#[tauri::command]
pub async fn host_export_runbook(app: AppHandle, path: String) -> Result<(), String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let now = now_secs();
        let zip =
            swap_engine::runbook_zip(&db, &event.id, now).map_err(|error| error.to_string())?;
        fs::write(&path, zip).map_err(|error| error.to_string())?;
        AuditRepo::insert(
            db.conn(),
            &event.id,
            now,
            "Host",
            "Runbook exported",
            Some(&event.name),
            "{}",
        )
        .map_err(|_| ACTION_NOT_RECORDED.to_string())?;
        Ok(())
    })
    .await
}

/// One person's folder in the keepsake ZIP. The host uses the name to choose
/// the recipient. The ZIP itself holds no name before the reveal.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KeepsakeFolderDto {
    pub(super) folder: String,
    pub(super) user_id: String,
    pub(super) display_name: String,
    pub(super) tracks: Vec<String>,
}

/// Save the keepsake ZIP and return the host-only folder map.
#[tauri::command]
pub async fn host_export_keepsakes(
    app: AppHandle,
    path: String,
) -> Result<Vec<KeepsakeFolderDto>, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let store = open_store(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let now = now_secs();
        let batch = swap_engine::keepsakes(&db, &store, &event.id, now)
            .map_err(|error| error.to_string())?;
        fs::write(&path, batch.zip).map_err(|error| error.to_string())?;
        AuditRepo::insert(
            db.conn(),
            &event.id,
            now,
            "Host",
            "Keepsakes exported",
            Some(&event.name),
            &serde_json::json!({ "folders": batch.folders.len() }).to_string(),
        )
        .map_err(|_| ACTION_NOT_RECORDED.to_string())?;
        Ok(batch
            .folders
            .into_iter()
            .map(|folder| KeepsakeFolderDto {
                folder: folder.folder,
                user_id: folder.user_id,
                display_name: folder.display_name,
                tracks: folder.tracks,
            })
            .collect())
    })
    .await
}

#[tauri::command]
pub async fn host_export_reveal_zip(app: AppHandle, path: String) -> Result<String, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let store = open_store(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let bytes = reveal_zip(&db, &store, &event.id).map_err(|error| error.to_string())?;
        fs::write(&path, bytes).map_err(|error| error.to_string())?;
        Ok(path)
    })
    .await
}

#[tauri::command]
pub async fn host_reveal(app: AppHandle, album_url: Option<String>) -> Result<RevealDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let store = open_store(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let settings = read_settings(&app).unwrap_or_default();
        let mode = serde_json::from_str::<EventSettings>(&event.settings_json)
            .map(|settings| settings.mode)
            .unwrap_or(Mode::Classic);
        let channel = settings.reveal_channel_id.trim();
        if channel.is_empty() {
            return Err("Map the reveal channel before you reveal the event.".to_string());
        }
        let now = now_secs();
        // D-106: the reveal attaches the album when it fits the upload limit
        // that the transport adapter reports; otherwise it posts the host's
        // link, and no link refuses the publish with the reason.
        match reveal_delivering(
            &db,
            &store,
            &event.id,
            channel,
            swap_discord::UPLOAD_LIMIT_BYTES,
            album_url.as_deref(),
            now,
        ) {
            Ok(outcome) => {
                #[cfg(feature = "live")]
                app.state::<crate::live_runtime::LiveRuntime>().wake();
                Ok(RevealDto {
                    published: true,
                    blocked: Vec::new(),
                    tracks: outcome.tracks.into_iter().map(reveal_track_dto).collect(),
                })
            }
            Err(
                EngineError::PendingAssignments { .. }
                | EngineError::PlanNotFinished { .. }
                | EngineError::TurnUnresolved { .. }
                | EngineError::QueueNotDone { .. },
            ) => {
                let titles: std::collections::HashMap<String, String> =
                    reveal_package(&db, &event.id)
                        .map(|package| {
                            package
                                .album
                                .into_iter()
                                .filter_map(|track| {
                                    track.title.map(|title| (track.track_code, title))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                let blockers = publish_blockers(&db, &event.id, &titles, &mode)?;
                Ok(RevealDto {
                    published: false,
                    blocked: blockers,
                    tracks: Vec::new(),
                })
            }
            Err(error) => Err(action_error(error)),
        }
    })
    .await
}

/// The host text when a host action cannot write its change and audit entry.
/// The transaction rolled back, so nothing changed (MSW-147).
pub(crate) const ACTION_NOT_RECORDED: &str =
    "Nothing changed. The app could not record the action. Try again.";

/// A database failure in a host action means the action rolled back. Other
/// engine errors keep their own text.
pub(crate) fn action_error(error: EngineError) -> String {
    match error {
        EngineError::Db(_) => ACTION_NOT_RECORDED.to_string(),
        other => other.to_string(),
    }
}

/// "1 seed is in", "6 seeds are in".
/// R1 #6: one count with its total, then what the rest can do. "6 of 12
/// people sent their first track. The other 6 can still send one until you
/// close Round 1." The queue says "close joining" (D-122).
pub(super) fn first_tracks_line(seeded: usize, missing: usize, mode: swap_engine::Mode) -> String {
    let total = seeded + missing;
    let other = if missing == 1 {
        "The other person can".to_string()
    } else {
        format!("The other {missing} can")
    };
    format!(
        "{seeded} of {total} {} sent their first track. {other} still send one until you {}.",
        if total == 1 { "person" } else { "people" },
        super::mission::close_verb(mode)
    )
}

/// True when no person can take this unresolved turn, so a pass is the only
/// resolution (MSW-253).
pub(super) fn turn_is_stranded(
    db: &Db,
    event_id: &str,
    turn: &swap_engine::UnresolvedTurn,
) -> bool {
    // A held turn is never stranded: the person can still send the file, and
    // only the host ends it.
    !turn.held
        && swap_engine::fill_in_candidates(db, event_id, &turn.track_code, turn.round, now_secs())
            .map(|candidates| candidates.is_empty())
            .unwrap_or(false)
        && swap_engine::fill_in_passable(db, event_id, &turn.track_code, turn.round)
            .unwrap_or(false)
}

/// The turns of one exchange round with no resolution yet, and whether no
/// person can take each one. The queue asks only for these turns (MSW-253).
pub(super) fn unresolved_dtos(
    db: &Db,
    event_id: &str,
    round_index: u32,
) -> Result<Vec<UnresolvedTurnDto>, String> {
    let mut turns = Vec::new();
    for turn in unresolved_turns(db, event_id, round_index).map_err(|error| error.to_string())? {
        let pass_only = turn_is_stranded(db, event_id, &turn);
        turns.push(UnresolvedTurnDto {
            track_code: turn.track_code,
            round_no: turn.round,
            pass_only,
        });
    }
    Ok(turns)
}

/// A pending assignment that blocks the reveal. Assignment rounds are
/// zero-based exchange indexes, so Round = index + 2. The host can see
/// titles, so a titled track reads "Title (Mira's track)" (D-113). A queue
/// event names a track's step, not a round (R2 S1).
/// One blocker line, naming the exact turn and what resolves it.
fn blocker_message(
    mode: &Mode,
    round: u32,
    track: &str,
    title: Option<&str>,
    name: &str,
    expired: bool,
) -> String {
    let cycle = match mode {
        Mode::Classic => format!("Round {round}"),
        Mode::Queue => format!("Step {}", round.saturating_sub(1)),
    };
    let subject = match title {
        Some(title) => format!("{title} ({track})"),
        None => track.to_string(),
    };
    if expired {
        format!("{cycle}, {subject}: the offer expired.")
    } else {
        format!("{cycle}, {subject}: no final file from {name}.")
    }
}

/// Planned rounds from `first` to `last` that have not opened.
fn unopened_label(first: u32, last: u32) -> String {
    if first == last {
        format!("Round {first} has not opened yet.")
    } else {
        format!("Rounds {first} to {last} have not opened yet.")
    }
}

/// The same checks the engine runs before a reveal, as host copy. Each blocker
/// names the exact turn and carries its round and track, so the reveal can
/// link to the one control that resolves it (MSW-213).
pub(super) fn publish_blockers(
    db: &Db,
    event_id: &str,
    titles: &std::collections::HashMap<String, String>,
    mode: &Mode,
) -> Result<Vec<PublishBlockerDto>, String> {
    // D-124/D-126: a queue reveal waits until every track is finished or the
    // host stopped the queue. After a stop the engine names only the turns
    // that are still open, so the page is blocked exactly while they exist.
    if *mode == Mode::Queue {
        let tracks = swap_engine::queue_tracks_out_detail(db, event_id, now_secs())
            .map_err(|error| error.to_string())?;
        return Ok(tracks
            .into_iter()
            .map(|track| PublishBlockerDto {
                message: format!("{} still needs a turn.", track.label),
                track_code: Some(track.code),
                // R1 is the seed round, as on every host turn card.
                round_no: track.round.map(|round| round + 2),
            })
            .collect());
    }
    let Some(plan) = PlanRepo::latest(db.conn(), event_id).map_err(|error| error.to_string())?
    else {
        return Ok(Vec::new());
    };
    let participants =
        ParticipantRepo::list_for_event(db.conn(), event_id).map_err(|error| error.to_string())?;
    let owners = track_owners(db, event_id);
    let mut blockers = Vec::new();
    for round in 0..plan.rounds {
        for turn in unresolved_turns(db, event_id, round).map_err(|error| error.to_string())? {
            // A turn that no person can take no longer blocks the reveal: the
            // reveal passes it unchanged (MSW-253).
            if turn_is_stranded(db, event_id, &turn) {
                continue;
            }
            let name = participants
                .iter()
                .find(|person| person.user_id == turn.participant_id)
                .map(|person| person.display_name.clone())
                .unwrap_or_else(|| "the person editing it".to_string());
            let title = titles.get(&turn.track_code).map(String::as_str);
            blockers.push(PublishBlockerDto {
                message: blocker_message(
                    mode,
                    turn.round,
                    &track_label(&owners, &turn.track_code),
                    title,
                    &name,
                    turn.reason == "the offer expired",
                ),
                track_code: Some(turn.track_code.clone()),
                round_no: Some(turn.round),
            });
        }
    }
    let assignments =
        AssignmentRepo::list_for_event(db.conn(), event_id).map_err(|error| error.to_string())?;
    let mut first_unopened = None;
    for round in 0..plan.rounds {
        let opened = RoundRepo::get(db.conn(), event_id, round + 2)
            .map_err(|error| error.to_string())?
            .is_some_and(|row| row.opened_at.is_some());
        if !opened
            && !assignments
                .iter()
                .any(|assignment| assignment.round == round)
        {
            first_unopened = Some(round + 2);
            break;
        }
    }
    if let Some(first) = first_unopened {
        blockers.push(PublishBlockerDto {
            message: format!(
                "{} Open Round {first} to continue.",
                unopened_label(first, plan.rounds + 1)
            ),
            track_code: None,
            round_no: Some(first),
        });
    }
    Ok(blockers)
}

pub(super) fn reveal_track_dto(track: TrackCredits) -> RevealTrackDto {
    RevealTrackDto {
        track_code: track.track_code,
        seed_owner_name: track.seed_owner_name,
        seed_owner: track.seed_owner,
        entries: track
            .entries
            .into_iter()
            .map(|entry: CreditEntry| RevealEntryDto {
                round: entry.round,
                display_name: entry.display_name,
                status: format!("{:?}", entry.status),
                fill_in: entry.fill_in,
            })
            .collect(),
    }
}

/// Build the reveal package and register each version for the preview
/// protocol. The caller loads the preview secret before this function checks
/// the current event, so a call on an install without an event creates the
/// secret file.
pub(super) fn reveal_package_dto(
    secret: &[u8; 32],
    db: &Db,
    store: &swap_files::BlobStore,
) -> Result<RevealPackageDto, String> {
    let Some(event) = current_event(db)? else {
        return Ok(RevealPackageDto {
            event_name: String::new(),
            event_state: "Draft".to_string(),
            published: false,
            publish_blockers: Vec::new(),
            album: Vec::new(),
            people: Vec::new(),
            posts: Vec::new(),
            album_bytes: None,
            upload_limit: swap_discord::UPLOAD_LIMIT_BYTES,
        });
    };
    let package = reveal_package(db, &event.id).map_err(|error| error.to_string())?;
    let titles: std::collections::HashMap<String, String> = package
        .album
        .iter()
        .filter_map(|track| {
            track
                .title
                .clone()
                .map(|title| (track.track_code.clone(), title))
        })
        .collect();
    let mode = serde_json::from_str::<EventSettings>(&event.settings_json)
        .map(|settings| settings.mode)
        .unwrap_or(Mode::Classic);
    let publish_blockers = if package.published {
        Vec::new()
    } else {
        publish_blockers(db, &event.id, &titles, &mode)?
    };
    // D-106: the dialog needs the album size to know whether the reveal can
    // attach it. Building the ZIP here is the only exact measure; the reveal
    // builds it again at publish.
    // shortcut: the preview builds the whole ZIP to measure it, cache the size when a large event makes the reveal tab slow.
    let assignments =
        AssignmentRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let late_turns =
        AssignmentRepo::late_ids(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let album_bytes = reveal_zip(db, store, &event.id)
        .ok()
        .map(|zip| zip.len() as u64);
    // D-127: Hide names masks a blocker that names a holder who never seeded
    // and never submitted, so the mask set carries every participant.
    let people = ParticipantRepo::list_for_event(db.conn(), &event.id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(|participant| participant.display_name)
        .collect();
    Ok(RevealPackageDto {
        event_name: package.event_name,
        event_state: format!("{:?}", package.event_state),
        published: package.published,
        publish_blockers,
        people,
        album: package
            .album
            .into_iter()
            .map(|track| RevealShowTrackDto {
                position: track.position,
                track_code: track.track_code.clone(),
                title: track.title,
                seed_owner_id: track.seed_owner_id,
                seed_owner_name: track.seed_owner_name,
                credits: track
                    .credits
                    .into_iter()
                    .map(|entry| RevealShowCreditDto {
                        round: entry.round,
                        participant_id: entry.participant_id,
                        display_name: entry.display_name,
                        status: format!("{:?}", entry.status),
                        fill_in: entry.fill_in,
                    })
                    .collect(),
                comments: track
                    .comments
                    .into_iter()
                    .map(|comment| RevealShowCommentDto {
                        id: comment.id,
                        participant_id: comment.participant_id,
                        author_name: comment.author_name,
                        kind: comment.kind,
                        body: comment.body,
                        created_at: comment.created_at,
                    })
                    .collect(),
                versions: track
                    .versions
                    .into_iter()
                    .map(|version| RevealShowVersionDto {
                        late: version.round.is_some_and(|round| {
                            assignments.iter().any(|assignment| {
                                assignment.track_code == track.track_code
                                    && assignment.participant_id == version.holder_id
                                    && assignment.round == round
                                    && assignment.status == swap_core::AssignmentStatus::Submitted
                                    && late_turns.contains(&assignment.id)
                            })
                        }),
                        version: version.version,
                        holder_id: version.holder_id,
                        holder_name: version.holder_name,
                        role: match version.role {
                            swap_engine::RevealVersionRole::Seed => "seed".to_string(),
                            swap_engine::RevealVersionRole::Edit => "edit".to_string(),
                        },
                        round: version.round,
                        file_id: crate::preview::register(&version.file_id, secret),
                        extension: version.extension,
                        created_at: version.created_at,
                        playable: version.playable,
                        final_version: version.final_version,
                        extra_material: version.extra_material,
                        summary: version.summary,
                    })
                    .collect(),
                stats: RevealShowStatsDto {
                    edits: track.stats.edits,
                    fill_ins: track.stats.fill_ins,
                    skips: track.stats.skips,
                    contributors: track.stats.contributors,
                },
            })
            .collect(),
        posts: package.posts,
        album_bytes,
        upload_limit: swap_discord::UPLOAD_LIMIT_BYTES,
    })
}

#[tauri::command]
pub async fn host_reveal_package(app: AppHandle) -> Result<RevealPackageDto, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let store = open_store(&app)?;
        let secret = crate::preview::secret(&app)?;
        reveal_package_dto(&secret, &db, &store)
    })
    .await
}

#[tauri::command]
pub async fn host_set_track_title(
    app: AppHandle,
    track_code: String,
    title: String,
) -> Result<RevealPackageDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        set_track_title(&db, &event.id, &track_code, &title, "host", now_secs())
            .map_err(|error| error.to_string())?;
        let store = open_store(&app)?;
        let secret = crate::preview::secret(&app)?;
        reveal_package_dto(&secret, &db, &store)
    })
    .await
}

#[tauri::command]
pub async fn host_add_track_comment(
    app: AppHandle,
    track_code: String,
    participant_id: String,
    kind: String,
    body: String,
) -> Result<RevealPackageDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        add_track_comment(
            &db,
            &event.id,
            &track_code,
            &participant_id,
            &kind,
            &body,
            now_secs(),
        )
        .map_err(|error| error.to_string())?;
        let store = open_store(&app)?;
        let secret = crate::preview::secret(&app)?;
        reveal_package_dto(&secret, &db, &store)
    })
    .await
}

#[tauri::command]
pub async fn host_redact_track_comment(
    app: AppHandle,
    comment_id: String,
) -> Result<RevealPackageDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        redact_track_comment(&db, &comment_id, now_secs()).map_err(|error| error.to_string())?;
        let store = open_store(&app)?;
        let secret = crate::preview::secret(&app)?;
        reveal_package_dto(&secret, &db, &store)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::tests::{running_event, seed_person, seed_track, test_db};
    use crate::host::{
        EventDraftDto, SettingsDto, create_host_event, default_draft, mission_control, now_secs,
    };
    use std::fs;
    use swap_core::AssignmentStatus;
    use swap_db::AssignmentRepo;
    use swap_engine::{Mode, generate_schedule, lock_roster, open_round, pass_fill_in_unchanged};

    // scenario: A queue reveal is blocked while the queue still has turns
    #[test]
    fn a_queue_reveal_names_the_tracks_that_are_still_out() {
        let (db, directory) = test_db("queue-publish-blockers");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Queue blockers".to_string(),
                mode: "Queue".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        let event_id = created.id.clone();
        for (id, name) in [("u-ana", "Ana"), ("u-bo", "Bo")] {
            seed_person(&db, &event_id, id, name);
        }
        for (code, owner) in [("SAA", "u-ana"), ("SBB", "u-bo")] {
            seed_track(&db, &event_id, code, owner);
        }
        crate::host::setup::lock_host_roster(&db).unwrap();
        crate::host::setup::start_host_event_with_channel(&db, None, false).unwrap();
        let blockers = publish_blockers(
            &db,
            &event_id,
            &std::collections::HashMap::new(),
            &Mode::Queue,
        )
        .unwrap();
        assert!(!blockers.is_empty(), "the queue still holds an offer");
        for blocker in &blockers {
            assert!(blocker.message.contains("'s track"), "{}", blocker.message);
            assert!(blocker.message.ends_with('.'));
            assert!(
                blocker.track_code.is_some(),
                "the album marks the track it waits on: {blocker:?}"
            );
        }
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // D-126: a stopped queue with open turns keeps the reveal blocked and
    // names the turns. A stopped queue with no open turn publishes at once.
    // scenario: A stopped queue with open turns names them before the reveal
    #[test]
    fn a_stopped_queue_with_open_turns_keeps_the_reveal_blocked() {
        let (db, directory) = test_db("queue-stopped-open-turns");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Stopped queue".to_string(),
                mode: "Queue".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        let event_id = created.id.clone();
        for (id, name) in [("u-ana", "Ana"), ("u-bo", "Bo")] {
            seed_person(&db, &event_id, id, name);
        }
        for (code, owner) in [("SAA", "u-ana"), ("SBB", "u-bo")] {
            seed_track(&db, &event_id, code, owner);
        }
        crate::host::setup::lock_host_roster(&db).unwrap();
        crate::host::setup::start_host_event_with_channel(&db, None, false).unwrap();
        let stopped = crate::host::setup::stop_host_queue(&db).unwrap();
        assert!(stopped.open_turns > 0, "the stop leaves the offers open");

        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        let overview = mission.queue_overview.expect("a queue overview");
        assert!(overview.stopped, "the page knows the queue stopped");
        assert_eq!(overview.open_turns, stopped.open_turns);
        assert!(!overview.done, "open turns keep the queue open");

        let blockers = publish_blockers(
            &db,
            &event_id,
            &std::collections::HashMap::new(),
            &Mode::Queue,
        )
        .unwrap();
        assert_eq!(blockers.len(), stopped.open_turns);
        for blocker in &blockers {
            assert!(blocker.message.contains("'s track"), "{}", blocker.message);
            assert!(blocker.message.ends_with("still needs a turn."));
            assert!(
                blocker.track_code.is_some(),
                "a stopped queue names its track: {blocker:?}"
            );
            assert!(blocker.round_no.is_some(), "and its turn: {blocker:?}");
        }

        // No open turn is left, so the stopped queue is done and the reveal
        // gate names nothing.
        let now = now_secs();
        for assignment in AssignmentRepo::list_active(db.conn(), &event_id).unwrap() {
            AssignmentRepo::update_status(
                db.conn(),
                &assignment.id,
                AssignmentStatus::Submitted,
                now,
            )
            .unwrap();
        }
        let blockers = publish_blockers(
            &db,
            &event_id,
            &std::collections::HashMap::new(),
            &Mode::Queue,
        )
        .unwrap();
        assert!(blockers.is_empty(), "no open turn blocks: {blockers:?}");
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        assert!(mission.queue_overview.unwrap().done);

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // D-113: an export blocker names the seed owner, never the track code.
    // scenario: The album export names the seed owner, not the track code
    #[test]
    fn a_missing_final_file_names_the_owner_not_the_code() {
        let (db, directory, event_id) = running_event("keepsake-label", "Strict");
        let now = now_secs();
        swap_engine::start_event(&db, &event_id, now).unwrap();
        open_round(&db, &event_id, 0, now + 1).unwrap();
        let assignment = AssignmentRepo::list_active(db.conn(), &event_id)
            .unwrap()
            .into_iter()
            .next()
            .expect("the round opens with an offer");
        AssignmentRepo::update_status(
            db.conn(),
            &assignment.id,
            AssignmentStatus::Submitted,
            now + 2,
        )
        .unwrap();
        let owners = track_owners(&db, &event_id);
        let expected = format!(
            "The final audio is missing for {}.",
            track_label(&owners, &assignment.track_code)
        );
        let readiness = export_readiness(&db).unwrap();
        assert_eq!(readiness.keepsakes.as_deref(), Some(expected.as_str()));
        assert!(
            !readiness
                .keepsakes
                .as_deref()
                .unwrap()
                .contains(&assignment.track_code),
            "the host copy hides the track code"
        );

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: The queue host downloads the runbook without a schedule
    #[test]
    fn a_queue_event_can_download_the_runbook_without_a_plan() {
        let (db, directory) = test_db("queue-runbook-no-plan");
        create_host_event(
            &db,
            EventDraftDto {
                name: "Queue runbook".to_string(),
                mode: "Queue".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        let readiness = export_readiness(&db).unwrap();
        // D-124: queue mode has no schedule, and the runbook does not need one.
        assert_eq!(readiness.runbook, None);
        assert_eq!(readiness.reveal_zip, None);
        assert_eq!(readiness.keepsakes, None);
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_rounds_event_still_names_the_missing_schedule_for_the_runbook() {
        let (db, directory) = test_db("rounds-runbook-needs-plan");
        create_host_event(
            &db,
            EventDraftDto {
                name: "Rounds runbook".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        let readiness = export_readiness(&db).unwrap();
        assert_eq!(
            readiness.runbook.as_deref(),
            Some("The schedule is not generated yet.")
        );
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_reveal_blocker_is_one_line_with_the_exact_turn() {
        assert_eq!(
            blocker_message(
                &Mode::Classic,
                12,
                "Mira's track",
                Some("Midnight Draft"),
                "Ana",
                false
            ),
            "Round 12, Midnight Draft (Mira's track): no final file from Ana."
        );
        assert_eq!(
            blocker_message(&Mode::Classic, 2, "Mira's track", None, "Ana", true),
            "Round 2, Mira's track: the offer expired."
        );
        assert_eq!(
            blocker_message(&Mode::Queue, 2, "Mira's track", None, "Ana", true),
            "Step 1, Mira's track: the offer expired."
        );
        assert_eq!(unopened_label(4, 12), "Rounds 4 to 12 have not opened yet.");
        assert_eq!(unopened_label(12, 12), "Round 12 has not opened yet.");
    }

    // MSW-213: an expired turn keeps the round open, and the reveal names
    // that exact turn until the host passes it.
    #[test]
    fn an_expired_turn_keeps_the_round_open_and_the_reveal_names_it() {
        let (db, directory) = test_db("unresolved-round");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Finishable".to_string(),
                rounds: Some(1),
                ..default_draft()
            },
        )
        .unwrap();
        let event_id = created.id;
        for (id, name) in [("u-ana", "Ana"), ("u-bo", "Bo"), ("u-cy", "Cy")] {
            seed_person(&db, &event_id, id, name);
        }
        for (code, owner) in [("SAA", "u-ana"), ("SBB", "u-bo"), ("SCC", "u-cy")] {
            seed_track(&db, &event_id, code, owner);
        }
        let now = now_secs();
        lock_roster(&db, &event_id, now).unwrap();
        generate_schedule(&db, &event_id, now + 1).unwrap();
        swap_engine::start_event(&db, &event_id, now + 2).unwrap();
        let opened = open_round(&db, &event_id, 0, now + 3).unwrap();
        assert_eq!(opened.offers, 3);

        let assignment = AssignmentRepo::list_active(db.conn(), &event_id)
            .unwrap()
            .into_iter()
            .next()
            .expect("the round opens with offers");
        let due = assignment
            .claim_deadline_at
            .or(assignment.due_at)
            .unwrap_or(now + 3);
        swap_engine::expire_offer(&db, &event_id, &assignment.id, due).unwrap();

        // The round does not report complete, and no next action offers the
        // next round while the turn is unresolved.
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        let summary = mission.event.as_ref().unwrap();
        assert_eq!(summary.phase, "exchange-round");
        assert_eq!(summary.round, 2);
        assert!(mission.next_action.is_none());
        assert_eq!(mission.rounds[1].state, "current");

        // The reveal names the live turn and carries the link target. The
        // expired turn is stranded, so it no longer blocks (MSW-253).
        let blockers = publish_blockers(
            &db,
            &event_id,
            &std::collections::HashMap::new(),
            &Mode::Classic,
        )
        .unwrap();
        let live = AssignmentRepo::list_active(db.conn(), &event_id).unwrap();
        let live_turn = live.first().expect("one offer is still live");
        let turn = blockers
            .iter()
            .find(|blocker| blocker.track_code.as_deref() == Some(live_turn.track_code.as_str()))
            .expect("the reveal names the blocking turn");
        assert_eq!(turn.round_no, Some(2));
        assert!(turn.message.contains("no final file"), "{}", turn.message);
        assert!(
            blockers.iter().all(
                |blocker| blocker.track_code.as_deref() != Some(assignment.track_code.as_str())
            ),
            "a stranded turn does not block the reveal"
        );
        // One line per blocker: the fix is the queue action, not a sentence.
        assert!(turn.message.ends_with('.'));

        // The host expires each offer. Nobody can take an empty track, so
        // every turn is stranded and the reveal is the next step, without a
        // separate pass first (MSW-253).
        for active in AssignmentRepo::list_active(db.conn(), &event_id).unwrap() {
            let deadline = active.claim_deadline_at.or(active.due_at).unwrap_or(due);
            swap_engine::expire_offer(&db, &event_id, &active.id, deadline).unwrap();
        }
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        let summary = mission.event.as_ref().unwrap();
        assert_eq!(summary.phase, "rounds-complete");
        assert!(matches!(
            mission
                .next_action
                .as_ref()
                .map(|action| action.action_label.as_str()),
            Some("Reveal event") | Some("Map the reveal channel")
        ));
        assert_eq!(mission.unresolved.len(), 3);
        assert!(mission.unresolved.iter().all(|turn| turn.pass_only));
        // The reveal names none of them: the reveal passes them unchanged.
        let blockers = publish_blockers(
            &db,
            &event_id,
            &std::collections::HashMap::new(),
            &Mode::Classic,
        )
        .unwrap();
        assert!(
            blockers.is_empty(),
            "a stranded turn does not block the reveal: {blockers:?}"
        );

        // The host passes each track from the card. Every turn is resolved,
        // and the reveal names none of them.
        for turn in swap_engine::unresolved_turns(&db, &event_id, 0).unwrap() {
            pass_fill_in_unchanged(&db, &event_id, &turn.track_code, turn.round, due + 1).unwrap();
        }
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        let summary = mission.event.as_ref().unwrap();
        assert_eq!(summary.phase, "rounds-complete");
        assert!(mission.unresolved.is_empty());
        // The passed slots stay off the mission queue after the pass.
        assert_eq!(mission.passed_turns.len(), 3);
        assert!(
            mission.passed_turns.iter().all(|turn| turn.round == 2),
            "every pass belongs to the open round"
        );
        let blockers = publish_blockers(
            &db,
            &event_id,
            &std::collections::HashMap::new(),
            &Mode::Classic,
        )
        .unwrap();
        assert!(
            blockers.iter().all(
                |blocker| blocker.track_code.as_deref() != Some(assignment.track_code.as_str())
            )
        );

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // A turn that a person still holds always blocks the reveal, even when
    // nobody else could take it: only the host ends a held turn.
    #[test]
    fn a_held_overdue_turn_blocks_the_reveal() {
        let (db, directory, event_id) = running_event("held-blocks", "Strict");
        let now = now_secs();
        swap_engine::start_event(&db, &event_id, now).unwrap();
        open_round(&db, &event_id, 0, now + 1).unwrap();
        let active = AssignmentRepo::list_active(db.conn(), &event_id).unwrap();
        for turn in &active {
            AssignmentRepo::update_status(db.conn(), &turn.id, AssignmentStatus::Overdue, now + 2)
                .unwrap();
        }
        let unresolved = swap_engine::unresolved_turns(&db, &event_id, 0).unwrap();
        assert!(!unresolved.is_empty());
        assert!(unresolved.iter().all(|turn| turn.held));
        let blockers = publish_blockers(
            &db,
            &event_id,
            &std::collections::HashMap::new(),
            &Mode::Classic,
        )
        .unwrap();
        for turn in &active {
            assert!(
                blockers
                    .iter()
                    .any(|blocker| blocker.track_code.as_deref() == Some(turn.track_code.as_str())),
                "a held turn blocks the reveal: {blockers:?}"
            );
        }
        fs::remove_dir_all(directory).unwrap();
    }
}

#[tauri::command]
pub async fn host_album_art(app: AppHandle) -> Result<Option<AlbumArtInfo>, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        album_art(&db, &event.id).map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn host_upload_album_art(app: AppHandle, path: String) -> Result<AlbumArtInfo, String> {
    crate::off_main_thread(move || {
        let metadata = fs::metadata(&path).map_err(|error| error.to_string())?;
        if metadata.len() > MAX_ALBUM_ART_BYTES {
            return Err(format!(
                "The album art is {}; the limit is {:.1} MB. Choose a smaller image.",
                if (metadata.len() * 10) / (1024 * 1024)
                    == (MAX_ALBUM_ART_BYTES * 10) / (1024 * 1024)
                {
                    format!(
                        "a little more than {:.1} MB",
                        MAX_ALBUM_ART_BYTES as f64 / (1024.0 * 1024.0)
                    )
                } else {
                    format!("{:.1} MB", metadata.len() as f64 / (1024.0 * 1024.0))
                },
                MAX_ALBUM_ART_BYTES as f64 / (1024.0 * 1024.0)
            ));
        }
        let bytes = fs::read(&path).map_err(|error| error.to_string())?;
        let filename = std::path::Path::new(&path)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("album-art");
        let db = open_db(&app)?;
        let store = open_store(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        upload_album_art(&db, &store, &event.id, filename, &bytes, now_secs())
            .map_err(|error| error.to_string())
    })
    .await
}

#[tauri::command]
pub async fn host_remove_album_art(app: AppHandle) -> Result<bool, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        remove_album_art(&db, &event.id, now_secs()).map_err(|error| error.to_string())
    })
    .await
}
