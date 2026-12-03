//! The planner: the plan view, plan generation, group repair, queue waves, and plan edits.

use serde::Serialize;
use swap_core::{EventState, Membership, Role, RoundStatus};
use swap_db::{AssignmentRepo, Db, EventRecord, ParticipantRepo, PlanRepo, RoundRepo, TrackRepo};
use swap_engine::{
    EngineError, EventSettings, Mode, dispatch_queue_wave, edit_plan_assignment, fill_in_available,
    generate_schedule, plan_edit_candidates, repair_group_schedule,
};
use tauri::{AppHandle, Manager};

use super::{
    GraphDto, GraphEdgeDto, MatrixTrackDto, PlanBlockDto, PlanCellDto, PlanDataDto,
    PlanEditCandidateDto, PlannerGroupDto, PlannerPhaseDto, PlannerWarningDto, SeedOwnerDto,
    action_error, assignment_state_label, current_event, now_secs, open_db, open_db_read,
    seed_label, summary, total_rounds, track_owners,
};

#[tauri::command]
pub async fn host_plan(app: AppHandle) -> Result<PlanDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        plan_data(&db)
    })
    .await
}

pub(super) fn plan_data(db: &Db) -> Result<PlanDataDto, String> {
    let Some(event) = current_event(db)? else {
        return Ok(PlanDataDto {
            status: "No event".to_string(),
            event: None,
            version: 0,
            exchange_rounds: 0,
            total_rounds: 0,
            gaps: 0,
            handoff_policy: "Strict".to_string(),
            open_schedule: false,
            tracks: 0,
            participants: 0,
            committed: false,
            matrix: Vec::new(),
            seed_owners: Vec::new(),
            graph: GraphDto {
                round: 0,
                edges: Vec::new(),
            },
            groups: Vec::new(),
            phases: Vec::new(),
            warnings: Vec::new(),
            lock_check: None,
        });
    };
    let summary = summary(db, &event)?;
    let event_settings: EventSettings =
        serde_json::from_str(&event.settings_json).unwrap_or_default();
    let Some(plan) = PlanRepo::latest(db.conn(), &event.id).map_err(|error| error.to_string())?
    else {
        return Ok(PlanDataDto {
            status: "No plan".to_string(),
            event: Some(summary),
            version: 0,
            exchange_rounds: event_rounds(db, &event)?,
            total_rounds: total_rounds(db, &event)?,
            gaps: 0,
            handoff_policy: event_settings
                .handoff_policy
                .clone()
                .unwrap_or_else(|| "Strict".to_string()),
            open_schedule: event_settings.schedule_visibility.as_deref() == Some("Open"),
            tracks: TrackRepo::list_for_event(db.conn(), &event.id)
                .map_err(|error| error.to_string())?
                .len(),
            participants: active_seeders(
                &ParticipantRepo::list_for_event(db.conn(), &event.id)
                    .map_err(|error| error.to_string())?,
            ),
            committed: false,
            matrix: Vec::new(),
            seed_owners: Vec::new(),
            graph: GraphDto {
                round: 0,
                edges: Vec::new(),
            },
            groups: Vec::new(),
            phases: Vec::new(),
            warnings: Vec::new(),
            lock_check: None,
        });
    };
    let assignments = PlanRepo::list_assignments(db.conn(), &event.id, plan.version)
        .map_err(|error| error.to_string())?;
    let participants =
        ParticipantRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let name_for = |user_id: &str| {
        participants
            .iter()
            .find(|participant| participant.user_id == user_id)
            .map(|participant| participant.display_name.clone())
            .unwrap_or_else(|| user_id.to_string())
    };
    let tracks =
        TrackRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let settings: EventSettings = if plan.settings_json.trim() == "{}" {
        serde_json::from_str(&event.settings_json).unwrap_or_default()
    } else {
        serde_json::from_str(&plan.settings_json).unwrap_or_default()
    };
    let (groups, group_of) = planner_groups(&settings, &participants, &tracks);
    let mut warnings = planner_group_warnings(&settings, &participants, plan.rounds);
    let phases = planner_phases(&settings, &assignments, &tracks, &group_of, plan.rounds);
    let fallback: Vec<u32> = phases
        .iter()
        .filter(|phase| phase.global_pool)
        .map(|phase| phase.index + 1)
        .collect();
    if let (Some(first), Some(last)) = (fallback.first(), fallback.last()) {
        let label = if first == last {
            format!("Phase {first}")
        } else {
            format!("Phases {first}–{last}")
        };
        let detail = if first == last {
            "The plan could not fill this phase inside the seed groups. It uses tracks from every group. No person gets the same track twice.".to_string()
        } else {
            "The plan could not fill these phases inside the seed groups. It uses tracks from every group. No person gets the same track twice.".to_string()
        };
        warnings.push(PlannerWarningDto {
            id: "group-fallback".to_string(),
            severity: "warn".to_string(),
            title: format!("{label} used tracks from every group"),
            detail,
        });
    }
    let group_for = |owner_id: &str| {
        group_of
            .get(owner_id)
            .cloned()
            .unwrap_or_else(|| "—".to_string())
    };
    let live_assignments =
        AssignmentRepo::list_for_event(db.conn(), &event.id).map_err(|error| error.to_string())?;
    let open_round = matches!(event.state, EventState::Active | EventState::Paused)
        && RoundRepo::get(db.conn(), &event.id, summary.round)
            .ok()
            .flatten()
            .is_some_and(|round| round.status == RoundStatus::Open && round.deadline_at.is_some());
    let matrix = tracks
        .iter()
        .map(|track| MatrixTrackDto {
            track_code: track.code.clone(),
            owner_id: track.owner_id.clone(),
            owner_group: group_for(&track.owner_id),
            cells: (0..plan.rounds)
                .map(|round| {
                    let planned = assignments
                        .iter()
                        .find(|assignment| {
                            assignment.round == round && assignment.track_code == track.code
                        })
                        .map(|assignment| assignment.participant_id.as_str())
                        .unwrap_or("");
                    let latest_holder = live_assignments
                        .iter()
                        .filter(|assignment| {
                            assignment.round == round
                                && assignment.track_code == track.code
                                && assignment.participant_id == planned
                        })
                        .max_by_key(|assignment| (assignment.offered_at, assignment.created_at));
                    let assignment_state = latest_holder
                        .map(|assignment| assignment_state_label(assignment.status).to_string());
                    // Only the open round can take a fill-in now. The engine
                    // owns the stranded and active-holder gates.
                    let available = open_round
                        && round + 2 == summary.round
                        && fill_in_available(db, &event.id, &track.code, round + 2)
                            .unwrap_or(false);
                    PlanCellDto {
                        round,
                        track_code: track.code.clone(),
                        participant_id: planned.to_string(),
                        participant_name: name_for(planned),
                        assignment_state,
                        fill_in_available: available,
                    }
                })
                .collect(),
        })
        .collect();
    // The graph shows the round that is open now, or the first exchange round
    // before the event starts. A host in Round 3 saw "Round 2 graph" before.
    let graph_round = summary
        .round
        .checked_sub(2)
        .filter(|round| *round < plan.rounds)
        .unwrap_or(0);
    let edges = assignments
        .iter()
        .filter(|assignment| assignment.round == graph_round)
        .map(|assignment| GraphEdgeDto {
            track_code: assignment.track_code.clone(),
            participant_name: name_for(&assignment.participant_id),
        })
        .collect();
    let committed = matches!(
        event.state,
        EventState::Active | EventState::Paused | EventState::Reveal | EventState::Archived
    );
    let settings: EventSettings = serde_json::from_str(&event.settings_json).unwrap_or_default();
    let seed_owners = tracks
        .iter()
        .map(|track| SeedOwnerDto {
            track_code: track.code.clone(),
            owner_id: track.owner_id.clone(),
            owner_name: participants
                .iter()
                .find(|participant| participant.user_id == track.owner_id)
                .map(|participant| participant.display_name.clone())
                .unwrap_or_else(|| track.owner_id.clone()),
        })
        .collect();
    Ok(PlanDataDto {
        status: if committed { "Committed" } else { "Draft" }.to_string(),
        event: Some(summary),
        version: plan.version,
        exchange_rounds: plan.rounds,
        total_rounds: swap_engine::counts::total_rounds(
            Some(plan.rounds),
            true,
            tracks.len(),
            event_settings.rounds,
        ),
        gaps: plan_gaps(plan.rounds, tracks.len(), assignments.len()),
        handoff_policy: settings
            .handoff_policy
            .clone()
            .unwrap_or_else(|| "Strict".to_string()),
        open_schedule: settings.schedule_visibility.as_deref() == Some("Open"),
        tracks: tracks.len(),
        participants: active_seeders(&participants),
        committed,
        matrix,
        seed_owners,
        graph: GraphDto {
            round: graph_round,
            edges,
        },
        groups,
        phases,
        warnings,
        lock_check: if committed {
            None
        } else {
            swap_engine::plan_lock_check(db, &event.id)
                .map_err(|error| error.to_string())?
                .map(PlanBlockDto::from)
        },
    })
}

