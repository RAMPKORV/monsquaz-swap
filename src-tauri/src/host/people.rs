//! People: the roster view, add person, pause and leave, blocks, links, availability, co-hosts, and
//! nudges.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use swap_core::{AssignmentStatus, EventState, Membership, Role, RoundStatus};
use swap_db::{
    AssignmentRepo, AuditRepo, AvailabilityRepo, Db, EventRecord, EventRepo, ExpiryStateRepo,
    FallbackThreadRepo, LinkRepo, ParticipantRepo, PlanRepo, RestoreRepo, RoundRepo, SeenRepo,
    TrackRepo,
};
use swap_engine::{
    EngineError, EventSettings, LeaveActor, Mode, RemoveReason, add_availability, cancel_restore,
    leave::restore_removed, leave_event, link_accounts, remove_availability, remove_event,
    request_restore, unlink_accounts,
};
use tauri::{AppHandle, Manager};

use super::{
    AddPersonCheckDto, AwayDto, EventSummaryDto, HoldingDto, NudgeDto, PeopleDataDto, PersonRowDto,
    RosterCountsDto, action_error, assignment_state_label, current_event, current_exchange_index,
    now_secs, open_db, open_db_read, open_store, read_settings, summary,
};

#[tauri::command]
pub async fn host_set_participant_paused(
    app: AppHandle,
    user_id: String,
    paused: bool,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let data = set_participant_paused(&db, &user_id, paused)?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>()
            .refresh_cards(&event.id, std::slice::from_ref(&user_id));
        Ok(data)
    })
    .await
}

/// The host raises one claim cap after a strict plan is refused (MSW-237).
#[tauri::command]
pub async fn host_set_claim_cap(
    app: AppHandle,
    user_id: String,
    claim_cap: u32,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        swap_engine::preferences::set_claim_cap_by_host(
            &db,
            &event.id,
            &user_id,
            claim_cap,
            now_secs(),
        )
        .map_err(|error| error.to_string())?;
        people_data(&db)
    })
    .await
}

pub(super) fn set_participant_paused(
    db: &Db,
    user_id: &str,
    paused: bool,
) -> Result<PeopleDataDto, String> {
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    let mut participant = ParticipantRepo::get(db.conn(), &event.id, user_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "the participant is not in this event".to_string())?;
    if matches!(
        participant.membership,
        Membership::Left | Membership::Removed
    ) {
        return Err("the participant has left the event".to_string());
    }
    let now = now_secs();
    let transaction = db
        .conn()
        .unchecked_transaction()
        .map_err(|error| error.to_string())?;
    participant.readiness = if paused {
        swap_core::Readiness::Paused
    } else {
        swap_core::Readiness::Ready
    };
    participant.updated_at = now;
    ParticipantRepo::upsert(&transaction, &participant).map_err(|error| error.to_string())?;
    AuditRepo::insert(
        &transaction,
        &event.id,
        now,
        "Host",
        if paused {
            "Participant paused"
        } else {
            "Participant resumed"
        },
        Some(&participant.display_name),
        // D-117: a resume keeps the expiry count; it only sets priority.
        &serde_json::json!({}).to_string(),
    )
    .map_err(|error| error.to_string())?;
    transaction.commit().map_err(|error| error.to_string())?;
    people_data(db)
}

/// D-051: the host marks a person as left. The UI asks twice first.
#[tauri::command]
pub async fn host_mark_participant_left(
    app: AppHandle,
    user_id: String,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let people = mark_participant_left(&db, &user_id)?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        Ok(people)
    })
    .await
}

pub(super) fn mark_participant_left(db: &Db, user_id: &str) -> Result<PeopleDataDto, String> {
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    leave_event(db, &event.id, user_id, LeaveActor::Host, now_secs()).map_err(
        |error| match error {
            EngineError::ParticipantLeft => "the participant has already left".to_string(),
            other => other.to_string(),
        },
    )?;
    people_data(db)
}

/// D-051: the host asks a person who left to come back. The bot sends one DM
/// with Confirm and Decline. The UI asks twice first.
#[tauri::command]
pub async fn host_restore_participant(
    app: AppHandle,
    user_id: String,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let people = restore_participant(&db, &user_id)?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        Ok(people)
    })
    .await
}

pub(super) fn restore_participant(db: &Db, user_id: &str) -> Result<PeopleDataDto, String> {
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    request_restore(db, &event.id, user_id, now_secs()).map_err(|error| error.to_string())?;
    people_data(db)
}

/// D-127: the host undoes a removal. A blocked person must be unblocked
/// first (D-110); the engine refuses that case.
#[tauri::command]
pub async fn host_restore_removed(
    app: AppHandle,
    user_id: String,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let people = restore_removed_participant(&db, &user_id)?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        Ok(people)
    })
    .await
}

pub(super) fn restore_removed_participant(db: &Db, user_id: &str) -> Result<PeopleDataDto, String> {
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    restore_removed(db, &event.id, user_id, now_secs()).map_err(|error| match error {
        EngineError::Blocked => "Unblock this person in Settings first.".to_string(),
        EngineError::ParticipantNotRemoved => "This person is not removed.".to_string(),
        other => other.to_string(),
    })?;
    people_data(db)
}

/// D-058, MSW-116: the host removes a person without their consent. The
/// removal revokes an open turn and keeps the seed and the credits. The reason
/// stays in the audit log; the person reads one plain message.
#[tauri::command]
pub async fn host_answer_restore(
    app: AppHandle,
    user_id: String,
    approve: bool,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        swap_engine::answer_restore(&db, &event.id, &user_id, approve, now_secs())
            .map_err(|error| error.to_string())?;
        people_data(&db)
    })
    .await
}

#[tauri::command]
pub async fn host_cancel_restore(app: AppHandle, user_id: String) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        cancel_restore(&db, &event.id, &user_id, now_secs()).map_err(|error| error.to_string())?;
        people_data(&db)
    })
    .await
}

#[tauri::command]
pub async fn host_remove_participant(
    app: AppHandle,
    user_id: String,
    reason: String,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let reason = RemoveReason::from_code(&reason)
            .ok_or_else(|| "Choose a reason for the removal.".to_string())?;
        remove_event(&db, &event.id, &user_id, reason, now_secs()).map_err(
            |error| match error {
                EngineError::ParticipantNotInEvent(_) => {
                    "This person has already left or was removed.".to_string()
                }
                other => other.to_string(),
            },
        )?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        people_data(&db)
    })
    .await
}

