//! Proxy actions: the host claims, extends, skips, seeds, or submits for a participant.

use std::fs;
use std::path::Path;

use swap_core::{AssignmentStatus, Membership};
use swap_db::{AssignmentRepo, AuditRepo, Db, DeadlineRepo, EventRepo, ParticipantRepo};
use swap_engine::{EngineError, EventSettings, claim, request_extension, skip_for_participant};
use tauri::{AppHandle, Manager};

use super::{
    ParticipantTurnDto, PeopleDataDto, assignment_state_label, current_event, now_secs, open_db,
    open_store, people_data, your_track,
};

/// The host claims an open offer for a person who cannot use Discord.
#[tauri::command]
pub async fn host_claim_for_participant(
    app: AppHandle,
    user_id: String,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let store = open_store(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        claim_for_participant(&db, &store, &event.id, &user_id, now_secs())?;
        #[cfg(feature = "live")]
        {
            let live = app.state::<crate::live_runtime::LiveRuntime>();
            live.refresh_cards(&event.id, std::slice::from_ref(&user_id));
            live.wake();
        }
        people_data(&db)
    })
    .await
}

fn claim_for_participant(
    db: &Db,
    store: &swap_files::BlobStore,
    event_id: &str,
    user_id: &str,
    now: i64,
) -> Result<(), String> {
    let assignment = AssignmentRepo::list_active(db.conn(), event_id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .find(|turn| turn.participant_id == user_id && turn.status == AssignmentStatus::Offered)
        .ok_or_else(|| "That person has no open offer to claim.".to_string())?;
    let outcome = claim(db, store, event_id, &assignment.id, user_id, now)
        .map_err(|error| error.to_string())?;
    let due = outcome.due_at;
    let name = ParticipantRepo::get(db.conn(), event_id, user_id)
        .map_err(|error| error.to_string())?
        .map(|person| person.display_name)
        .unwrap_or_else(|| "A participant".to_string());
    AuditRepo::insert(
        db.conn(),
        event_id,
        now,
        "Host",
        "Offer claimed for participant",
        Some(&name),
        &serde_json::json!({
            "participantId": user_id,
            "assignmentId": assignment.id,
            "trackCode": assignment.track_code,
            "onBehalf": true,
        })
        .to_string(),
    )
    .map_err(|error| error.to_string())?;
    swap_engine::delivery::proxy_dm(
        db.conn(),
        event_id,
        user_id,
        &format!(
            "The host claimed {} for you. The file and the track card arrive here.",
            your_track(db, event_id, assignment.round)
        ),
        now,
    )
    .map_err(|error| error.to_string())?;
    // The first card is a durable outbox row. A bot that is offline sends it
    // when it starts; later edits reuse the message id it records.
    {
        let event = EventRepo::get(db.conn(), event_id)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "there is no event".to_string())?;
        let paused = ParticipantRepo::get(db.conn(), event_id, user_id)
            .map_err(|error| error.to_string())?
            .is_some_and(|person| person.readiness == swap_core::Readiness::Paused);
        let can_extend = DeadlineRepo::get(db.conn(), &assignment.id)
            .map_err(|error| error.to_string())?
            .map(|deadline| deadline.extension_count < swap_engine::engine::MAX_EXTENSIONS)
            .unwrap_or(true);
        // D-113: no code in a participant message; the engine names the turn.
        let content = format!("{}: Due <t:{due}:f>", event.name);
        let queue = serde_json::from_str::<swap_engine::EventSettings>(&event.settings_json)
            .map(|settings| settings.mode == swap_engine::Mode::Queue)
            .unwrap_or(false);
        let buttons = swap_engine::preferences::track_card_buttons(
            event_id,
            &assignment.id,
            &assignment.track_code,
            due,
            paused,
            can_extend,
            queue,
        );
        swap_engine::delivery::proxy_track_card(
            db.conn(),
            event_id,
            user_id,
            &content,
            buttons,
            now,
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// The host asks for an extension for a person. The normal rule applies: the
/// first 6 hours on a claimed turn apply at once; later asks wait for a host
/// decision card.
#[tauri::command]
pub async fn host_extend_for_participant(
    app: AppHandle,
    user_id: String,
    hours: i64,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let assignment = AssignmentRepo::latest_for_participant(db.conn(), &event.id, &user_id)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "That person has no open turn.".to_string())?;
        let now = now_secs();
        let outcome = request_extension(&db, &event.id, &user_id, hours, now, false)
            .map_err(|error| error.to_string())?;
        let name = ParticipantRepo::get(db.conn(), &event.id, &user_id)
            .map_err(|error| error.to_string())?
            .map(|person| person.display_name)
            .unwrap_or_else(|| "A participant".to_string());
        AuditRepo::insert(
            db.conn(),
            &event.id,
            now,
            "Host",
            "Extension asked for participant",
            Some(&name),
            &serde_json::json!({
                "participantId": user_id,
                "trackCode": assignment.track_code,
                "hours": hours,
                "status": format!("{:?}", outcome.status),
                "onBehalf": true,
            })
            .to_string(),
        )
        .map_err(|error| error.to_string())?;
        let paused = event.state == swap_core::EventState::Paused;
        let content = match outcome.status {
            swap_engine::ExtensionStatus::Approved => format!(
                "The host added {} to {}. {}",
                if hours == 1 {
                    "1 hour".to_string()
                } else {
                    format!("{hours} hours")
                },
                your_track(&db, &event.id, assignment.round),
                swap_engine::copy::extension_window(outcome.due_at.unwrap_or(now), paused)
            ),
            swap_engine::ExtensionStatus::PendingHost => format!(
                "The host asked for {} more hours for {}. You get a message when the host decides.",
                if hours == 1 {
                    "1 hour".to_string()
                } else {
                    format!("{hours} hours")
                },
                your_track(&db, &event.id, assignment.round)
            ),
            swap_engine::ExtensionStatus::Refused => format!(
                "No more extensions are available for {}.",
                your_track(&db, &event.id, assignment.round)
            ),
        };
        swap_engine::delivery::proxy_dm(db.conn(), &event.id, &user_id, &content, now)
            .map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        {
            let live = app.state::<crate::live_runtime::LiveRuntime>();
            live.refresh_cards(&event.id, std::slice::from_ref(&user_id));
            live.wake();
        }
        people_data(&db)
    })
    .await
}