/// A deterministic planning heuristic for the host. It estimates coverage,
/// reach, balance, and variety. It does not predict edits or quality.
fn planner_groups(
    settings: &EventSettings,
    participants: &[swap_db::ParticipantRecord],
    tracks: &[swap_db::TrackRecord],
) -> (
    Vec<PlannerGroupDto>,
    std::collections::BTreeMap<String, String>,
) {
    let count = settings.group_count.unwrap_or(1) as usize;
    if settings.mode != Mode::Classic || count <= 1 {
        return (Vec::new(), std::collections::BTreeMap::new());
    }
    let mut active: Vec<&swap_db::ParticipantRecord> = participants
        .iter()
        .filter(|participant| {
            participant.membership == Membership::Active
                && participant.role == Role::Participant
                && participant.readiness == swap_core::Readiness::Ready
        })
        .collect();
    active.sort_by(|left, right| {
        left.display_name
            .cmp(&right.display_name)
            .then_with(|| left.user_id.cmp(&right.user_id))
    });
    if active.is_empty() {
        return (Vec::new(), std::collections::BTreeMap::new());
    }
    let count = count.min(active.len());
    let sizes =
        swap_core::group_sizes(active.len(), count as u32, settings.group_size.unwrap_or(0));
    if sizes.len() <= 1 {
        return (Vec::new(), std::collections::BTreeMap::new());
    }
    let mut groups = Vec::new();
    let mut group_of = std::collections::BTreeMap::new();
    let mut start = 0;
    for (index, group_size) in sizes.iter().enumerate() {
        let end = start + *group_size as usize;
        let members = &active[start..end];
        start = end;
        let name = group_name(index);
        let mut track_codes: Vec<String> = tracks
            .iter()
            .filter(|track| {
                members
                    .iter()
                    .any(|participant| participant.user_id == track.owner_id)
            })
            .map(|track| track.code.clone())
            .collect();
        track_codes.sort();
        let owned = track_codes.len();
        for participant in members {
            group_of.insert(participant.user_id.clone(), name.clone());
        }
        groups.push(PlannerGroupDto {
            name,
            size: members.len(),
            tracks: owned,
            track_codes,
            participants: members
                .iter()
                .map(|participant| participant.display_name.clone())
                .collect(),
        });
    }
    (groups, group_of)
}

