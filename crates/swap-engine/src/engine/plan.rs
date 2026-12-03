//! The plan: schedule generation, group repair, plan edits, and the seen checks.

use std::collections::{HashMap, HashSet};

use swap_core::{
    EventState, Membership, ParticipantId, Readiness, Role, Schedule, TrackCode, TrackSpec,
};
use swap_db::{
    AuditRepo, AvailabilityRepo, Connection, Db, EventRepo, ParticipantRecord, ParticipantRepo,
    PlanAssignmentRecord, PlanRecord, PlanRepo, SeenRepo, TrackRecord, TrackRepo,
};

use super::{
    EngineError, begin, commit, load_event, parse_settings, require_state, seed_from_secret,
};
use crate::settings::{EventSettings, Mode, SettingsError};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleOutcome {
    pub version: u32,
    pub rounds: u32,
    pub fallback: bool,
    pub gaps: u32,
    pub assignments: Vec<PlanAssignmentRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupRepairOutcome {
    pub version: u32,
    pub previous_sizes: Vec<u32>,
    pub sizes: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanEditCandidate {
    pub participant_id: String,
    pub participant_name: String,
    pub current_track: String,
}

pub fn generate_schedule(
    db: &Db,
    event_id: &str,
    now: i64,
) -> Result<ScheduleOutcome, EngineError> {
    generate_schedule_internal(
        db,
        event_id,
        now,
        None,
        None,
        ("Schedule generated", serde_json::json!({})),
    )
}

/// Merge or re-split groups before the event starts.
///
/// The repair runs only when the current plan has a group below the soft
/// minimum or a size difference larger than one. A routine plan generation
/// does not merge groups.
pub fn repair_group_schedule(
    db: &Db,
    event_id: &str,
    now: i64,
) -> Result<GroupRepairOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_state(
        &event,
        EventState::ScheduleReview,
        "group repair",
        "schedule review",
    )?;
    let plan = PlanRepo::latest(db.conn(), event_id)?.ok_or(EngineError::NoPlan)?;
    let settings: EventSettings = serde_json::from_str(&plan.settings_json).unwrap_or_default();
    let participants = ParticipantRepo::list_for_event(db.conn(), event_id)?;
    let active = participants
        .iter()
        .filter(|participant| {
            participant.membership == Membership::Active
                && participant.role == Role::Participant
                && participant.readiness == Readiness::Ready
        })
        .count();
    if active == 0 {
        return Err(EngineError::NoParticipants);
    }
    let count = settings
        .group_count
        .unwrap_or(1)
        .clamp(1, swap_core::MAX_GROUP_COUNT);
    let previous_sizes = swap_core::group_sizes(active, count, settings.group_size.unwrap_or(0));
    if previous_sizes.len() <= 1 {
        return Err(EngineError::GroupRepairNotNeeded);
    }
    let smallest = previous_sizes.iter().copied().min().unwrap_or(0);
    let largest = previous_sizes.iter().copied().max().unwrap_or(0);
    if smallest >= swap_core::MIN_GROUP_SIZE && largest.saturating_sub(smallest) <= 1 {
        return Err(EngineError::GroupRepairNotNeeded);
    }
    let next_count = if smallest < swap_core::MIN_GROUP_SIZE {
        count.saturating_sub(1).max(1)
    } else {
        count
    };
    let sizes = swap_core::group_sizes(active, next_count, 0);
    let schedule = generate_schedule_internal(
        db,
        event_id,
        now,
        Some((next_count, 0)),
        Some("group repair"),
        (
            "Groups repaired",
            serde_json::json!({ "from": previous_sizes, "to": sizes }),
        ),
    )?;
    Ok(GroupRepairOutcome {
        version: schedule.version,
        previous_sizes,
        sizes,
    })
}

fn generate_schedule_internal(
    db: &Db,
    event_id: &str,
    now: i64,
    group_override: Option<(u32, u32)>,
    plan_reason: Option<&str>,
    (audit_action, mut audit_detail): (&str, serde_json::Value),
) -> Result<ScheduleOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_state(
        &event,
        EventState::ScheduleReview,
        "schedule generation",
        "schedule review",
    )?;
    if parse_settings(&event)?.mode != Mode::Classic {
        return Err(EngineError::WrongEventState {
            action: "classic scheduling",
            state: event.state,
            expected: "classic mode",
        });
    }
    let settings = parse_settings(&event)?;
    let participants = ParticipantRepo::list_for_event(db.conn(), event_id)?;
    let active: Vec<&ParticipantRecord> = participants
        .iter()
        .filter(|participant| {
            participant.membership == Membership::Active
                && participant.role == Role::Participant
                && participant.readiness == Readiness::Ready
        })
        .collect();
    if active.is_empty() {
        return Err(EngineError::NoParticipants);
    }
    let active_ids: Vec<&str> = active
        .iter()
        .map(|participant| participant.user_id.as_str())
        .collect();
    // D-051: the seed of a person who left or was removed before the roster
    // lock keeps circulating. That track has no owner in the roster.
    let departed_ids: Vec<&str> = participants
        .iter()
        .filter(|participant| {
            matches!(
                participant.membership,
                Membership::Left | Membership::Removed
            ) && participant.role == Role::Participant
        })
        .map(|participant| participant.user_id.as_str())
        .collect();
    let tracks: Vec<TrackRecord> = TrackRepo::list_for_event(db.conn(), event_id)?
        .into_iter()
        .filter(|track| {
            active_ids.contains(&track.owner_id.as_str())
                || departed_ids.contains(&track.owner_id.as_str())
        })
        .collect();
    let free_tracks: Vec<TrackCode> = tracks
        .iter()
        .filter(|track| departed_ids.contains(&track.owner_id.as_str()))
        .map(|track| TrackCode::new(track.code.clone()))
        .collect();
    if tracks.len() - free_tracks.len() != active.len() {
        return Err(EngineError::NoSeededTracks);
    }
    let max_rounds = active.len().saturating_sub(1) as u32;
    if max_rounds == 0 {
        return Err(EngineError::NoRounds);
    }
    let rounds = settings.rounds.unwrap_or(max_rounds);
    if rounds == 0 || rounds > max_rounds {
        return Err(EngineError::Schedule(
            swap_core::ScheduleError::TooManyRounds {
                requested: rounds,
                max: max_rounds,
            },
        ));
    }
    let flexible = settings.handoff_policy.as_deref() == Some("Flexible");
    if !flexible {
        for participant in &active {
            if participant.max_handoffs > 0 && participant.max_handoffs < rounds {
                return Err(EngineError::InsufficientHandoffs {
                    participant: participant.display_name.clone(),
                    allowed: participant.max_handoffs,
                    required: rounds,
                });
            }
        }
    }
    let availability = AvailabilityRepo::list_for_event(db.conn(), event_id)?;
    let mut blocked = HashSet::new();
    let mut cursor = now;
    for index in 0..rounds {
        let duration = if index + 1 == rounds {
            settings.final_round_window_secs
        } else {
            settings.round_window_secs
        };
        let window_start = cursor;
        let window_end = cursor.saturating_add(duration);
        cursor = window_end;
        for participant in &active {
            let away = availability.iter().any(|range| {
                range.participant_id == participant.user_id
                    && range.starts_at < window_end
                    && range.ends_at > window_start
            });
            if away {
                blocked.insert((participant.user_id.clone(), index));
            }
        }
    }
    if !flexible && !blocked.is_empty() {
        return Err(EngineError::AvailabilityBlocksStrict {
            count: blocked.len(),
        });
    }
    let mut settings = settings;
    if let Some((count, size)) = group_override {
        let sizes = swap_core::group_sizes(active.len(), count, size);
        settings.group_count = Some(sizes.len() as u32);
        settings.group_size = Some(sizes.iter().copied().max().unwrap_or(0));
        settings.group_mode = Some("Manual".to_string());
    } else if settings.mode == Mode::Classic {
        match settings.group_mode.as_deref().unwrap_or("Lookup") {
            "Manual" => {
                let count = settings
                    .group_count
                    .unwrap_or(1)
                    .clamp(1, swap_core::MAX_GROUP_COUNT);
                let size = settings.group_size.unwrap_or(0);
                let sizes = swap_core::group_sizes(active.len(), count, size);
                settings.group_count = Some(sizes.len() as u32);
                settings.group_size = Some(sizes.iter().copied().max().unwrap_or(0));
            }
            "Single group" => {
                settings.group_count = Some(1);
                settings.group_size = Some(active.len() as u32);
            }
            _ => {
                let shape = swap_core::suggest_groups(active.len());
                settings.group_count = Some(shape.count);
                settings.group_size = Some(shape.size);
            }
        }
    }

    let people: Vec<ParticipantId> = active
        .iter()
        .map(|participant| ParticipantId::new(participant.user_id.clone()))
        .collect();
    let specs: Vec<TrackSpec> = tracks
        .iter()
        .map(|track| TrackSpec {
            code: TrackCode::new(track.code.clone()),
            owner: ParticipantId::new(track.owner_id.clone()),
        })
        .collect();
    // MSW-267: every pair that the seen ledger holds is a hard planning
    // constraint, exactly like an own track.
    let seen: Vec<(ParticipantId, TrackCode)> = SeenRepo::list_for_event(db.conn(), event_id)?
        .into_iter()
        .map(|pair| {
            (
                ParticipantId::new(pair.participant_id),
                TrackCode::new(pair.track_code),
            )
        })
        .collect();
    let strategy = match settings.scheduler.as_deref() {
        Some(value) => swap_core::ScheduleStrategy::parse(value).ok_or(SettingsError::Scheduler)?,
        None => swap_core::ScheduleStrategy::default(),
    };
    let version = PlanRepo::next_version(db.conn(), event_id)?;
    let round_model = EventRepo::round_model(db.conn(), event_id)?;
    let secret_hex = EventRepo::secret_hex(db.conn(), event_id)?;
    let plan_seed = if round_model == 1 {
        seed_from_secret(secret_hex.as_deref(), version)
    } else {
        event.seed.wrapping_add(u64::from(version - 1))
    };
    let levels = settings.levels();
    let grouped_plan = settings.mode == Mode::Classic
        && (settings.group_count.unwrap_or(1) > 1 || !levels.is_empty());
    if grouped_plan && !free_tracks.is_empty() {
        return Err(EngineError::PlanInvalid(
            "a group plan cannot carry a seed whose owner left; use a single group".to_string(),
        ));
    }
    let (mut assignments, fallback) = if grouped_plan {
        let mut grouped: Vec<&ParticipantRecord> = active.clone();
        grouped.sort_by(|left, right| {
            left.display_name
                .cmp(&right.display_name)
                .then_with(|| left.user_id.cmp(&right.user_id))
        });
        let group_people: Vec<ParticipantId> = grouped
            .iter()
            .map(|participant| ParticipantId::new(participant.user_id.clone()))
            .collect();
        let group_specs: Vec<TrackSpec> = tracks
            .iter()
            .map(|track| TrackSpec {
                code: TrackCode::new(track.code.clone()),
                owner: ParticipantId::new(track.owner_id.clone()),
            })
            .collect();
        let group_sizes = swap_core::group_sizes(
            grouped.len(),
            settings.group_count.unwrap_or(1),
            settings.group_size.unwrap_or(0),
        );
        // D-118: groups swap every K rounds; no other cadence.
        let cadence = swap_core::default_cadence(rounds);
        // MSW-071: a nested shape carries the level conflict before the lock.
        let group_plan = if levels.is_empty() {
            swap_core::group_schedule_with_seen(
                &group_people,
                &group_specs,
                &group_sizes,
                &seen,
                rounds,
                cadence,
                plan_seed,
                settings.rotation(),
            )
        } else {
            swap_core::nested_group_schedule_with_seen(
                &group_people,
                &group_specs,
                &levels,
                &seen,
                rounds,
                cadence,
                plan_seed,
            )
        };
        let group_plan = match group_plan {
            Ok(plan) => plan,
            Err(swap_core::GroupScheduleError::Infeasible { round, .. }) => {
                return Err(infeasible_plan(round, rounds, &active, &tracks, &seen));
            }
            Err(error) => return Err(error.into()),
        };
        let fallback = group_plan.phases.iter().any(|phase| phase.global_pool);
        (group_plan.assignments, fallback)
    } else {
        let schedule = match Schedule::generate_with_seen(
            &people,
            &specs,
            &free_tracks,
            &seen,
            rounds,
            plan_seed,
            strategy,
        ) {
            Ok(schedule) => schedule,
            Err(swap_core::ScheduleError::Infeasible { round }) if free_tracks.is_empty() => {
                return Err(infeasible_plan(round, rounds, &active, &tracks, &seen));
            }
            Err(error) => return Err(error.into()),
        };
        (schedule.assignments, schedule.fallback)
    };

    let mut gaps = 0u32;
    if flexible {
        let caps: HashMap<String, u32> = active
            .iter()
            .map(|participant| {
                (
                    participant.user_id.clone(),
                    if participant.max_handoffs == 0 {
                        rounds
                    } else {
                        participant.max_handoffs.min(rounds)
                    },
                )
            })
            .collect();
        let mut used: HashMap<String, u32> = HashMap::new();
        assignments.retain(|assignment| {
            let used_count = used.entry(assignment.participant.0.clone()).or_insert(0);
            let cap = caps
                .get(&assignment.participant.0)
                .copied()
                .unwrap_or(rounds);
            if *used_count >= cap {
                false
            } else {
                *used_count += 1;
                true
            }
        });
        gaps = crate::counts::plan_gaps(rounds, active.len(), assignments.len());
    }
    if !blocked.is_empty() {
        let before = assignments.len();
        assignments.retain(|assignment| {
            !blocked.contains(&(assignment.participant.0.clone(), assignment.round))
        });
        gaps = gaps.saturating_add((before - assignments.len()) as u32);
    }

    // MSW-267: the last gate. Every planner path ends here, and no plan with a
    // seen pair is stored.
    if let Some(assignment) = assignments
        .iter()
        .find(|assignment| is_seen(&seen, &assignment.participant, &assignment.track))
    {
        return Err(infeasible_plan(
            assignment.round,
            rounds,
            &active,
            &tracks,
            &seen,
        ));
    }

    let settings_json = serde_json::to_string(&settings)?;
    let planned: Vec<PlanAssignmentRecord> = assignments
        .iter()
        .map(|assignment| PlanAssignmentRecord {
            event_id: event_id.to_string(),
            plan_version: version,
            round: assignment.round,
            track_code: assignment.track.0.clone(),
            participant_id: assignment.participant.0.clone(),
        })
        .collect();
    let plan = PlanRecord {
        event_id: event_id.to_string(),
        version,
        seed: plan_seed,
        rounds,
        settings_json,
        committed_at: now,
        reason: plan_reason.map(str::to_string),
    };

    let transaction = begin(db)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if current.state != EventState::ScheduleReview {
        return Err(EngineError::WrongEventState {
            action: "schedule generation",
            state: current.state,
            expected: "schedule review",
        });
    }
    PlanRepo::insert(&transaction, &plan)?;
    for assignment in &planned {
        PlanRepo::insert_assignment(&transaction, assignment)?;
    }
    audit_detail["rounds"] = serde_json::json!(rounds);
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        audit_action,
        Some(&format!("Plan v{version}")),
        &audit_detail.to_string(),
    )?;
    commit(transaction)?;

    Ok(ScheduleOutcome {
        version,
        rounds,
        fallback,
        gaps,
        assignments: planned,
    })
}