/// One entry of the block lists (D-110).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockDto {
    user_id: String,
    display_name: String,
    /// The event the block covers. `None`: every event of this host.
    event_id: Option<String>,
    /// The name of that event, for the list.
    event_name: Option<String>,
    note: String,
    created_at: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockListDto {
    entries: Vec<BlockDto>,
}

/// The block lists, the newest first (D-110).
pub(crate) fn block_list(db: &Db) -> Result<BlockListDto, String> {
    let blocks = swap_db::BlockRepo::list(db.conn()).map_err(|error| error.to_string())?;
    let mut entries = Vec::with_capacity(blocks.len());
    for block in blocks {
        let event_name = match &block.event_id {
            Some(event_id) => EventRepo::get(db.conn(), event_id)
                .map_err(|error| error.to_string())?
                .map(|event| event.name),
            None => None,
        };
        entries.push(BlockDto {
            user_id: block.user_id,
            display_name: block.display_name,
            event_id: block.event_id,
            event_name,
            note: block.note,
            created_at: block.created_at,
        });
    }
    Ok(BlockListDto { entries })
}

/// What the host asks for in a block or a ban (D-110). `account` is a user ID
/// from the member list, a pasted ID, a mention, or a profile link.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockRequestDto {
    account: String,
    display_name: String,
    /// D-125: an omitted scope means this event, never every event.
    #[serde(default)]
    every_event: bool,
    hide_credit: bool,
    #[serde(default)]
    note: String,
}

/// Block a person, or ban a participant of the current event (D-110). One
/// path for the Settings dialog, the Participants row, and the e2e bridge.
pub(crate) fn block_person(db: &Db, request: &BlockRequestDto) -> Result<BlockListDto, String> {
    let user_id = swap_engine::blocks::parse_discord_user(&request.account).ok_or_else(|| {
        "Paste a Discord user ID, a mention, or a profile link. An ID has 17 to 20 digits."
            .to_string()
    })?;
    let event = current_event(db)?;
    swap_engine::blocks::block(
        db,
        &swap_engine::blocks::BlockRequest {
            event_id: event.as_ref().map(|event| event.id.as_str()),
            user_id: &user_id,
            display_name: if request.display_name.trim().is_empty() {
                &user_id
            } else {
                &request.display_name
            },
            every_event: request.every_event,
            hide_credit: request.hide_credit,
            note: &request.note,
        },
        now_secs(),
    )
    .map_err(action_error)?;
    block_list(db)
}

/// Lift one block (D-110). `event_id` is the scope of the entry: `None` for
/// the block for every event.
pub(crate) fn unblock_person(
    db: &Db,
    user_id: &str,
    event_id: Option<&str>,
) -> Result<BlockListDto, String> {
    let current = current_event(db)?;
    swap_engine::blocks::unblock(
        db,
        event_id,
        current.as_ref().map(|event| event.id.as_str()),
        user_id,
        now_secs(),
    )
    .map_err(action_error)?;
    block_list(db)
}

#[tauri::command]
pub async fn host_list_blocks(app: AppHandle) -> Result<BlockListDto, String> {
    crate::off_main_thread(move || block_list(&open_db_read(&app)?)).await
}

#[tauri::command]
pub async fn host_block_person(
    app: AppHandle,
    request: BlockRequestDto,
) -> Result<BlockListDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let list = block_person(&db, &request)?;
        // A ban queued the removal message and may have freed a turn.
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        Ok(list)
    })
    .await
}

#[tauri::command]
pub async fn host_unblock_person(
    app: AppHandle,
    user_id: String,
    event_id: Option<String>,
) -> Result<BlockListDto, String> {
    crate::off_main_thread(move || unblock_person(&open_db(&app)?, &user_id, event_id.as_deref()))
        .await
}

/// D-058, MSW-116: link a second account of the same person. Both accounts are
/// in the roster, so the host picks both and types no id.
#[tauri::command]
pub async fn host_link_accounts(
    app: AppHandle,
    participant_id: String,
    linked_id: String,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        link_accounts(&db, &event.id, &participant_id, &linked_id, now_secs())
            .map_err(link_error)?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        people_data(&db)
    })
    .await
}

/// D-058, MSW-116: unlink the second account. The seen ledger is untouched, so
/// the two accounts fall back to their own sets.
#[tauri::command]
pub async fn host_unlink_accounts(
    app: AppHandle,
    user_id: String,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        unlink_accounts(&db, &event.id, &user_id, now_secs()).map_err(link_error)?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        people_data(&db)
    })
    .await
}

/// The host copy for a link refusal. It never prints an account id.
pub(super) fn link_error(error: EngineError) -> String {
    match error {
        EngineError::LinkSameAccount => {
            "That is the same account. Pick the other account of this person.".to_string()
        }
        EngineError::LinkAlreadyLinked(_) => {
            "This person already has a linked account. Unlink it first.".to_string()
        }
        EngineError::LinkAccountBusy(_) => {
            "That account is already linked to someone else. Unlink it first.".to_string()
        }
        EngineError::LinkAccountOut(_) => {
            "That account left or was removed. Pick an account that is still in the event."
                .to_string()
        }
        EngineError::LinkNotFound(_) => "This person has no linked account.".to_string(),
        other => other.to_string(),
    }
}

#[tauri::command]
pub async fn host_add_availability(
    app: AppHandle,
    participant_id: String,
    starts_at: i64,
    ends_at: i64,
    note: Option<String>,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        add_availability(
            &db,
            &event.id,
            &participant_id,
            starts_at,
            ends_at,
            note.as_deref(),
            now_secs(),
        )
        .map_err(|error| error.to_string())?;
        people_data(&db)
    })
    .await
}

#[tauri::command]
pub async fn host_remove_availability(app: AppHandle, id: String) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        remove_availability(&db, &event.id, &id, now_secs()).map_err(|error| error.to_string())?;
        people_data(&db)
    })
    .await
}

#[tauri::command]
pub async fn host_people(app: AppHandle) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        people_data(&db)
    })
    .await
}

fn person_role(role: Role) -> &'static str {
    match role {
        Role::Participant => "Participant",
        Role::FillIn => "Fill-in",
    }
}

fn person_status(membership: Membership, readiness: swap_core::Readiness) -> &'static str {
    match membership {
        Membership::Left => "Left",
        Membership::Removed => "Removed",
        _ if readiness == swap_core::Readiness::Paused => "Paused",
        _ => "Ready",
    }
}