/// Empty cells in the plan: every exchange round has one cell per track.
fn plan_gaps(rounds: u32, tracks: usize, assignments: usize) -> u32 {
    swap_engine::counts::plan_gaps(rounds, tracks, assignments)
}

/// Active participants who own a seed. Fill-ins and leavers do not count.
pub(super) fn active_seeders(participants: &[swap_db::ParticipantRecord]) -> usize {
    participants
        .iter()
        .filter(|participant| {
            participant.role == Role::Participant
                && matches!(
                    participant.membership,
                    Membership::Seeded | Membership::Active
                )
        })
        .count()
}

fn group_name(index: usize) -> String {
    char::from(b'A' + (index % 26) as u8).to_string()
}

fn planner_group_warnings(
    settings: &EventSettings,
    participants: &[swap_db::ParticipantRecord],
    rounds: u32,
) -> Vec<PlannerWarningDto> {
    if settings.mode != Mode::Classic
        || matches!(settings.group_mode.as_deref(), Some("Single group"))
    {
        return Vec::new();
    }
    let active = participants
        .iter()
        .filter(|participant| {
            participant.membership == Membership::Active
                && participant.role == Role::Participant
                && participant.readiness == swap_core::Readiness::Ready
        })
        .count();
    if active == 0 {
        return Vec::new();
    }
    let count = settings
        .group_count
        .unwrap_or(1)
        .clamp(1, swap_core::MAX_GROUP_COUNT);
    let size = settings.group_size.unwrap_or(0);
    let sizes = swap_core::group_sizes(active, count, size);
    // D-118: groups swap every K rounds only.
    swap_core::group_warnings(&sizes, rounds)
        .into_iter()
        .map(|warning| match warning {
            swap_core::GroupWarning::Small { size } => PlannerWarningDto {
                id: "group-size-small".to_string(),
                severity: "info".to_string(),
                title: "Group size is below the soft minimum".to_string(),
                detail: format!(
                    "The smallest group has {size} people. The soft minimum is 5. The host can continue."
                ),
            },
            swap_core::GroupWarning::Large { size } => PlannerWarningDto {
                id: "group-size-large".to_string(),
                severity: "info".to_string(),
                title: "Group size is above the soft maximum".to_string(),
                detail: format!(
                    "The largest group has {size} people. The soft maximum is 12. The host can continue."
                ),
            },
            swap_core::GroupWarning::Unequal { smallest, largest } => PlannerWarningDto {
                id: "group-size-unequal".to_string(),
                severity: "info".to_string(),
                title: "Groups are unequal".to_string(),
                detail: format!("The groups have {smallest} and {largest} people."),
            },
            swap_core::GroupWarning::Cadence { phases } => PlannerWarningDto {
                id: "group-cadence".to_string(),
                severity: "info".to_string(),
                title: "The swap cadence is outside the target".to_string(),
                detail: format!(
                    "The default cadence gives {phases} phases. The target is 3 to 5 phases. The host can continue."
                ),
            },
        })
        .collect()
}