/// The host adds a seed for an existing signed-up person.
#[tauri::command]
pub async fn host_add_seed_for_participant(
    app: AppHandle,
    user_id: String,
    seed_path: String,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let settings: EventSettings =
            serde_json::from_str(&event.settings_json).unwrap_or_default();
        let timezone = settings
            .host_timezone
            .clone()
            .unwrap_or_else(|| "UTC".to_string());
        let participant = ParticipantRepo::get(db.conn(), &event.id, &user_id)
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "That person is not in this event.".to_string())?;
        if participant.membership != Membership::SignedUp {
            return Err("That person already has a seed.".to_string());
        }
        let bytes = fs::read(&seed_path)
            .map_err(|_| "That seed file cannot be read. Choose it again.".to_string())?;
        let filename = Path::new(&seed_path)
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| "That seed file name cannot be used.".to_string())?;
        let store = open_store(&app)?;
        let preparer = app.state::<crate::audio::AudioSupport>().preparer();
        swap_engine::add_seeded_person_as(
            &db,
            &store,
            &preparer,
            &swap_engine::JoinRequest {
                event_id: &event.id,
                user_id: &user_id,
                display_name: &participant.display_name,
                timezone: &timezone,
                max_handoffs: participant.max_handoffs,
                filename,
                bytes: &bytes,
            },
            now_secs(),
        )
        .map_err(|error| error.to_string())?;
        people_data(&db)
    })
    .await
}