pub(super) fn people_data(db: &Db) -> Result<PeopleDataDto, String> {
    let Some(event) = current_event(db)? else {
        return Ok(PeopleDataDto {
            event: None,
            rows: Vec::new(),
            counts: RosterCountsDto::default(),
        });
    };
    let tracks =
        TrackRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let participants =
        ParticipantRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let names: std::collections::HashMap<String, String> = participants
        .iter()
        .map(|participant| {
            (
                participant.user_id.clone(),
                participant.display_name.clone(),
            )
        })
        .collect();
    let links: Vec<_> = LinkRepo::list_for_event(db.conn(), &event.id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .filter(|link| link.unlinked_at.is_none())
        .collect();
    let availability = AvailabilityRepo::list_for_event(db.conn(), &event.id)
        .map_err(|error| error.to_string())?;
    let restores: std::collections::HashMap<String, i64> =
        RestoreRepo::list_pending(db.conn(), &event.id)
            .map_err(|error| error.to_string())?
            .into_iter()
            .filter(|request| {
                now_secs() <= request.requested_at + swap_engine::RESTORE_REQUEST_SECS
            })
            .map(|request| (request.user_id, request.requested_at))
            .collect();
    let expiry_states =
        ExpiryStateRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let active =
        AssignmentRepo::list_active(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let all_assignments =
        AssignmentRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let overdue: Vec<&str> = active
        .iter()
        .filter(|assignment| assignment.status == AssignmentStatus::Overdue)
        .map(|assignment| assignment.participant_id.as_str())
        .collect();
    let now = now_secs();
    // An open offer is not a held track: the totals match the row chip and
    // the Discord status post.
    let holders = swap_engine::counts::holding_ids(&active);
    let late: std::collections::HashSet<&str> = overdue.iter().copied().collect();
    // D-123: the engine marks a turn whose file arrived after the deadline.
    let late_turns: std::collections::HashSet<String> =
        AssignmentRepo::late_ids(db.conn(), &event.id)
            .map_err(|error| error.to_string())?
            .into_iter()
            .collect();
    let counts = swap_engine::counts::roster_counts(&participants, &holders, &late);
    let nudges =
        swap_engine::mid_event::nudge_states(db.conn(), &event.id, now).unwrap_or_default();
    let rows = participants
        .into_iter()
        .map(|participant| {
            let expiry = expiry_states
                .iter()
                .find(|state| state.participant_id == participant.user_id);
            PersonRowDto {
                late: overdue.contains(&participant.user_id.as_str()),
                step_in: ParticipantRepo::step_in(db.conn(), &event.id, &participant.user_id)
                    .unwrap_or(false),
                offer: active
                    .iter()
                    .filter(|assignment| assignment.participant_id == participant.user_id)
                    .filter(|assignment| assignment.status == AssignmentStatus::Offered)
                    .map(|assignment| {
                        let turn = swap_core::anonymity::Participant::of(swap_core::HeldTurn {
                            track_code: assignment.track_code.clone(),
                            round_no: assignment.round + 2,
                            status: assignment.status,
                            due_at: assignment.claim_deadline_at.or(assignment.due_at),
                            late_added_by_host: assignment.late_by_host,
                        });
                        HoldingDto {
                            track_code: turn.track_code.clone(),
                            round_no: turn.round_no,
                            state: assignment_state_label(turn.status).to_string(),
                            due_at: turn.due_at,
                            late_added_by_host: turn.late_added_by_host,
                            late: false,
                            extensions_used: 0,
                        }
                    })
                    .next(),
                submitted: all_assignments
                    .iter()
                    .filter(|assignment| assignment.participant_id == participant.user_id)
                    .filter(|assignment| assignment.status == AssignmentStatus::Submitted)
                    // A submitted file can be replaced only while the track
                    // is still in the participant's hands.
                    .filter(|assignment| {
                        tracks.iter().any(|track| {
                            track.code == assignment.track_code
                                && matches!(
                                    track.state,
                                    swap_core::TrackState::InCustody
                                        | swap_core::TrackState::Submitted
                                )
                        })
                    })
                    .max_by_key(|assignment| (assignment.round, assignment.created_at))
                    .map(|assignment| {
                        let turn = swap_core::anonymity::Participant::of(swap_core::HeldTurn {
                            track_code: assignment.track_code.clone(),
                            round_no: assignment.round + 2,
                            status: assignment.status,
                            due_at: assignment.due_at,
                            late_added_by_host: assignment.late_by_host,
                        });
                        HoldingDto {
                            track_code: turn.track_code.clone(),
                            round_no: turn.round_no,
                            state: assignment_state_label(turn.status).to_string(),
                            due_at: turn.due_at,
                            late_added_by_host: turn.late_added_by_host,
                            late: late_turns.contains(&assignment.id),
                            extensions_used: 0,
                        }
                    }),
                holding: active
                    .iter()
                    .filter(|assignment| assignment.participant_id == participant.user_id)
                    .filter(|assignment| {
                        matches!(
                            assignment.status,
                            AssignmentStatus::Claimed | AssignmentStatus::Overdue
                        )
                    })
                    .max_by_key(|assignment| (assignment.round, assignment.created_at))
                    .map(|assignment| {
                        // The people preview is a participant surface: build it
                        // from a typed, participant-safe turn (MSW-105).
                        let turn = swap_core::anonymity::Participant::of(swap_core::HeldTurn {
                            track_code: assignment.track_code.clone(),
                            round_no: assignment.round + 2,
                            status: assignment.status,
                            due_at: assignment.due_at,
                            late_added_by_host: assignment.late_by_host,
                        });
                        HoldingDto {
                            track_code: turn.track_code.clone(),
                            round_no: turn.round_no,
                            state: assignment_state_label(turn.status).to_string(),
                            due_at: turn.due_at,
                            late_added_by_host: turn.late_added_by_host,
                            late: false,
                            extensions_used: swap_db::DeadlineRepo::get(db.conn(), &assignment.id)
                                .ok()
                                .flatten()
                                .map(|deadline| deadline.extension_count)
                                .unwrap_or(0),
                        }
                    }),
                restore_pending: restores.contains_key(&participant.user_id),
                restore_expires_at: restores
                    .get(&participant.user_id)
                    .map(|requested_at| requested_at + swap_engine::RESTORE_REQUEST_SECS),
                away: availability
                    .iter()
                    .filter(|range| range.participant_id == participant.user_id)
                    .map(|range| AwayDto {
                        id: range.id.clone(),
                        starts_at: range.starts_at,
                        ends_at: range.ends_at,
                        note: range.note.clone(),
                    })
                    .collect(),
                blocked: swap_engine::blocks::is_blocked(
                    db.conn(),
                    &event.id,
                    &participant.user_id,
                )
                .unwrap_or(false),
                id: participant.user_id.clone(),
                display_name: participant.display_name,
                role: person_role(participant.role).to_string(),
                status: person_status(participant.membership, participant.readiness).to_string(),
                seed_track: tracks
                    .iter()
                    .find(|track| track.owner_id == participant.user_id)
                    .map(|track| track.code.clone()),
                timezone: participant.timezone,
                max_handoffs: participant.max_handoffs,
                handoffs_used: SeenRepo::list_for_participant(
                    db.conn(),
                    &event.id,
                    &participant.user_id,
                )
                .map(|seen| seen.len())
                .unwrap_or(0),
                joined_at: participant.created_at,
                delivery_risk: FallbackThreadRepo::exists(
                    db.conn(),
                    &event.id,
                    &participant.user_id,
                )
                .unwrap_or(false),
                expiry_count: expiry.map(|state| state.expiries).unwrap_or(0),
                nudge: nudges
                    .get(&participant.user_id)
                    .map(|state| NudgeDto {
                        allowed: state.allowed,
                        reason: state.reason.map(str::to_string),
                        last_at: state.last_at,
                    })
                    .unwrap_or(NudgeDto {
                        allowed: false,
                        reason: Some("The nudge state is not available.".to_string()),
                        last_at: None,
                    }),
                linked_name: links.iter().find_map(|link| {
                    let other = if link.participant_id == participant.user_id {
                        &link.linked_id
                    } else if link.linked_id == participant.user_id {
                        &link.participant_id
                    } else {
                        return None;
                    };
                    names.get(other.as_str()).cloned()
                }),
            }
        })
        .collect();
    Ok(PeopleDataDto {
        event: Some(summary(db, &event)?),
        rows,
        counts: RosterCountsDto {
            active: counts.active,
            ready: counts.ready,
            paused: counts.paused,
            late: counts.late,
            editing: counts.editing,
            gone: counts.gone,
            fill_ins: counts.fill_ins,
        },
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoHostRowDto {
    user_id: String,
    status: String,
    invited_at: i64,
    expires_at: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoHostsDto {
    event: Option<EventSummaryDto>,
    rows: Vec<CoHostRowDto>,
}

/// MSW-117: invite one Discord user as a co-host. The invite is one DM with
/// Accept and Decline; it expires in 7 days.
#[tauri::command]
pub async fn host_invite_cohost(app: AppHandle, user_id: String) -> Result<CoHostsDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        swap_engine::invite_cohost(&db, &event.id, &user_id, now_secs())
            .map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        cohosts_data(&db)
    })
    .await
}

/// MSW-117: revoke one co-host. The next execute re-checks the role.
#[tauri::command]
pub async fn host_revoke_cohost(app: AppHandle, user_id: String) -> Result<CoHostsDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        swap_engine::revoke_cohost(&db, &event.id, &user_id, now_secs())
            .map_err(|error| error.to_string())?;
        cohosts_data(&db)
    })
    .await
}