fn planner_phases(
    settings: &EventSettings,
    assignments: &[swap_db::PlanAssignmentRecord],
    tracks: &[swap_db::TrackRecord],
    group_of: &std::collections::BTreeMap<String, String>,
    rounds: u32,
) -> Vec<PlannerPhaseDto> {
    if settings.mode != Mode::Classic || rounds == 0 {
        return Vec::new();
    }
    let mut sizes: std::collections::BTreeMap<&str, u32> = std::collections::BTreeMap::new();
    for group in group_of.values() {
        *sizes.entry(group.as_str()).or_default() += 1;
    }
    let group_count = sizes.len();
    if group_count <= 1 {
        return Vec::new();
    }
    let largest = sizes.values().copied().max().unwrap_or(1);
    let _ = largest;
    // D-118: groups swap every K rounds only.
    let cadence = swap_core::default_cadence(rounds);
    if cadence == 0 {
        return Vec::new();
    }
    let group_index = |name: &str| -> Option<usize> {
        name.as_bytes().first().map(|byte| (byte - b'A') as usize)
    };
    let owners: std::collections::BTreeMap<&str, &str> = tracks
        .iter()
        .map(|track| (track.code.as_str(), track.owner_id.as_str()))
        .collect();
    let phase_count = rounds.div_ceil(cadence);
    (0..phase_count)
        .map(|phase| {
            let start_round = phase * cadence;
            let phase_rounds = cadence.min(rounds - start_round);
            let mut global_pool = false;
            for assignment in assignments.iter().filter(|assignment| {
                assignment.round >= start_round && assignment.round < start_round + phase_rounds
            }) {
                let Some(person_group) = group_of
                    .get(&assignment.participant_id)
                    .and_then(|name| group_index(name))
                else {
                    continue;
                };
                let Some(owner) = owners.get(assignment.track_code.as_str()) else {
                    continue;
                };
                let Some(track_group) = group_of.get(*owner).and_then(|name| group_index(name))
                else {
                    continue;
                };
                let expected =
                    (track_group + group_count - (phase as usize % group_count)) % group_count;
                if person_group != expected {
                    global_pool = true;
                    break;
                }
            }
            PlannerPhaseDto {
                index: phase,
                start_round,
                rounds: phase_rounds,
                global_pool,
            }
        })
        .collect()
}