/// The host skips a turn for a person who cannot use Discord.
#[tauri::command]
pub async fn host_skip_for_participant(
    app: AppHandle,
    user_id: String,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        skip_for_participant(&db, &event.id, &user_id, now_secs())
            .map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        {
            let live = app.state::<crate::live_runtime::LiveRuntime>();
            live.refresh_cards(&event.id, std::slice::from_ref(&user_id));
            live.wake();
        }
        people_data(&db)
    })
    .await
}

/// Add a file for a participant who cannot send it through Discord (MSW-201).
/// The file goes through the participant intake, and a late add marks the turn.
/// A policy refusal can be overridden once with an explicit rule and reason
/// (MSW-118); the next file runs policy again.
#[tauri::command]
pub async fn host_submit_for_participant(
    app: AppHandle,
    event_id: String,
    participant_id: String,
    path: String,
    override_rule: Option<String>,
    override_reason: Option<String>,
) -> Result<ParticipantTurnDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let store = open_store(&app)?;
        let preparer = swap_engine::OpenMptPreparer::discover()
            .map_err(|error| format!("openmpt123 is not available: {error}"))?;
        let over = match (override_rule.as_deref(), override_reason.as_deref()) {
            (None, None) => None,
            (Some(rule), Some(reason)) => {
                let rule = swap_engine::ImportRule::parse(rule)
                    .ok_or_else(|| "Pick the rule that the file breaks.".to_string())?;
                let reason = swap_engine::ImportReason::parse(reason)
                    .ok_or_else(|| "Pick a reason from the list.".to_string())?;
                Some(swap_engine::HostImportOverride { rule, reason })
            }
            _ => return Err("Pick both the rule and the reason, or neither.".to_string()),
        };
        match over {
            Some(over) => add_file_inner(
                &db,
                &store,
                &preparer,
                &event_id,
                &participant_id,
                &path,
                Some(over),
                now_secs(),
            ),
            None => add_file_for_participant(
                &db,
                &store,
                &preparer,
                &event_id,
                &participant_id,
                &path,
                now_secs(),
            ),
        }
    })
    .await
}

/// The host fallback itself, shared by the command and the E2E bridge.
pub(crate) fn add_file_for_participant(
    db: &Db,
    store: &swap_files::BlobStore,
    preparer: &dyn swap_engine::DeliveryPreparer,
    event_id: &str,
    participant_id: &str,
    path: &str,
    now: i64,
) -> Result<ParticipantTurnDto, String> {
    add_file_inner(
        db,
        store,
        preparer,
        event_id,
        participant_id,
        path,
        None,
        now,
    )
}

#[allow(clippy::too_many_arguments)]
fn add_file_inner(
    db: &Db,
    store: &swap_files::BlobStore,
    preparer: &dyn swap_engine::DeliveryPreparer,
    event_id: &str,
    participant_id: &str,
    path: &str,
    over: Option<swap_engine::HostImportOverride>,
    now: i64,
) -> Result<ParticipantTurnDto, String> {
    let bytes = fs::read(path)
        .map_err(|_| "That file cannot be read. Choose the file again.".to_string())?;
    let filename = Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "That file name cannot be used. Choose the file again.".to_string())?;
    let request = swap_engine::SubmitRequest {
        event_id,
        user_id: participant_id,
        filename,
        bytes: &bytes,
    };
    // Every host add runs the import policy, so a refusal always names the
    // rule that the host can override (MSW-118).
    let outcome =
        swap_engine::import_for_participant(db, store, preparer, &request, over.as_ref(), now)
            .map_err(add_file_reason)?;
    let assignment = AssignmentRepo::latest_for_participant(db.conn(), event_id, participant_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "That person has no turn to add a file to.".to_string())?;
    let display_name = ParticipantRepo::get(db.conn(), event_id, participant_id)
        .map_err(|error| error.to_string())?
        .map(|person| person.display_name)
        .unwrap_or_else(|| "A participant".to_string());
    Ok(ParticipantTurnDto {
        participant_id: participant_id.to_string(),
        display_name,
        track_code: assignment.track_code,
        round: assignment.round,
        state: assignment_state_label(assignment.status).to_string(),
        due_at: assignment.due_at,
        submitted_at: assignment.submitted_at,
        version: outcome.version,
        late_added_by_host: assignment.late_by_host,
    })
}