/// MSW-117: the co-host rows for the host screen.
#[tauri::command]
pub async fn host_cohosts(app: AppHandle) -> Result<CoHostsDto, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        cohosts_data(&db)
    })
    .await
}

fn cohosts_data(db: &Db) -> Result<CoHostsDto, String> {
    let event = current_event(db)?;
    let Some(event) = event else {
        return Ok(CoHostsDto {
            event: None,
            rows: Vec::new(),
        });
    };
    let rows = swap_engine::list_cohosts(db, &event.id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(|row| CoHostRowDto {
            user_id: row.user_id,
            status: row.status,
            invited_at: row.invited_at,
            expires_at: row.expires_at,
        })
        .collect();
    Ok(CoHostsDto {
        event: Some(summary(db, &event)?),
        rows,
    })
}

/// MSW-246: one nudge for the turn the person holds now.
#[tauri::command]
pub async fn host_nudge_person(
    app: AppHandle,
    user_id: String,
) -> Result<swap_engine::NudgeOutcome, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let outcome = swap_engine::nudge(&db, &event.id, &user_id, now_secs())
            .map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        Ok(outcome)
    })
    .await
}

/// MSW-246: one action for every person who needs a nudge now.
#[tauri::command]
pub async fn host_nudge_needing(app: AppHandle) -> Result<usize, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let sent = swap_engine::nudge_needing(&db, &event.id, now_secs())
            .map_err(|error| error.to_string())?;
        #[cfg(feature = "live")]
        app.state::<crate::live_runtime::LiveRuntime>().wake();
        Ok(sent)
    })
    .await
}

/// MSW-246: check the plan before the host confirms a new person.
#[tauri::command]
pub async fn host_check_add_person(
    app: AppHandle,
    user_id: String,
    display_name: String,
) -> Result<AddPersonCheckDto, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let timezone = read_settings(&app)
            .map(|settings| settings.timezone)
            .unwrap_or_else(|_| "UTC".to_string());
        add_person_check(&db, &user_id, &display_name, &timezone, now_secs())
    })
    .await
}

/// MSW-246: add a person for the rounds that have not opened yet.
#[tauri::command]
pub async fn host_add_person(
    app: AppHandle,
    user_id: String,
    display_name: String,
    seed_path: Option<String>,
) -> Result<PeopleDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        let timezone: EventSettings =
            serde_json::from_str(&event.settings_json).unwrap_or_default();
        let timezone = timezone
            .host_timezone
            .clone()
            .unwrap_or_else(|| "UTC".to_string());
        let check = add_person_check(&db, &user_id, &display_name, &timezone, now_secs())?;
        if !check.allowed {
            return Err(check
                .reason
                .unwrap_or_else(|| "The person cannot join now.".to_string()));
        }
        let queue_prestart = serde_json::from_str::<EventSettings>(&event.settings_json)
            .unwrap_or_default()
            .mode
            == Mode::Queue
            && event.state == EventState::ScheduleReview;
        if queue_prestart && seed_path.is_none() {
            return Err(
                "A queue event needs a seed file before the queue starts. Choose the seed file."
                    .to_string(),
            );
        }
        match seed_path {
            Some(path) => {
                let settings: EventSettings =
                    serde_json::from_str(&event.settings_json).unwrap_or_default();
                // D-055: a paused signup still takes seeds, as the engine does.
                let seed_allowed = match event.state {
                    EventState::Draft | EventState::Signup => true,
                    EventState::ScheduleReview => settings.mode == Mode::Queue,
                    EventState::Paused => !check.fill_in,
                    _ => false,
                };
                if !seed_allowed {
                    return Err(
                        "A new seed needs Round 1 or joining to reopen. Add this person without a seed as a fill-in."
                            .to_string(),
                    );
                }
                let bytes = fs::read(&path)
                    .map_err(|_| "That seed file cannot be read. Choose it again.".to_string())?;
                let filename = Path::new(&path)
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
                        display_name: &check.name,
                        timezone: &timezone,
                        max_handoffs: swap_engine::preferences::maximum_tracks(&settings),
                        filename,
                        bytes: &bytes,
                    },
                    now_secs(),
                )
                .map_err(|error| error.to_string())?;
            }
            None => add_person(&db, &user_id, &check.name, &timezone, now_secs())?,
        }
        people_data(&db)
    })
    .await
}