fn event_rounds(db: &Db, event: &EventRecord) -> Result<u32, String> {
    let settings: EventSettings = serde_json::from_str(&event.settings_json).unwrap_or_default();
    if let Some(plan) = PlanRepo::latest(db.conn(), &event.id).map_err(|error| error.to_string())? {
        return Ok(plan.rounds);
    }
    let seeds = TrackRepo::list_for_event(db.conn(), &event.id)
        .map_err(|error| error.to_string())?
        .len() as u32;
    Ok(live_exchange_rounds(seeds, settings.rounds))
}

/// The live exchange length before a plan exists. N seeds allow at most
/// N - 1 exchange rounds (no repeat, no own track). A host cap above that is
/// not a plan; the UI warns about it from `exchange_cap`.
fn live_exchange_rounds(seeds: u32, cap: Option<u32>) -> u32 {
    swap_engine::counts::exchange_rounds(None, seeds as usize, cap)
}

#[tauri::command]
pub async fn host_generate_plan(app: AppHandle) -> Result<PlanDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        generate_host_plan(&db)
    })
    .await
}

#[tauri::command]
pub async fn host_repair_groups(app: AppHandle) -> Result<PlanDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        repair_host_groups(&db)
    })
    .await
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueWaveDto {
    offers: usize,
}

#[tauri::command]
pub async fn host_queue_dispatch(app: AppHandle) -> Result<QueueWaveDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let result = dispatch_host_queue_wave(&db);
        if result.as_ref().is_ok_and(|wave| wave.offers > 0) {
            #[cfg(feature = "live")]
            app.state::<crate::live_runtime::LiveRuntime>().wake();
        }
        result
    })
    .await
}

pub(super) fn dispatch_host_queue_wave(db: &Db) -> Result<QueueWaveDto, String> {
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    let now = now_secs();
    let outcome = dispatch_queue_wave(db, &event.id, now).map_err(|error| error.to_string())?;
    Ok(QueueWaveDto {
        offers: outcome.offers,
    })
}

pub(super) fn repair_host_groups(db: &Db) -> Result<PlanDataDto, String> {
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    let now = now_secs();
    // The engine writes the plan and the "Groups repaired" audit entry in one
    // transaction.
    repair_group_schedule(db, &event.id, now).map_err(action_error)?;
    plan_data(db)
}

pub(super) fn generate_host_plan(db: &Db) -> Result<PlanDataDto, String> {
    let event = current_event(db)?.ok_or_else(|| "there is no event".to_string())?;
    let now = now_secs();
    if event.state == EventState::Signup {
        return Err("Close joining before you generate the schedule.".to_string());
    }
    generate_schedule(db, &event.id, now).map_err(|error| match error {
        EngineError::Db(_) => action_error(error),
        other => plan_error_copy(&other),
    })?;
    plan_data(db)
}

/// Host copy for a plan the engine refuses: what is wrong and the next step.
/// Engine messages name internals: the old cap name and the command name.
fn plan_error_copy(error: &EngineError) -> String {
    match error {
        EngineError::InsufficientHandoffs {
            participant,
            allowed,
            required,
        } => format!(
            "{participant}'s claim cap is {allowed}, but full coverage needs {required} turns from everyone. Raise {participant}'s claim cap in Participants, or set Participation to \"Each person edits up to their claim cap\" in Event setup."
        ),
        other => other.to_string(),
    }
}