/// A plain reason for the host fallback, shown next to the control (MSW-201).
fn add_file_reason(error: EngineError) -> String {
    match error {
        EngineError::NoActiveAssignment => "That person has no turn to add a file to.".to_string(),
        EngineError::DuplicateFile => "That file is already the current version.".to_string(),
        EngineError::FormatChange { current, .. } => {
            format!("That track takes .{current} files. Choose a .{current} file.")
        }
        EngineError::File(swap_files::FileError::TooLarge { .. }) => {
            "That file is too large. Choose a smaller file.".to_string()
        }
        EngineError::File(swap_files::FileError::UnsupportedExtension(extension)) => {
            format!("The .{extension} file type is not allowed. Choose a track file.")
        }
        EngineError::HostImportRefused { rule, detail } => {
            format!("This file breaks {rule}. {detail}")
        }
        EngineError::HostImportUnreadable(_) => {
            "That file cannot be read. The participant must send it again.".to_string()
        }
        EngineError::HostImportNotNeeded => {
            "That file passes the policy. Add it without an override.".to_string()
        }
        EngineError::HostImportRuleMismatch { named, actual } => {
            format!("The override names {named}, but the file breaks {actual}.")
        }
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::tests::{running_event, test_db};
    use crate::host::{now_secs, people_data};
    use std::fs;
    use swap_core::AssignmentStatus;
    use swap_db::{AssignmentRepo, AuditRepo, MetaRepo, PackRecord, PackRepo, SeenRepo};
    use swap_engine::{EventSettings, open_round};

    // Proposed scenario (MSW-201, not mapped until the Gherkin is approved):
    // The host adds a file for a participant after the deadline
    #[test]
    fn the_host_command_adds_a_file_and_returns_the_turn_state() {
        let (db, directory) = test_db("host-add-file");
        let store = swap_files::BlobStore::new(directory.join("blobs"));
        let settings = EventSettings {
            round_window_secs: 100,
            final_round_window_secs: Some(100),
            ..EventSettings::default()
        };
        swap_engine::create_event_with_secret(
            &db,
            "evt-host-add",
            "Host add",
            42,
            &settings,
            Some("0000000000000000000000000000002a"),
            1_000,
        )
        .unwrap();
        MetaRepo::set(db.conn(), "host.current_event", "evt-host-add").unwrap();
        let pack = store.store(b"IMPMtest-pack").unwrap();
        PackRepo::insert(
            db.conn(),
            &PackRecord {
                id: "pack-host-add".to_string(),
                event_id: "evt-host-add".to_string(),
                filename: "pack.zip".to_string(),
                sha256: pack.sha256.clone(),
                size: pack.size,
                storage_path: pack.relative_path.clone(),
                created_at: 1_000,
                locked_at: None,
            },
        )
        .unwrap();
        swap_engine::open_seed_round(&db, "evt-host-add", 100_000, None, 1_000).unwrap();
        for index in 0..2 {
            let mut bytes = b"IMPM".to_vec();
            bytes.resize(64, index as u8);
            swap_engine::join_with_seed(
                &db,
                &store,
                &swap_engine::PassthroughPreparer,
                &swap_engine::JoinRequest {
                    event_id: "evt-host-add",
                    user_id: &format!("user-{index}"),
                    display_name: &format!("User {index}"),
                    timezone: "Europe/Stockholm",
                    max_handoffs: 20,
                    filename: "seed.it",
                    bytes: &bytes,
                },
                1_000,
            )
            .unwrap();
        }
        swap_engine::lock_roster(&db, "evt-host-add", 1_100).unwrap();
        swap_engine::generate_schedule(&db, "evt-host-add", 1_200).unwrap();
        swap_engine::start_event(&db, "evt-host-add", 1_300).unwrap();
        swap_engine::open_round(&db, "evt-host-add", 0, 1_400).unwrap();
        let active = AssignmentRepo::list_active(db.conn(), "evt-host-add").unwrap();
        let holder = active.first().unwrap().clone();
        swap_engine::claim(
            &db,
            &store,
            "evt-host-add",
            &holder.id,
            &holder.participant_id,
            1_400,
        )
        .unwrap();
        let due_at = holder.due_at.unwrap_or(1_400 + 100);
        let path = directory.join("their edit.it");
        let mut bytes = b"IMPM".to_vec();
        bytes.resize(64, 200);
        fs::write(&path, &bytes).unwrap();

        let turn = add_file_for_participant(
            &db,
            &store,
            &swap_engine::PassthroughPreparer,
            "evt-host-add",
            &holder.participant_id,
            path.to_str().unwrap(),
            due_at + 3_600,
        )
        .unwrap();
        assert_eq!(turn.state, "submitted");
        assert_eq!(turn.version, 2);
        assert_eq!(turn.track_code, holder.track_code);
        assert!(turn.late_added_by_host, "the add is late");
        assert_eq!(turn.due_at, Some(due_at), "the deadline stays");
        assert_eq!(turn.submitted_at, Some(due_at + 3_600));

        // The person row carries a live turn for the fallback control; a
        // submitted turn is resolved, so the row holds none.
        let rows = people_data(&db).unwrap().rows;
        let row = rows
            .iter()
            .find(|row| row.id == holder.participant_id)
            .expect("the participant row");
        assert!(row.holding.is_none(), "a submitted turn is not held");
        assert!(row.submitted.is_some(), "a submitted turn is replaceable");
        assert!(!row.submitted.as_ref().unwrap().late);
        // D-123: the engine marks a late file; the row shows the mark.
        AssignmentRepo::mark_late(db.conn(), &holder.id).unwrap();
        let rows = people_data(&db).unwrap().rows;
        let row = rows
            .iter()
            .find(|row| row.id == holder.participant_id)
            .unwrap();
        assert!(
            row.submitted.as_ref().unwrap().late,
            "the late file is marked late"
        );

        // The host may replace the file while the track is still in hand.
        let mut replacement = b"IMPM".to_vec();
        replacement.resize(80, 201);
        let replacement_path = directory.join("replacement.it");
        fs::write(&replacement_path, &replacement).unwrap();
        let replaced = add_file_for_participant(
            &db,
            &store,
            &swap_engine::PassthroughPreparer,
            "evt-host-add",
            &holder.participant_id,
            replacement_path.to_str().unwrap(),
            due_at + 550,
        )
        .unwrap();
        assert_eq!(replaced.version, 3);

        // A person with no turn is refused with a plain reason.
        let reason = add_file_for_participant(
            &db,
            &store,
            &swap_engine::PassthroughPreparer,
            "evt-host-add",
            "user-unknown",
            path.to_str().unwrap(),
            due_at + 600,
        )
        .unwrap_err();
        assert_eq!(reason, "That person has no turn to add a file to.");
    }

    // Proposed scenario (MSW-201, not mapped until the Gherkin is approved):
    // The host cannot add a file when the person has no turn
    #[test]
    fn the_host_command_names_an_unreadable_file() {
        let (db, directory) = test_db("host-add-refusal");
        let store = swap_files::BlobStore::new(directory.join("blobs"));
        let reason = add_file_for_participant(
            &db,
            &store,
            &swap_engine::PassthroughPreparer,
            "evt-missing",
            "user-1",
            directory.join("gone.it").to_str().unwrap(),
            2_000,
        )
        .unwrap_err();
        assert_eq!(reason, "That file cannot be read. Choose the file again.");
    }

    // scenario: The host claims an offer for a participant
    #[test]
    fn the_host_claims_an_offer_for_a_participant() {
        let (db, directory, event_id) = running_event("proxy-claim", "Strict");
        let store = swap_files::BlobStore::new(directory.join("files"));
        let now = now_secs();
        swap_engine::start_event(&db, &event_id, now).unwrap();
        open_round(&db, &event_id, 0, now + 1).unwrap();
        let offer = AssignmentRepo::list_active(db.conn(), &event_id)
            .unwrap()
            .into_iter()
            .find(|turn| turn.status == AssignmentStatus::Offered)
            .expect("the round offers a turn");
        // The claim needs the file it sends: store one for the track.
        let blob = store.store(b"IMPM-seed").unwrap();
        swap_db::FileRepo::insert(
            db.conn(),
            &swap_db::FileRecord {
                id: format!("{event_id}:{}:1", offer.track_code),
                event_id: event_id.clone(),
                track_code: offer.track_code.clone(),
                version: 1,
                holder_id: "u-ana".to_string(),
                sha256: blob.sha256.clone(),
                size: blob.size,
                extension: "it".to_string(),
                storage_path: blob.relative_path.clone(),
                original_sha256: Some(blob.sha256.clone()),
                original_storage_path: Some(blob.relative_path.clone()),
                audio_verified: false,
                scrub_summary_json: "{}".to_string(),
                created_at: 100,
                source: "participant".to_string(),
                basis_version: None,
                extra_material: false,
            },
        )
        .unwrap();
        let result = claim_for_participant(&db, &store, &event_id, &offer.participant_id, now + 2);
        if let Err(error) = &result {
            panic!("the host claim failed: {error}");
        }
        let turn = AssignmentRepo::get(db.conn(), &offer.id).unwrap().unwrap();
        assert_eq!(turn.status, AssignmentStatus::Claimed);
        // One receipt names the host and, under D-113, never the track code.
        let receipts: Vec<String> = swap_db::DeliveryRepo::pending(db.conn(), 100)
            .unwrap()
            .into_iter()
            .filter(|record| record.recipient_id.as_deref() == Some(offer.participant_id.as_str()))
            .map(|record| String::from_utf8_lossy(&record.payload).to_string())
            .filter(|payload| payload.contains("The host claimed"))
            .collect();
        assert_eq!(receipts.len(), 1, "{receipts:?}");
        assert!(
            receipts[0].contains("your Round 2 track"),
            "{}",
            receipts[0]
        );
        assert!(!receipts[0].contains(&offer.track_code), "{}", receipts[0]);
        let entries = AuditRepo::list_for_event(db.conn(), &event_id).unwrap();
        assert!(
            entries
                .iter()
                .any(|entry| entry.actor == "Host"
                    && entry.action == "Offer claimed for participant")
        );
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: The host skips a turn for a participant
    #[test]
    fn the_host_skips_a_turn_for_a_participant() {
        let (db, directory, event_id) = running_event("proxy-skip", "Strict");
        let now = now_secs();
        swap_engine::start_event(&db, &event_id, now).unwrap();
        open_round(&db, &event_id, 0, now + 1).unwrap();
        let assignment = AssignmentRepo::list_active(db.conn(), &event_id)
            .unwrap()
            .into_iter()
            .find(|turn| turn.status == AssignmentStatus::Offered)
            .expect("the round offers a turn");
        AssignmentRepo::update_status(db.conn(), &assignment.id, AssignmentStatus::Claimed, now)
            .unwrap();
        swap_engine::skip_for_participant(&db, &event_id, &assignment.participant_id, now + 2)
            .unwrap();
        let turn = AssignmentRepo::get(db.conn(), &assignment.id)
            .unwrap()
            .unwrap();
        assert_eq!(turn.status, AssignmentStatus::SkippedAfterClaim);
        assert!(
            SeenRepo::has(
                db.conn(),
                &event_id,
                &assignment.track_code,
                &assignment.participant_id
            )
            .unwrap()
        );
        let actions: Vec<String> = AuditRepo::list_for_event(db.conn(), &event_id)
            .unwrap()
            .into_iter()
            .map(|entry| entry.action)
            .collect();
        assert!(actions.contains(&"Turn skipped for participant".to_string()));
        fs::remove_dir_all(directory).unwrap();
    }
}