/// The total rounds as people see them: R1 is the seed round.
pub(super) fn total_rounds(db: &Db, event: &EventRecord) -> Result<u32, String> {
    let tracks =
        TrackRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let settings: EventSettings = serde_json::from_str(&event.settings_json).unwrap_or_default();
    let exchange = swap_engine::counts::exchange_rounds(
        PlanRepo::latest(db.conn(), &event.id)
            .map_err(|error| error.to_string())?
            .map(|plan| plan.rounds),
        tracks.len(),
        settings.rounds,
    );
    Ok(exchange + 1)
}

/// The round that is open now, as people see it. 0 means no round has opened.
fn shown_round(db: &Db, event: &EventRecord) -> Result<u32, String> {
    let seed_round = RoundRepo::get(db.conn(), &event.id, 1).map_err(|error| error.to_string())?;
    if seed_round.is_some_and(|round| round.status == RoundStatus::Open) {
        return Ok(1);
    }
    let current_exchange = current_exchange_index(db, &event.id)?;
    Ok(if current_exchange > 0 {
        current_exchange + 1
    } else {
        0
    })
}

fn add_person_check(
    db: &Db,
    user_id: &str,
    display_name: &str,
    _timezone: &str,
    _now: i64,
) -> Result<AddPersonCheckDto, String> {
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    let name = display_name.trim().to_string();
    let paused_signup = event.state == EventState::Paused
        && RoundRepo::get(db.conn(), &event.id, 1)
            .map_err(|error| error.to_string())?
            .is_some_and(|round| round.status == RoundStatus::Open);
    let (_role, _membership, fill_in) = match event.state {
        EventState::Draft | EventState::Signup => (Role::Participant, Membership::SignedUp, false),
        EventState::Paused if paused_signup => (Role::Participant, Membership::SignedUp, false),
        EventState::ScheduleReview | EventState::Active | EventState::Paused => {
            (Role::FillIn, Membership::Active, true)
        }
        EventState::Reveal | EventState::Archived => {
            return Ok(AddPersonCheckDto {
                allowed: false,
                name,
                start_round: 0,
                fill_in: false,
                reason: Some("The event is revealed. Nobody can join now.".to_string()),
            });
        }
    };
    let refuse = |start_round: u32, reason: String| AddPersonCheckDto {
        allowed: false,
        name: name.clone(),
        start_round,
        fill_in,
        reason: Some(reason),
    };
    if let Some(existing) =
        ParticipantRepo::get(db.conn(), &event.id, user_id).map_err(|error| error.to_string())?
    {
        return Ok(refuse(
            0,
            match existing.membership {
                Membership::Left => format!("{name} left this event. Use Restore on their row."),
                Membership::Removed => format!("{name} was removed from this event."),
                _ => format!("{name} is already in this event."),
            },
        ));
    }
    if swap_engine::blocks::is_blocked(db.conn(), &event.id, user_id)
        .map_err(|error| error.to_string())?
    {
        return Ok(refuse(
            0,
            format!("{name} is on the block list. Unblock them in Settings first."),
        ));
    }
    if let Some(other) =
        EventRepo::open_for_user(db.conn(), user_id).map_err(|error| error.to_string())?
        && other.id != event.id
    {
        return Ok(refuse(
            0,
            format!(
                "{name} is already in another open event ({}). Finish or remove that membership first.",
                other.name
            ),
        ));
    }
    let current = shown_round(db, &event)?;
    let start = if fill_in { current.max(2) } else { 2 };
    Ok(AddPersonCheckDto {
        allowed: true,
        name,
        start_round: start,
        fill_in,
        reason: None,
    })
}