type PlanRoster = (
    std::collections::BTreeSet<String>,
    std::collections::BTreeMap<String, String>,
    std::collections::BTreeMap<String, String>,
    std::collections::BTreeSet<String>,
);

pub(super) fn plan_roster(conn: &Connection, event_id: &str) -> Result<PlanRoster, EngineError> {
    let participants = ParticipantRepo::list_for_event(conn, event_id)?;
    let active = participants
        .iter()
        .filter(|participant| {
            participant.membership == Membership::Active
                && participant.role == Role::Participant
                && participant.readiness == Readiness::Ready
        })
        .map(|participant| participant.user_id.clone())
        .collect::<std::collections::BTreeSet<_>>();
    let names = participants
        .iter()
        .map(|participant| {
            (
                participant.user_id.clone(),
                participant.display_name.clone(),
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    // D-051: a person who left or was removed keeps their planned rows as
    // gaps, and their seed keeps circulating. The plan can still name them.
    let departed = participants
        .iter()
        .filter(|participant| {
            matches!(
                participant.membership,
                Membership::Left | Membership::Removed
            )
        })
        .map(|participant| participant.user_id.clone())
        .collect::<std::collections::BTreeSet<_>>();
    let owners = TrackRepo::list_for_event(conn, event_id)?
        .into_iter()
        .map(|track| (track.code, track.owner_id))
        .collect::<std::collections::BTreeMap<_, _>>();
    Ok((active, owners, names, departed))
}

fn swapped_assignments(
    assignments: &[PlanAssignmentRecord],
    round: u32,
    track_code: &str,
    participant_id: &str,
) -> Result<Vec<PlanAssignmentRecord>, EngineError> {
    let target = assignments
        .iter()
        .find(|assignment| assignment.round == round && assignment.track_code == track_code)
        .cloned()
        .ok_or_else(|| EngineError::PlanCellNotFound {
            round,
            track: track_code.to_string(),
        })?;
    if target.participant_id == participant_id {
        return Err(EngineError::PlanNoChange);
    }
    let incoming = assignments
        .iter()
        .find(|assignment| assignment.round == round && assignment.participant_id == participant_id)
        .cloned()
        .ok_or(EngineError::PlanParticipantNotInRound)?;
    let displaced = target.participant_id;
    let mut swapped = assignments.to_vec();
    for assignment in &mut swapped {
        if assignment.round == round
            && assignment.track_code == track_code
            && assignment.participant_id == displaced
        {
            assignment.participant_id = participant_id.to_string();
        } else if assignment.round == round
            && assignment.track_code == incoming.track_code
            && assignment.participant_id == participant_id
        {
            assignment.participant_id = displaced.clone();
        }
    }
    Ok(swapped)
}

/// The planner found no complete round. When the first exchange round has a
/// verified Hall certificate, name its blocking tracks and eligible people
/// (MSW-107); otherwise keep the planner error.
///
/// MSW-267: the certificate counts the seen ledger, so the people it names are
/// the people who can still take the track without a repeat.
fn infeasible_plan(
    round: u32,
    rounds: u32,
    active: &[&ParticipantRecord],
    tracks: &[TrackRecord],
    seen: &[(ParticipantId, TrackCode)],
) -> EngineError {
    let ids = active
        .iter()
        .map(|participant| participant.user_id.clone())
        .collect::<std::collections::BTreeSet<_>>();
    let names = active
        .iter()
        .map(|participant| {
            (
                participant.user_id.clone(),
                participant.display_name.clone(),
            )
        })
        .collect::<std::collections::BTreeMap<_, _>>();
    let owners = tracks
        .iter()
        .map(|track| (track.code.clone(), track.owner_id.clone()))
        .collect::<std::collections::BTreeMap<_, _>>();
    if let Some(block) = seen_conflict(round, rounds, active, tracks, seen) {
        return EngineError::PlanBlocked(block);
    }
    match crate::plan_check::check_before_lock(&crate::plan_check::LockInput {
        assignments: &[],
        rounds: 1,
        active: &ids,
        owners: &owners,
        names: &names,
        departed: &std::collections::BTreeSet::new(),
        allow_gaps: false,
        accept_gaps: false,
        levels: &[],
    }) {
        Err(block) if !block.tracks.is_empty() => EngineError::PlanBlocked(block),
        _ => EngineError::Schedule(swap_core::ScheduleError::Infeasible { round }),
    }
}

fn is_seen(seen: &[(ParticipantId, TrackCode)], person: &ParticipantId, track: &TrackCode) -> bool {
    seen.iter()
        .any(|(other_person, other_track)| other_person == person && other_track == track)
}

/// The smallest conflict that the seen ledger causes (MSW-267).
///
/// A track needs one different holder in each round, and no holder may be the
/// owner or a person who already worked the track. When a track has fewer
/// eligible holders than rounds, the event cannot complete and fewer rounds
/// fix it. Otherwise a Hall set of tracks with too few eligible people names
/// the tracks and the people; a fill-in or a smaller roster fixes it.
fn seen_conflict(
    round: u32,
    rounds: u32,
    active: &[&ParticipantRecord],
    tracks: &[TrackRecord],
    seen: &[(ParticipantId, TrackCode)],
) -> Option<crate::plan_check::PlanBlock> {
    // The classic plan gives one track to each person. With free tracks the
    // shape differs, and this certificate does not apply.
    if seen.is_empty() || active.is_empty() || tracks.len() != active.len() {
        return None;
    }
    let eligible: Vec<Vec<usize>> = tracks
        .iter()
        .map(|track| {
            active
                .iter()
                .enumerate()
                .filter(|(_, participant)| {
                    participant.user_id != track.owner_id
                        && !is_seen(
                            seen,
                            &ParticipantId::new(participant.user_id.clone()),
                            &TrackCode::new(track.code.clone()),
                        )
                })
                .map(|(index, _)| index)
                .collect()
        })
        .collect();
    let name_of = |index: usize| active[index].display_name.clone();
    // D-113: the host names a track by its seed owner, never by its code.
    let label_of = |track: &TrackRecord| {
        active
            .iter()
            .find(|person| person.user_id == track.owner_id)
            .map(|person| crate::copy::possessive_seed(&person.display_name))
            .unwrap_or_else(|| "a track whose seed owner left".to_string())
    };
    // One exchange round needs every track and every person. Hall's theorem
    // names the tracks that can go only to too few people.
    let mut track_of_person: Vec<Option<usize>> = vec![None; active.len()];
    fn augment(
        track: usize,
        eligible: &[Vec<usize>],
        visited: &mut [bool],
        track_of_person: &mut [Option<usize>],
    ) -> bool {
        for &person in &eligible[track] {
            if visited[person] {
                continue;
            }
            visited[person] = true;
            let free = match track_of_person[person] {
                None => true,
                Some(other) => augment(other, eligible, visited, track_of_person),
            };
            if free {
                track_of_person[person] = Some(track);
                return true;
            }
        }
        false
    }
    let mut unmatched = Vec::new();
    for track in 0..tracks.len() {
        let mut visited = vec![false; active.len()];
        if !augment(track, &eligible, &mut visited, &mut track_of_person) {
            unmatched.push(track);
        }
    }
    if unmatched.is_empty() {
        // A track needs one different holder in each round, so a track with
        // fewer eligible holders than rounds can never finish the event. Fewer
        // rounds is the smallest fix.
        for (index, track) in tracks.iter().enumerate() {
            if eligible[index].len() < rounds as usize {
                let mut people: Vec<String> = eligible[index]
                    .iter()
                    .map(|&person| name_of(person))
                    .collect();
                people.sort();
                return Some(crate::plan_check::PlanBlock {
                    round_no: round + 2,
                    reason: format!(
                        "{} needs {rounds} different people, but only {} can still take it. Use fewer rounds or add a fill-in",
                        label_of(track),
                        eligible[index].len()
                    ),
                    tracks: vec![label_of(track)],
                    eligible: people,
                    holes: Vec::new(),
                });
            }
        }
        return None;
    }
    let mut reached_tracks = unmatched;
    let mut reached_people: Vec<usize> = Vec::new();
    let mut next = 0;
    while next < reached_tracks.len() {
        let track = reached_tracks[next];
        next += 1;
        for &person in &eligible[track] {
            if reached_people.contains(&person) {
                continue;
            }
            reached_people.push(person);
            if let Some(other) = track_of_person[person]
                && !reached_tracks.contains(&other)
            {
                reached_tracks.push(other);
            }
        }
    }
    let mut blocking: Vec<String> = reached_tracks
        .iter()
        .map(|&track| label_of(&tracks[track]))
        .collect();
    blocking.sort();
    let mut people: Vec<String> = reached_people
        .iter()
        .map(|&person| name_of(person))
        .collect();
    people.sort();
    let reason = if blocking.len() == 1 {
        format!(
            "{} has too few people who have not worked it. Add a fill-in, remove a person, or use a different claim cap",
            blocking[0]
        )
    } else {
        "the tracks below have too few people who have not worked them. Add a fill-in, remove a person, or use a different claim cap".to_string()
    };
    Some(crate::plan_check::PlanBlock {
        round_no: round + 2,
        reason,
        tracks: blocking,
        eligible: people,
        holes: Vec::new(),
    })
}

pub(super) fn validate_plan_assignments(
    assignments: &[PlanAssignmentRecord],
    rounds: u32,
    active: &std::collections::BTreeSet<String>,
    owners: &std::collections::BTreeMap<String, String>,
    departed: &std::collections::BTreeSet<String>,
    allow_gaps: bool,
) -> Result<(), EngineError> {
    let known = |user_id: &String| active.contains(user_id) || departed.contains(user_id);
    let active_tracks = owners
        .iter()
        .filter(|(_, owner)| active.contains(*owner))
        .map(|(track, _)| track.clone())
        .collect::<std::collections::BTreeSet<_>>();
    if active.is_empty() || active_tracks.is_empty() {
        return Err(EngineError::NoParticipants);
    }
    let mut pairs = std::collections::BTreeSet::new();
    for assignment in assignments {
        let owner = owners
            .get(&assignment.track_code)
            .ok_or_else(|| EngineError::TrackNotFound(assignment.track_code.clone()))?;
        if !known(&assignment.participant_id) {
            return Err(EngineError::PlanInvalid(format!(
                "{} is not active and ready",
                assignment.participant_id
            )));
        }
        if !known(owner) {
            return Err(EngineError::PlanInvalid(format!(
                "track {} belongs to an inactive participant",
                assignment.track_code
            )));
        }
        if owner == &assignment.participant_id {
            return Err(EngineError::PlanOwnTrack {
                participant: assignment.participant_id.clone(),
                track: assignment.track_code.clone(),
            });
        }
        if !pairs.insert((
            assignment.participant_id.clone(),
            assignment.track_code.clone(),
        )) {
            return Err(EngineError::PlanRepeat {
                participant: assignment.participant_id.clone(),
                track: assignment.track_code.clone(),
            });
        }
    }
    if !allow_gaps && !departed.is_empty() {
        // A leave (D-051) leaves gaps and can leave one track more than
        // people. Every active person still works once in each round.
        for round in 0..rounds {
            let people = assignments
                .iter()
                .filter(|assignment| assignment.round == round)
                .map(|assignment| assignment.participant_id.as_str())
                .collect::<Vec<_>>();
            let distinct = people
                .iter()
                .copied()
                .collect::<std::collections::BTreeSet<_>>();
            if distinct.len() != people.len() {
                return Err(EngineError::PlanInvalid(format!(
                    "round {round} gives one person two tracks"
                )));
            }
            if !active
                .iter()
                .all(|person| distinct.contains(person.as_str()))
            {
                return Err(EngineError::PlanInvalid(format!(
                    "round {round} is missing an active person"
                )));
            }
        }
    } else if !allow_gaps {
        for round in 0..rounds {
            let people = assignments
                .iter()
                .filter(|assignment| assignment.round == round)
                .map(|assignment| assignment.participant_id.as_str())
                .collect::<std::collections::BTreeSet<_>>();
            let tracks = assignments
                .iter()
                .filter(|assignment| assignment.round == round)
                .map(|assignment| assignment.track_code.as_str())
                .collect::<std::collections::BTreeSet<_>>();
            if people.len() != active.len() || tracks.len() != active_tracks.len() {
                return Err(EngineError::PlanInvalid(format!(
                    "round {round} does not cover every active person and track"
                )));
            }
            if !active.iter().all(|person| people.contains(person.as_str())) {
                return Err(EngineError::PlanInvalid(format!(
                    "round {round} is missing an active person"
                )));
            }
            if !active_tracks
                .iter()
                .all(|track| tracks.contains(track.as_str()))
            {
                return Err(EngineError::PlanInvalid(format!(
                    "round {round} is missing an active track"
                )));
            }
        }
    }
    Ok(())
}

/// List the people in this round who can take the track without breaking a
/// rule. The list is empty when no single-cell swap is valid.
pub fn plan_edit_candidates(
    db: &Db,
    event_id: &str,
    round: u32,
    track_code: &str,
) -> Result<Vec<PlanEditCandidate>, EngineError> {
    let event = load_event(db, event_id)?;
    require_state(
        &event,
        EventState::ScheduleReview,
        "schedule edit",
        "schedule review",
    )?;
    let plan = PlanRepo::latest(db.conn(), event_id)?.ok_or(EngineError::NoPlan)?;
    if round >= plan.rounds {
        return Err(EngineError::RoundOutOfRange {
            round,
            rounds: plan.rounds,
        });
    }
    let assignments = PlanRepo::list_assignments(db.conn(), event_id, plan.version)?;
    let (active, owners, names, departed) = plan_roster(db.conn(), event_id)?;
    let allow_gaps = parse_settings(&event)?.handoff_policy.as_deref() == Some("Flexible");
    validate_plan_assignments(
        &assignments,
        plan.rounds,
        &active,
        &owners,
        &departed,
        allow_gaps,
    )?;
    let target = assignments
        .iter()
        .find(|assignment| assignment.round == round && assignment.track_code == track_code)
        .ok_or_else(|| EngineError::PlanCellNotFound {
            round,
            track: track_code.to_string(),
        })?;
    let mut candidates = Vec::new();
    for assignment in assignments.iter().filter(|assignment| {
        assignment.round == round && assignment.participant_id != target.participant_id
    }) {
        let swapped =
            swapped_assignments(&assignments, round, track_code, &assignment.participant_id)?;
        if validate_plan_assignments(
            &swapped,
            plan.rounds,
            &active,
            &owners,
            &departed,
            allow_gaps,
        )
        .is_ok()
        {
            candidates.push(PlanEditCandidate {
                participant_id: assignment.participant_id.clone(),
                participant_name: names
                    .get(&assignment.participant_id)
                    .cloned()
                    .unwrap_or_else(|| assignment.participant_id.clone()),
                current_track: assignment.track_code.clone(),
            });
        }
    }
    candidates.sort_by(|left, right| left.participant_name.cmp(&right.participant_name));
    Ok(candidates)
}

/// Change one assignment before the event starts.
///
/// The incoming participant and the current holder swap their tracks in this
/// round. The whole plan is validated and a new plan version with a new
/// commitment is written. The old version stays in the database.
pub fn edit_plan_assignment(
    db: &Db,
    event_id: &str,
    round: u32,
    track_code: &str,
    participant_id: &str,
    expected_version: u32,
    now: i64,
) -> Result<ScheduleOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_state(
        &event,
        EventState::ScheduleReview,
        "schedule edit",
        "schedule review",
    )?;
    let plan = PlanRepo::latest(db.conn(), event_id)?.ok_or(EngineError::NoPlan)?;
    if plan.version != expected_version {
        return Err(EngineError::PlanChanged);
    }
    if round >= plan.rounds {
        return Err(EngineError::RoundOutOfRange {
            round,
            rounds: plan.rounds,
        });
    }
    let assignments = PlanRepo::list_assignments(db.conn(), event_id, plan.version)?;
    let (active, owners, _, departed) = plan_roster(db.conn(), event_id)?;
    let allow_gaps = parse_settings(&event)?.handoff_policy.as_deref() == Some("Flexible");
    validate_plan_assignments(
        &assignments,
        plan.rounds,
        &active,
        &owners,
        &departed,
        allow_gaps,
    )?;
    let target = assignments
        .iter()
        .find(|assignment| assignment.round == round && assignment.track_code == track_code)
        .cloned()
        .ok_or_else(|| EngineError::PlanCellNotFound {
            round,
            track: track_code.to_string(),
        })?;
    let displaced = target.participant_id.clone();
    let mut assignments = swapped_assignments(&assignments, round, track_code, participant_id)?;
    validate_plan_assignments(
        &assignments,
        plan.rounds,
        &active,
        &owners,
        &departed,
        allow_gaps,
    )?;

    let version = plan.version + 1;
    for assignment in &mut assignments {
        assignment.plan_version = version;
    }
    let next = PlanRecord {
        event_id: event_id.to_string(),
        version,
        seed: plan.seed,
        rounds: plan.rounds,
        settings_json: plan.settings_json.clone(),
        committed_at: now,
        reason: Some("manual edit".to_string()),
    };

    let transaction = begin(db)?;
    let current = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if current.state != EventState::ScheduleReview {
        return Err(EngineError::WrongEventState {
            action: "schedule edit",
            state: current.state,
            expected: "schedule review",
        });
    }
    if PlanRepo::latest(&transaction, event_id)?.map(|latest| latest.version) != Some(plan.version)
    {
        return Err(EngineError::PlanChanged);
    }
    PlanRepo::insert(&transaction, &next)?;
    for assignment in &assignments {
        PlanRepo::insert_assignment(&transaction, assignment)?;
    }
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Schedule edited",
        Some(&format!("Plan v{version}")),
        &serde_json::json!({
            "round": round,
            "trackCode": track_code,
            "from": displaced,
            "to": participant_id,
        })
        .to_string(),
    )?;
    commit(transaction)?;

    Ok(ScheduleOutcome {
        version,
        rounds: plan.rounds,
        fallback: false,
        gaps: 0,
        assignments,
    })
}

/// Run the independent plan check on the latest plan without locking it
/// (MSW-107). `None` means that no plan exists or that the check passes. The
/// host planner shows the block before the host tries to lock.
pub fn plan_lock_check(
    db: &Db,
    event_id: &str,
) -> Result<Option<crate::plan_check::PlanBlock>, EngineError> {
    let event = load_event(db, event_id)?;
    let Some(plan) = PlanRepo::latest(db.conn(), event_id)? else {
        return Ok(None);
    };
    let assignments = PlanRepo::list_assignments(db.conn(), event_id, plan.version)?;
    let (active, owners, names, departed) = plan_roster(db.conn(), event_id)?;
    let settings = parse_settings(&event)?;
    let levels = settings.levels();
    Ok(
        crate::plan_check::check_before_lock(&crate::plan_check::LockInput {
            assignments: &assignments,
            rounds: plan.rounds,
            active: &active,
            owners: &owners,
            names: &names,
            departed: &departed,
            allow_gaps: settings.handoff_policy.as_deref() == Some("Flexible"),
            accept_gaps: false,
            levels: &levels,
        })
        .err(),
    )
}