#[tauri::command]
pub async fn host_plan_edit_candidates(
    app: AppHandle,
    round: u32,
    track_code: String,
) -> Result<Vec<PlanEditCandidateDto>, String> {
    crate::off_main_thread(move || {
        let db = open_db_read(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        plan_edit_candidates(&db, &event.id, round, &track_code)
            .map(|candidates| {
                candidates
                    .into_iter()
                    .map(|candidate| PlanEditCandidateDto {
                        participant_id: candidate.participant_id,
                        participant_name: candidate.participant_name,
                        current_track: candidate.current_track,
                    })
                    .collect()
            })
            .map_err(|error| friendly_plan_error(&db, &event.id, error))
    })
    .await
}

#[tauri::command]
pub async fn host_edit_plan_assignment(
    app: AppHandle,
    round: u32,
    track_code: String,
    participant_id: String,
    expected_version: u32,
) -> Result<PlanDataDto, String> {
    crate::off_main_thread(move || {
        let db = open_db(&app)?;
        let event = current_event(&db)?.ok_or_else(|| "there is no event".to_string())?;
        edit_plan_assignment(
            &db,
            &event.id,
            round,
            &track_code,
            &participant_id,
            expected_version,
            now_secs(),
        )
        .map_err(|error| friendly_plan_error(&db, &event.id, error))?;
        plan_data(&db)
    })
    .await
}

pub(super) fn friendly_plan_error(db: &Db, event_id: &str, error: EngineError) -> String {
    let name = |user_id: &str| {
        ParticipantRepo::get(db.conn(), event_id, user_id)
            .ok()
            .flatten()
            .map(|participant| participant.display_name)
            .unwrap_or_else(|| user_id.to_string())
    };
    match error {
        EngineError::PlanOwnTrack { participant, .. } => {
            format!(
                "{} seeded this track. Choose another person.",
                name(&participant)
            )
        }
        EngineError::PlanRepeat { participant, track } => format!(
            "{} already worked on {} in another round. Choose another person.",
            name(&participant),
            seed_label(&track_owners(db, event_id), &track)
        ),
        EngineError::PlanParticipantNotInRound => {
            "That person is not active and ready in this round.".to_string()
        }
        EngineError::PlanChanged => {
            "The plan changed. Close this dialog and try again.".to_string()
        }
        EngineError::PlanInvalid(_) => {
            "The plan is incomplete. Replace the draft before you edit it.".to_string()
        }
        EngineError::PlanNoChange => "That person is already editing this track.".to_string(),
        EngineError::PlanCellNotFound { .. } => {
            "That assignment is no longer in the plan. Reload the planner.".to_string()
        }
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::tests::{person, seed_person, seed_track, test_db};
    use crate::host::{
        EventDraftDto, SettingsDto, audit_log, create_host_event, current_event, default_draft,
        lock_host_roster, missing_seed_count, mission_control, now_secs,
        start_host_event_with_channel,
    };
    use std::fs;
    use swap_core::{Membership, Role};
    use swap_db::{AssignmentRepo, AuditRepo};
    use swap_engine::{EngineError, open_round};

    #[test]
    fn a_low_claim_cap_reads_as_a_plain_next_step() {
        let copy = plan_error_copy(&EngineError::InsufficientHandoffs {
            participant: "Kwame".to_string(),
            allowed: 3,
            required: 11,
        });
        assert_eq!(
            copy,
            "Kwame's claim cap is 3, but full coverage needs 11 turns from everyone. Raise Kwame's claim cap in Participants, or set Participation to \"Each person edits up to their claim cap\" in Event setup."
        );
        assert!(!copy.contains("handoff"));
    }

    #[test]
    fn plan_gaps_count_tracks_not_people() {
        // 11 exchange rounds, 12 tracks, 2 fill-ins on the roster: full plan.
        assert_eq!(plan_gaps(11, 12, 132), 0);
        assert_eq!(plan_gaps(11, 12, 130), 2);
    }

    #[test]
    fn fill_in_volunteers_never_need_a_seed() {
        let people = vec![
            person("a", Role::Participant, Membership::Seeded),
            person("b", Role::Participant, Membership::SignedUp),
            person("c", Role::FillIn, Membership::SignedUp),
            person("d", Role::Participant, Membership::Left),
        ];
        let tracks = vec![swap_db::TrackRecord {
            event_id: "e".to_string(),
            code: "SAAAAA".to_string(),
            owner_id: "a".to_string(),
            state: swap_core::TrackState::Seeded,
            created_at: 0,
        }];
        assert_eq!(missing_seed_count(&people, &tracks), 1);
        assert_eq!(active_seeders(&people), 1);
    }

    #[test]
    fn live_exchange_rounds_never_exceed_seeds_minus_one() {
        assert_eq!(live_exchange_rounds(6, None), 5);
        assert_eq!(live_exchange_rounds(6, Some(3)), 3);
        assert_eq!(live_exchange_rounds(6, Some(8)), 5);
        assert_eq!(live_exchange_rounds(1, None), 0);
        assert_eq!(live_exchange_rounds(0, Some(4)), 0);
    }

    #[test]
    fn the_planner_applies_lookup_groups() {
        let (db, directory) = test_db("lookup-groups");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Two Groups".to_string(),
                rounds: Some(9),
                ..default_draft()
            },
        )
        .unwrap();
        for index in 0..10 {
            let id = format!("u-{index:02}");
            let name = format!("Person {index:02}");
            let code = format!("T{index:02}");
            seed_person(&db, &created.id, &id, &name);
            seed_track(&db, &created.id, &code, &id);
        }
        lock_host_roster(&db).unwrap();
        let plan = generate_host_plan(&db).unwrap();
        assert_eq!(plan.groups.len(), 2);
        assert!(plan.groups.iter().all(|group| group.size == 5));
        assert!(plan.groups.iter().all(|group| group.tracks == 5));
        assert_eq!(plan.phases.len(), 5);
        assert!(plan.phases.last().unwrap().global_pool);
        assert!(
            plan.warnings
                .iter()
                .any(|warning| warning.id == "group-fallback" && warning.severity == "warn")
        );
        // MSW-107: a generated group plan passes the independent plan check.
        assert!(plan.lock_check.is_none());

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: Group sizes stay in the soft bounds
    #[test]
    fn a_small_group_produces_a_soft_warning() {
        let (db, directory) = test_db("small-group");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Small Group".to_string(),
                rounds: Some(2),
                group_mode: "Manual".to_string(),
                group_count: 1,
                group_size: 3,
                ..default_draft()
            },
        )
        .unwrap();
        for index in 0..3 {
            let id = format!("u-{index:02}");
            let name = format!("Person {index:02}");
            let code = format!("T{index:02}");
            seed_person(&db, &created.id, &id, &name);
            seed_track(&db, &created.id, &code, &id);
        }
        lock_host_roster(&db).unwrap();
        let plan = generate_host_plan(&db).unwrap();
        let warning = plan
            .warnings
            .iter()
            .find(|warning| warning.id == "group-size-small")
            .expect("the small group warning is present");
        assert_eq!(warning.severity, "info");
        assert!(warning.detail.contains("3"));

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    // scenario: Merge is a repair, not a routine phase
    #[test]
    fn group_repair_merges_the_underfilled_group_and_records_it() {
        let (db, directory) = test_db("group-repair");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Repair Groups".to_string(),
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
            let name = format!("Person {index:02}");
            let code = format!("T{index:02}");
            seed_person(&db, &created.id, &id, &name);
            seed_track(&db, &created.id, &code, &id);
        }
        lock_host_roster(&db).unwrap();
        let before = generate_host_plan(&db).unwrap();
        assert_eq!(before.groups.len(), 3);

        let repaired = repair_host_groups(&db).unwrap();
        assert_eq!(repaired.version, 2);
        assert_eq!(repaired.groups.len(), 2);
        assert!(repaired.groups.iter().all(|group| group.size == 5));

        let entries = AuditRepo::list_for_event(db.conn(), &created.id).unwrap();
        let entry = entries
            .iter()
            .find(|entry| entry.action == "Groups repaired")
            .expect("the repair is in the audit log");
        let detail: serde_json::Value = serde_json::from_str(&entry.detail_json).unwrap();
        assert_eq!(detail["from"], serde_json::json!([4, 4, 2]));
        assert_eq!(detail["to"], serde_json::json!([5, 5]));

        assert_eq!(
            repair_host_groups(&db).unwrap_err(),
            "the groups do not need repair"
        );

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn queue_start_and_dispatch_write_offers() {
        let (db, directory) = test_db("queue-dispatch");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Queue Batch".to_string(),
                mode: "Queue".to_string(),
                rounds: Some(3),
                ..default_draft()
            },
        )
        .unwrap();
        for index in 0..4 {
            let id = format!("u-{index:02}");
            let name = format!("Person {index:02}");
            let code = format!("T{index:02}");
            seed_person(&db, &created.id, &id, &name);
            seed_track(&db, &created.id, &code, &id);
        }
        lock_host_roster(&db).unwrap();
        start_host_event_with_channel(&db, None, false).unwrap();
        // The start dispatches the first wave (MSW-279).
        let active = AssignmentRepo::list_active(db.conn(), &created.id).unwrap();
        assert_eq!(active.len(), 4, "the start offers one track per person");
        let entries = AuditRepo::list_for_event(db.conn(), &created.id).unwrap();
        assert!(
            entries
                .iter()
                .any(|entry| entry.action == "Async batch sent")
        );
        assert!(entries.iter().any(|entry| entry.action == "Event started"
            && entry.detail_json.contains("\"mode\":\"async\"")));
        // A second wave finds every track held and sends nothing.
        let wave = dispatch_host_queue_wave(&db).unwrap();
        assert_eq!(wave.offers, 0);

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_planner_generates_a_real_schedule_from_seeded_tracks() {
        let (db, directory) = test_db("generate-plan");
        let created = create_host_event(
            &db,
            EventDraftDto {
                name: "Three Seeds".to_string(),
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
        let plan = generate_host_plan(&db).unwrap();
        assert_eq!(plan.status, "Draft");
        assert_eq!(plan.matrix.len(), 3);
        assert_eq!(plan.exchange_rounds, 2);
        assert!(plan.matrix.iter().all(|track| track.cells.len() == 2));
        assert!(
            plan.matrix
                .iter()
                .flat_map(|track| track.cells.iter())
                .all(|cell| !cell.participant_id.is_empty())
        );
        for round in 0..plan.exchange_rounds {
            let mut people: Vec<&str> = plan
                .matrix
                .iter()
                .flat_map(|track| track.cells.iter())
                .filter(|cell| cell.round == round)
                .map(|cell| cell.participant_id.as_str())
                .collect();
            people.sort_unstable();
            people.dedup();
            assert_eq!(people.len(), 3, "round {round} must use each person once");
        }
        for track in &plan.matrix {
            for cell in &track.cells {
                let owner = match track.track_code.as_str() {
                    "A1" => "u-alice",
                    "B1" => "u-bob",
                    _ => "u-carol",
                };
                assert_ne!(cell.participant_id, owner);
            }
        }

        let entries = audit_log(&db, &SettingsDto::default()).unwrap();
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].action, "Schedule generated");
        assert_eq!(entries[0].subject, "Plan v1");
        // D-116: the stored seed-round actions read as Round 1.
        assert_eq!(entries[1].action, "Round 1 closed and participants fixed");
        assert_eq!(entries[2].action, "Round 1 opened");

        let again = generate_host_plan(&db).unwrap();
        assert_eq!(again.status, "Draft");
        let entries = audit_log(&db, &SettingsDto::default()).unwrap();
        assert_eq!(entries[0].subject, "Plan v2");

        let started = start_host_event_with_channel(&db, None, false).unwrap();
        assert!(started.committed);
        assert_eq!(started.status, "Committed");
        let entries = audit_log(&db, &SettingsDto::default()).unwrap();
        assert_eq!(entries[0].action, "Event started");

        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        assert_eq!(
            mission.next_action.as_ref().unwrap().action_label,
            "Open Round 2"
        );
        assert_eq!(mission.event.as_ref().unwrap().stage, "Active");
        // The seed round is Round 1, complete, so the next round is 2.
        assert_eq!(mission.event.as_ref().unwrap().round, 1);

        let event = current_event(&db).unwrap().unwrap();
        open_round(&db, &event.id, 0, now_secs()).unwrap();
        let mission = mission_control(&db, &SettingsDto::default()).unwrap();
        assert!(mission.next_action.is_none());
        assert_eq!(mission.event.as_ref().unwrap().round, 2);

        drop(db);
        fs::remove_dir_all(directory).unwrap();
    }
}