fn add_person(
    db: &Db,
    user_id: &str,
    display_name: &str,
    timezone: &str,
    now: i64,
) -> Result<(), String> {
    let check = add_person_check(db, user_id, display_name, timezone, now)?;
    if !check.allowed {
        return Err(check
            .reason
            .unwrap_or_else(|| "The person cannot join now.".to_string()));
    }
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    let settings: EventSettings = serde_json::from_str(&event.settings_json).unwrap_or_default();
    let role = if check.fill_in {
        Role::FillIn
    } else {
        Role::Participant
    };
    let paused_signup = event.state == EventState::Paused
        && RoundRepo::get(db.conn(), &event.id, 1)
            .map_err(|error| error.to_string())?
            .is_some_and(|round| round.status == RoundStatus::Open);
    let membership =
        if matches!(event.state, EventState::Draft | EventState::Signup) || paused_signup {
            Membership::SignedUp
        } else {
            Membership::Active
        };
    let transaction = db
        .conn()
        .unchecked_transaction()
        .map_err(|error| error.to_string())?;
    ParticipantRepo::upsert(
        &transaction,
        &swap_db::ParticipantRecord {
            event_id: event.id.clone(),
            user_id: user_id.to_string(),
            display_name: check.name.clone(),
            role,
            membership,
            readiness: swap_core::Readiness::Ready,
            // The app never asks for a timezone that it cannot know. The host
            // timezone applies.
            timezone: timezone.to_string(),
            max_handoffs: swap_engine::preferences::maximum_tracks(&settings),
            created_at: now,
            updated_at: now,
        },
    )
    .map_err(|error| error.to_string())?;
    AuditRepo::insert(
        &transaction,
        &event.id,
        now,
        "Host",
        "Participant added",
        Some(&check.name),
        &serde_json::json!({
            "userId": user_id,
            "role": if check.fill_in { "Fill-in" } else { "Participant" },
            "phase": format!("{:?}", event.state),
            "seed": false,
            "onBehalf": true,
        })
        .to_string(),
    )
    .map_err(|error| error.to_string())?;
    if check.fill_in {
        swap_engine::mid_event::welcome_fill_in(&transaction, &event.id, user_id, now)
            .map_err(|error| error.to_string())?;
    } else {
        swap_engine::mid_event::welcome_signed_up(&transaction, &event.id, user_id, now)
            .map_err(|error| error.to_string())?;
    }
    transaction.commit().map_err(|error| error.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::tests::{running_event, seed_person, test_db};
    use crate::host::{
        EventDraftDto, SettingsDto, audit_log, create_host_event, current_event, default_draft,
        now_secs,
    };
    use std::fs;
    use swap_core::{AssignmentStatus, Membership, Role};
    use swap_db::{AssignmentRepo, AuditRepo, FileRepo, ParticipantRepo, PlanRepo, TrackRepo};
    use swap_engine::open_round;

    // scenario: The host sees who will step in
    #[test]
    fn a_person_who_stepped_in_is_marked_on_their_row() {
        let (db, directory) = test_db("step-in-row");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Step In".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        seed_person(&db, &created.id, "u-mira", "Mira");
        seed_person(&db, &created.id, "u-noor", "Noor");
        assert!(ParticipantRepo::set_step_in(db.conn(), &created.id, "u-mira", true).unwrap());
        let rows = people_data(&db).unwrap().rows;
        let flag = |id: &str| rows.iter().find(|row| row.id == id).unwrap().step_in;
        assert!(flag("u-mira"));
        assert!(!flag("u-noor"));
        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn people_status_and_role_names() {
        use swap_core::Readiness;
        assert_eq!(person_role(Role::Participant), "Participant");
        assert_eq!(person_role(Role::FillIn), "Fill-in");
        assert_eq!(
            person_status(Membership::Removed, Readiness::Ready),
            "Removed"
        );
        assert_eq!(person_status(Membership::Left, Readiness::Ready), "Left");
        assert_eq!(
            person_status(Membership::Active, Readiness::Paused),
            "Paused"
        );
        assert_eq!(person_status(Membership::Active, Readiness::Ready), "Ready");
    }

    /// D-051: the host marks a person as left and later asks them back.
    #[test]
    fn the_host_marks_a_person_as_left_and_asks_them_back() {
        let (db, _directory) = test_db("leave-and-restore");
        let draft = EventDraftDto {
            name: "Leave Rotation".to_string(),
            ..default_draft()
        };
        let created = create_host_event(&db, draft).unwrap();
        seed_person(&db, &created.id, "u-alice", "Alice");
        seed_person(&db, &created.id, "u-bob", "Bob");

        let left = mark_participant_left(&db, "u-alice").unwrap();
        assert_eq!(left.rows[0].status, "Left");
        assert!(!left.rows[0].restore_pending);
        assert!(mark_participant_left(&db, "u-alice").is_err());

        let asked = restore_participant(&db, "u-alice").unwrap();
        assert_eq!(asked.rows[0].status, "Left");
        assert!(asked.rows[0].restore_pending);
        assert!(restore_participant(&db, "u-bob").is_err());

        let entries = audit_log(&db, &SettingsDto::default()).unwrap();
        assert!(
            entries
                .iter()
                .any(|entry| entry.action == "Restore requested")
        );
        assert!(
            entries
                .iter()
                .any(|entry| entry.action == "Participant left")
        );
    }

    // D-127: a mistaken removal is reversible by the host. A blocked person
    // stays out until the host unblocks them.
    #[test]
    fn the_host_restores_a_removed_person() {
        let (db, _directory) = test_db("restore-removed");
        let draft = EventDraftDto {
            name: "Restore Removal".to_string(),
            ..default_draft()
        };
        let created = create_host_event(&db, draft).unwrap();
        seed_person(&db, &created.id, "u-alice", "Alice");
        let event = current_event(&db).unwrap().unwrap();
        remove_event(&db, &event.id, "u-alice", RemoveReason::Other, now_secs()).unwrap();
        let removed = people_data(&db).unwrap();
        let row = removed
            .rows
            .iter()
            .find(|row| row.id == "u-alice")
            .expect("Alice is in the participant list");
        assert_eq!(row.status, "Removed");

        let restored = restore_removed_participant(&db, "u-alice").unwrap();
        let row = restored
            .rows
            .iter()
            .find(|row| row.id == "u-alice")
            .expect("Alice is in the participant list");
        assert_eq!(row.status, "Ready");
        let entries = audit_log(&db, &SettingsDto::default()).unwrap();
        assert!(
            entries
                .iter()
                .any(|entry| entry.action == "Participant restored")
        );
    }

    // D-110: the one host path for a ban, a block in advance, and an unblock.
    // TODO(scenario): The host blocks a person in advance with a pasted link (D-110, proposal pending approval)
    #[test]
    fn the_host_bans_blocks_in_advance_and_unblocks_through_one_path() {
        let (db, directory) = test_db("blocks");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Block Swap".to_string(),
                ..default_draft()
            },
        )
        .unwrap();
        seed_person(&db, &created.id, "284019376512385024", "Hana");

        // A ban from the row: the person is out, the row says blocked, and the
        // list names the event.
        let list = block_person(
            &db,
            &BlockRequestDto {
                account: "284019376512385024".to_string(),
                display_name: "Hana".to_string(),
                every_event: false,
                hide_credit: true,
                note: "spam".to_string(),
            },
        )
        .unwrap();
        assert_eq!(list.entries.len(), 1);
        assert_eq!(list.entries[0].event_name.as_deref(), Some("Block Swap"));
        let people = people_data(&db).unwrap();
        let row = people
            .rows
            .iter()
            .find(|row| row.id == "284019376512385024")
            .unwrap();
        assert!(row.blocked);
        assert_eq!(row.status, "Removed");

        // A block in advance from a pasted profile link, for every event.
        let list = block_person(
            &db,
            &BlockRequestDto {
                account: "https://discord.com/users/391000000000000001".to_string(),
                display_name: String::new(),
                every_event: true,
                hide_credit: false,
                note: String::new(),
            },
        )
        .unwrap();
        let ahead = list
            .entries
            .iter()
            .find(|entry| entry.user_id == "391000000000000001")
            .unwrap();
        assert_eq!(ahead.event_id, None);
        assert_eq!(ahead.display_name, "391000000000000001");

        // A typo never blocks a stranger.
        let refused = block_person(
            &db,
            &BlockRequestDto {
                account: "Hana".to_string(),
                display_name: String::new(),
                every_event: true,
                hide_credit: false,
                note: String::new(),
            },
        );
        assert!(refused.unwrap_err().contains("17 to 20 digits"));

        // Unblock each entry in its own scope.
        let list = unblock_person(&db, "391000000000000001", None).unwrap();
        assert_eq!(list.entries.len(), 1);
        let list = unblock_person(&db, "284019376512385024", Some(&created.id)).unwrap();
        assert!(list.entries.is_empty());
        assert!(!people_data(&db).unwrap().rows.iter().any(|row| row.blocked));

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: The host adds a person with a seed before joining opens
    // A host add with a seed in Draft stores the participant, the track, the
    // file, and one audit entry.
    #[test]
    fn a_draft_add_with_a_seed_stores_the_track() {
        let (db, directory) = test_db("draft-seed-add");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Draft seed".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        let event_id = created.id;
        let store = swap_files::BlobStore::new(directory.join("blobs"));
        let bytes = b"IMPMdraft-seed";
        let outcome = swap_engine::add_seeded_person_as(
            &db,
            &store,
            &swap_engine::PassthroughPreparer,
            &swap_engine::JoinRequest {
                event_id: &event_id,
                user_id: "u-new",
                display_name: "Mira",
                timezone: "Europe/Stockholm",
                max_handoffs: 2,
                filename: "seed.it",
                bytes,
            },
            500,
        )
        .unwrap();
        let person = ParticipantRepo::get(db.conn(), &event_id, "u-new")
            .unwrap()
            .expect("the person is in the roster");
        assert_eq!(person.role, Role::Participant);
        assert_eq!(person.membership, Membership::Seeded);
        let track = TrackRepo::get(db.conn(), &event_id, &outcome.track_code)
            .unwrap()
            .expect("the seed track exists");
        assert_eq!(track.owner_id, "u-new");
        assert_eq!(
            FileRepo::list_for_track(db.conn(), &event_id, &outcome.track_code)
                .unwrap()
                .len(),
            1
        );
        let actions: Vec<String> = AuditRepo::list_for_event(db.conn(), &event_id)
            .unwrap()
            .into_iter()
            .map(|entry| entry.action)
            .collect();
        assert!(actions.contains(&"Seed added for participant".to_string()));
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: The host adds a person before joining opens
    // A host add without a seed before joining opens is signed up, not a
    // fill-in; the seed ask waits for the round.
    #[test]
    fn a_draft_add_without_a_seed_is_signed_up() {
        let (db, directory) = test_db("draft-signed-up-add");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Draft add".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        let event_id = created.id;
        add_person(&db, "u-new", "Mira", "Europe/Stockholm", 500).unwrap();
        let person = ParticipantRepo::get(db.conn(), &event_id, "u-new")
            .unwrap()
            .expect("the person is in the roster");
        assert_eq!(person.role, Role::Participant);
        assert_eq!(person.membership, Membership::SignedUp);
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: The host cannot add a blocked person
    // A blocked person cannot be added, and the reason names the unblock.
    #[test]
    fn a_blocked_person_is_not_added() {
        let (db, directory) = test_db("blocked-add");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Blocked add".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        let event_id = created.id;
        swap_engine::blocks::block(
            &db,
            &swap_engine::blocks::BlockRequest {
                event_id: Some(&event_id),
                user_id: "u-blocked",
                display_name: "Noor",
                every_event: true,
                hide_credit: false,
                note: "",
            },
            500,
        )
        .unwrap();
        let check = add_person_check(&db, "u-blocked", "Noor", "UTC", 501).unwrap();
        assert!(!check.allowed);
        assert!(check.reason.unwrap().contains("Unblock them"));
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: The host adds a seed for a signed-up person
    // A host seed upgrades an existing signed-up person instead of creating a
    // duplicate row.
    #[test]
    fn a_host_seed_upgrades_a_signed_up_person() {
        let (db, directory) = test_db("draft-seed-upgrade");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Seed upgrade".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        let event_id = created.id;
        add_person(&db, "u-new", "Mira", "Europe/Stockholm", 500).unwrap();
        let store = swap_files::BlobStore::new(directory.join("blobs"));
        let outcome = swap_engine::add_seeded_person_as(
            &db,
            &store,
            &swap_engine::PassthroughPreparer,
            &swap_engine::JoinRequest {
                event_id: &event_id,
                user_id: "u-new",
                display_name: "Mira",
                timezone: "Europe/Stockholm",
                max_handoffs: 2,
                filename: "seed.it",
                bytes: b"IMPMupgraded-seed",
            },
            501,
        )
        .unwrap();
        let person = ParticipantRepo::get(db.conn(), &event_id, "u-new")
            .unwrap()
            .expect("the person stays in the roster");
        assert_eq!(person.membership, Membership::Seeded);
        assert!(
            TrackRepo::get(db.conn(), &event_id, &outcome.track_code)
                .unwrap()
                .is_some()
        );
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: The host cannot add a person who is in another open event
    #[test]
    fn a_person_in_another_open_event_is_refused() {
        let (db, directory) = test_db("other-open-event");
        let first = create_host_event(
            &db,
            EventDraftDto {
                name: "First".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        add_person(&db, "u-busy", "Mira", "UTC", 500).unwrap();
        let second = create_host_event(
            &db,
            EventDraftDto {
                name: "Second".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        assert_ne!(first.id, second.id);
        let check = add_person_check(&db, "u-busy", "Mira", "UTC", 501).unwrap();
        assert!(!check.allowed);
        assert!(check.reason.unwrap().contains("another open event"));
        fs::remove_dir_all(directory).unwrap();
    }

    // A host seed keeps the person's timezone and readiness.
    #[test]
    fn a_host_seed_keeps_the_signed_up_state() {
        let (db, directory) = test_db("draft-seed-state");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Seed state".to_string(),
                rounds: Some(2),
                ..default_draft()
            },
        )
        .unwrap();
        let event_id = created.id;
        add_person(&db, "u-new", "Mira", "America/New_York", 500).unwrap();
        let mut person = ParticipantRepo::get(db.conn(), &event_id, "u-new")
            .unwrap()
            .unwrap();
        person.readiness = swap_core::Readiness::Paused;
        ParticipantRepo::upsert(db.conn(), &person).unwrap();
        let store = swap_files::BlobStore::new(directory.join("blobs"));
        swap_engine::add_seeded_person_as(
            &db,
            &store,
            &swap_engine::PassthroughPreparer,
            &swap_engine::JoinRequest {
                event_id: &event_id,
                user_id: "u-new",
                display_name: "Mira",
                timezone: "UTC",
                max_handoffs: 2,
                filename: "seed.it",
                bytes: b"IMPMstate-seed",
            },
            501,
        )
        .unwrap();
        let person = ParticipantRepo::get(db.conn(), &event_id, "u-new")
            .unwrap()
            .unwrap();
        assert_eq!(person.timezone, "America/New_York");
        assert_eq!(person.readiness, swap_core::Readiness::Paused);
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: The host adds a person after joining closes
    // A strict plan adds a seedless person as a fill-in, never as a planned
    // participant with no track.
    #[test]
    fn a_strict_plan_adds_a_seedless_person_as_a_fill_in() {
        let (db, _directory, _event_id) = running_event("add-person-strict", "Strict");
        let check = add_person_check(&db, "u-new", "Mira", "Europe/Stockholm", now_secs()).unwrap();
        assert!(check.allowed, "{:?}", check.reason);
        assert!(check.fill_in);
        assert_eq!(check.start_round, 2);
        add_person(&db, "u-new", "Mira", "Europe/Stockholm", now_secs()).unwrap();
        let event = current_event(&db).unwrap().unwrap();
        let person = ParticipantRepo::get(db.conn(), &event.id, "u-new")
            .unwrap()
            .expect("the person is in the roster");
        assert_eq!(person.role, Role::FillIn);
    }

    // TODO(scenario): map "A new person joins the next round and the draft is set aside" after approval.
    #[test]
    fn a_flexible_plan_accepts_a_new_person_from_the_next_round() {
        let (db, _directory, _event_id) = running_event("add-person-flexible", "Flexible");
        let check = add_person_check(&db, "u-new", "Mira", "Europe/Stockholm", now_secs()).unwrap();
        assert!(check.allowed, "{:?}", check.reason);
        assert_eq!(check.start_round, 2);
        add_person(&db, "u-new", "Mira", "Europe/Stockholm", now_secs()).unwrap();
        let event = current_event(&db).unwrap().unwrap();
        let person = ParticipantRepo::get(db.conn(), &event.id, "u-new")
            .unwrap()
            .expect("the person is in the roster");
        assert_eq!(person.role, Role::FillIn);
        assert_eq!(person.membership, Membership::Active);
        // A fill-in is not a plan cell, so the draft plan stays.
        assert!(PlanRepo::latest(db.conn(), &event.id).unwrap().is_some());
        let actions: Vec<String> = AuditRepo::list_for_event(db.conn(), &event.id)
            .unwrap()
            .into_iter()
            .map(|entry| entry.action)
            .collect();
        assert!(actions.contains(&"Participant added".to_string()));
    }

    // TODO(scenario): map "An active event adds a fill-in for the next round" after approval.
    #[test]
    fn an_active_event_adds_a_fill_in_for_the_next_round() {
        let (db, _directory, event_id) = running_event("add-person-active", "Strict");
        let now = now_secs();
        swap_engine::start_event(&db, &event_id, now).unwrap();
        open_round(&db, &event_id, 0, now + 1).unwrap();
        let check = add_person_check(&db, "u-new", "Mira", "Europe/Stockholm", now + 2).unwrap();
        assert!(check.allowed, "{:?}", check.reason);
        assert!(check.fill_in);
        assert_eq!(check.start_round, 2);
        add_person(&db, "u-new", "Mira", "Europe/Stockholm", now + 2).unwrap();
        let person = ParticipantRepo::get(db.conn(), &event_id, "u-new")
            .unwrap()
            .expect("the person is in the roster");
        assert_eq!(person.role, Role::FillIn);
        assert_eq!(person.membership, Membership::Active);
        // The locked plan does not change.
        assert!(PlanRepo::latest(db.conn(), &event_id).unwrap().is_some());
    }

    // TODO(scenario): map "A nudge is one DM for one turn and the audit records it" after approval.
    #[test]
    fn a_nudge_is_recorded_and_rate_limited() {
        let (db, _directory, event_id) = running_event("nudge", "Flexible");
        let now = now_secs();
        swap_engine::start_event(&db, &event_id, now).unwrap();
        let opened = open_round(&db, &event_id, 0, now + 1).unwrap();
        assert!(opened.offers > 0);
        let assignment = AssignmentRepo::list_active(db.conn(), &event_id)
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        // An offer is not a turn yet: the person must claim it first.
        AssignmentRepo::update_status(
            db.conn(),
            &assignment.id,
            AssignmentStatus::Claimed,
            now + 1,
        )
        .unwrap();
        let holder = ParticipantRepo::get(db.conn(), &event_id, &assignment.participant_id)
            .unwrap()
            .unwrap();
        let before = people_data(&db).unwrap();
        let row = before
            .rows
            .iter()
            .find(|row| row.id == holder.user_id)
            .unwrap();
        assert!(row.nudge.allowed, "{:?}", row.nudge.reason);

        let sent = swap_engine::nudge(&db, &event_id, &holder.user_id, now + 2).unwrap();
        assert!(sent.sent);
        let after = people_data(&db).unwrap();
        let row = after
            .rows
            .iter()
            .find(|row| row.id == holder.user_id)
            .unwrap();
        assert!(!row.nudge.allowed);
        assert_eq!(
            row.nudge.reason.as_deref(),
            Some(swap_engine::mid_event::NUDGE_RECENT)
        );
        // A second press inside the window sends nothing.
        let again = swap_engine::nudge(&db, &event_id, &holder.user_id, now + 3).unwrap();
        assert!(!again.sent);
        let pending = swap_db::DeliveryRepo::pending(db.conn(), 10).unwrap();
        assert_eq!(
            pending
                .iter()
                .filter(|row| { String::from_utf8_lossy(&row.payload).contains("A nudge for ") })
                .count(),
            1
        );
        let audits: Vec<_> = AuditRepo::list_for_event(db.conn(), &event_id)
            .unwrap()
            .into_iter()
            .filter(|entry| entry.action == "Nudge sent")
            .collect();
        assert_eq!(audits.len(), 1);
    }
}
