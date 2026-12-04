//! Classic group shape, lookup, cadence, and soft-bound warnings.
//!
//! These helpers are pure. The engine and the host use the same rules so the
//! planner preview and the generated plan agree.

use serde::{Deserialize, Serialize};

use std::collections::{HashMap, HashSet};

use thiserror::Error;

use crate::ids::{ParticipantId, TrackCode};
use crate::schedule::{ScheduledAssignment, TrackSpec, match_round};

pub const MIN_GROUP_SIZE: u32 = 5;
pub const MAX_GROUP_SIZE: u32 = 12;
pub const MAX_GROUP_COUNT: u32 = 4;
pub const MIN_PHASES: u32 = 3;
pub const MAX_PHASES: u32 = 5;
/// The most nested levels one event can use (MSW-071).
pub const MAX_LEVELS: usize = 3;
/// The most children one level can split a parent into (MSW-071).
pub const MAX_CHILD_COUNT: u32 = 10;

/// What moves between groups when a phase ends (D-012, D-044). Rotate both
/// is not a mode: D-012 rejects it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GroupRotation {
    /// People move one group forward. Tracks stay in their owner group.
    #[default]
    Participants,
    /// Track pools move one group forward. People stay in their base group.
    TrackPools,
    /// All groups merge, and people split again with their own tracks.
    MergeResplit,
}

impl GroupRotation {
    /// Parse the stored setting. The host app stores the display label.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "participants" | "Participants" => Some(Self::Participants),
            "track_pools" | "Track pools" => Some(Self::TrackPools),
            "merge_resplit" | "Merge/re-split" => Some(Self::MergeResplit),
            _ => None,
        }
    }
}

/// A suggested group count and the balanced size for that count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupShape {
    pub count: u32,
    pub size: u32,
}

/// Return the lookup suggestion for a roster size.
///
/// The ranges follow `docs/EVENT_SETTINGS.md`:
/// 1 group up to 9 people, 2 for 10–13, 3 for 14–18 and 23–32, and 4 for
/// 19–22 and 33–40. Larger rosters use 4 groups.
pub fn suggest_groups(participants: usize) -> GroupShape {
    let count = match participants {
        0..=9 => 1,
        10..=13 => 2,
        14..=18 => 3,
        19..=22 => 4,
        23..=32 => 3,
        33..=40 => 4,
        _ => 4,
    };
    let size = participants.div_ceil(count);
    GroupShape {
        count: count as u32,
        size: size as u32,
    }
}

/// Split a roster into group sizes.
///
/// A positive `size` is a maximum group size. This can produce unequal groups,
/// for example 12 and 5. A zero `size` asks for balanced groups.
pub fn group_sizes(participants: usize, count: u32, size: u32) -> Vec<u32> {
    if participants == 0 {
        return Vec::new();
    }
    if size > 0 {
        let mut remaining = participants;
        let mut sizes = Vec::new();
        while remaining > 0 && sizes.len() < MAX_GROUP_COUNT as usize {
            let next = remaining.min(size as usize);
            sizes.push(next as u32);
            remaining -= next;
        }
        if remaining > 0 {
            // The configured shape cannot hold the roster. Put the overflow in
            // the last group so no participant disappears. The warning path
            // reports the large group.
            if let Some(last) = sizes.last_mut() {
                *last += remaining as u32;
            }
        }
        return sizes;
    }
    let count = count.clamp(1, MAX_GROUP_COUNT) as usize;
    let balanced = participants.div_ceil(count);
    let mut sizes = Vec::new();
    let mut remaining = participants;
    while remaining > 0 {
        let next = remaining.min(balanced);
        sizes.push(next as u32);
        remaining -= next;
    }
    sizes
}

/// Return the default K-round cadence for a classic event.
///
/// K is about T/4. The result keeps the phase count between 3 and 5 when the
/// event is long enough. The result is at least 1.
pub fn default_cadence(rounds: u32) -> u32 {
    if rounds <= 1 {
        return 1;
    }
    let mut cadence = (rounds + 2) / 4;
    cadence = cadence.max(1).min(rounds);
    if rounds.div_ceil(cadence) > MAX_PHASES {
        cadence = rounds.div_ceil(MAX_PHASES).max(1);
    }
    if rounds.div_ceil(cadence) < MIN_PHASES {
        cadence = 1;
    }
    cadence
}

/// Return the number of phases for a cadence.
pub fn phase_count(rounds: u32, cadence: u32) -> u32 {
    if rounds == 0 || cadence == 0 {
        return 0;
    }
    rounds.div_ceil(cadence)
}

/// A soft-bound or cadence warning. These never block a plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GroupWarning {
    Small { size: u32 },
    Large { size: u32 },
    Unequal { smallest: u32, largest: u32 },
    Cadence { phases: u32 },
}

/// Return the soft warnings for a group shape. Groups swap every K rounds
/// (D-118), so the cadence is always the default.
pub fn group_warnings(sizes: &[u32], rounds: u32) -> Vec<GroupWarning> {
    let mut warnings = Vec::new();
    if sizes.is_empty() {
        return warnings;
    }
    let smallest = *sizes.iter().min().unwrap_or(&0);
    let largest = *sizes.iter().max().unwrap_or(&0);
    if smallest < MIN_GROUP_SIZE {
        warnings.push(GroupWarning::Small { size: smallest });
    }
    if largest > MAX_GROUP_SIZE {
        warnings.push(GroupWarning::Large { size: largest });
    }
    if largest.saturating_sub(smallest) > 1 {
        warnings.push(GroupWarning::Unequal { smallest, largest });
    }
    let cadence_rounds = default_cadence(rounds);
    let phases = phase_count(rounds, cadence_rounds);
    if rounds > 0 && !(MIN_PHASES..=MAX_PHASES).contains(&phases) {
        warnings.push(GroupWarning::Cadence { phases });
    }
    warnings
}

/// What crosses a sibling boundary when a phase turns (MSW-071).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LevelMovement {
    /// People cross on their own. A deeper cell can separate.
    Participants,
    /// A whole child group crosses together, so its members stay together.
    #[default]
    WholeGroups,
}

/// One level of a nested group shape (MSW-071).
///
/// Level 1 is the ring that holds the matching. A deeper level splits each
/// ring into movement units, for example pairs inside a group of five. The
/// host sets the child count and what moves at each level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupLevel {
    pub count: u32,
    #[serde(default)]
    pub movement: LevelMovement,
}

impl GroupLevel {
    pub const fn new(count: u32, movement: LevelMovement) -> Self {
        Self { count, movement }
    }
}

/// Why a nested level shape cannot hold the plan. The message names the level
/// and the reason, so the host sees it before the plan is locked.
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum GroupConflict {
    #[error("group level {level} is missing")]
    MissingLevel { level: u32 },
    #[error("the plan needs {levels} levels, but the maximum is {max}")]
    TooManyLevels { levels: usize, max: usize },
    #[error("group level {level} splits each parent into {count} groups; at least 2 are needed")]
    TooFewChildren { level: u32, count: u32 },
    #[error("group level {level} splits each parent into {count} groups; the maximum is {max}")]
    TooManyChildren { level: u32, count: u32, max: u32 },
    #[error("group level {level} asks for {children} groups but its parent has {people} people")]
    MoreChildrenThanPeople {
        level: u32,
        children: u32,
        people: usize,
    },
    #[error(
        "group level {level} leaves a group of {size}; a group needs at least two people to swap"
    )]
    GroupOfOne { level: u32, size: u32 },
    #[error(
        "group level {level} cannot fill {rounds} rounds; only {available} other tracks exist, so at most {available} rounds avoid a repeat"
    )]
    NotEnoughTracks {
        level: u32,
        rounds: u32,
        available: usize,
    },
}

impl GroupConflict {
    /// The 1-based level that the conflict names.
    pub fn level(&self) -> u32 {
        match self {
            Self::MissingLevel { level }
            | Self::TooFewChildren { level, .. }
            | Self::TooManyChildren { level, .. }
            | Self::MoreChildrenThanPeople { level, .. }
            | Self::GroupOfOne { level, .. }
            | Self::NotEnoughTracks { level, .. } => *level,
            Self::TooManyLevels { .. } => 1,
        }
    }
}

/// Split `people` into `count` balanced children, largest first.
fn balanced_sizes(people: usize, count: u32) -> Vec<u32> {
    if people == 0 {
        return Vec::new();
    }
    let count = (count.max(1) as usize).min(people);
    let base = people / count;
    let extra = people % count;
    (0..count)
        .map(|index| (base + usize::from(index < extra)) as u32)
        .collect()
}

/// Return the first level at which the shape cannot hold the plan (MSW-071).
///
/// An empty list means a flat plan. The check reads the roster size and the
/// round count only, so the host can preview it before the plan is locked.
pub fn level_conflict(
    levels: &[GroupLevel],
    participants: usize,
    rounds: u32,
) -> Option<GroupConflict> {
    if levels.is_empty() {
        return None;
    }
    if levels.len() > MAX_LEVELS {
        return Some(GroupConflict::TooManyLevels {
            levels: levels.len(),
            max: MAX_LEVELS,
        });
    }
    let available = participants.saturating_sub(1);
    if rounds as usize > available {
        return Some(GroupConflict::NotEnoughTracks {
            level: 1,
            rounds,
            available,
        });
    }
    let mut parent_sizes = vec![participants];
    for (index, level) in levels.iter().enumerate() {
        let number = index as u32 + 1;
        let minimum = if index == 0 { 1 } else { 2 };
        if level.count < minimum {
            return Some(GroupConflict::TooFewChildren {
                level: number,
                count: level.count,
            });
        }
        if level.count > MAX_CHILD_COUNT {
            return Some(GroupConflict::TooManyChildren {
                level: number,
                count: level.count,
                max: MAX_CHILD_COUNT,
            });
        }
        for &parent in &parent_sizes {
            if level.count as usize > parent {
                return Some(GroupConflict::MoreChildrenThanPeople {
                    level: number,
                    children: level.count,
                    people: parent,
                });
            }
        }
        let mut next = Vec::new();
        for &parent in &parent_sizes {
            next.extend(
                balanced_sizes(parent, level.count)
                    .into_iter()
                    .map(|size| size as usize),
            );
        }
        if index == 0
            && let Some(size) = next.iter().copied().find(|size| *size < 2)
        {
            return Some(GroupConflict::GroupOfOne {
                level: 1,
                size: size as u32,
            });
        }
        parent_sizes = next;
    }
    None
}

/// A suggested nested shape and the level at which it cannot hold the plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupRecommendation {
    pub levels: Vec<GroupLevel>,
    pub conflict: Option<GroupConflict>,
}

impl GroupRecommendation {
    pub fn feasible(&self) -> bool {
        self.conflict.is_none()
    }
}

/// Suggest a nested shape from the roster size and the round count (MSW-071).
///
/// Level 1 uses the lookup table in `suggest_groups`. A group of at least four
/// people gets a pair level, so pairs stay together. The conflict names the
/// level and the reason when the shape cannot hold the rounds.
pub fn recommend_groups(participants: usize, rounds: u32) -> GroupRecommendation {
    let shape = suggest_groups(participants);
    let mut levels = vec![GroupLevel::new(shape.count, LevelMovement::WholeGroups)];
    if shape.count > 1 && shape.size >= 4 {
        let pairs = shape.size.div_ceil(2);
        levels.push(GroupLevel::new(pairs, LevelMovement::WholeGroups));
    }
    let conflict = level_conflict(&levels, participants, rounds);
    GroupRecommendation { levels, conflict }
}

/// One phase of a group schedule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupPhase {
    pub index: u32,
    pub start_round: u32,
    pub rounds: u32,
    /// True when the phase used the global pool because a group could not fill.
    pub global_pool: bool,
}

/// A complete classic group schedule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupSchedule {
    pub assignments: Vec<ScheduledAssignment>,
    pub phases: Vec<GroupPhase>,
    pub cadence: u32,
    pub group_sizes: Vec<u32>,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum GroupScheduleError {
    #[error("the group schedule needs at least two groups")]
    TooFewGroups,
    #[error("the group sizes do not cover the roster")]
    GroupSizes,
    #[error("a group has a different number of people and tracks")]
    GroupShape,
    #[error("no matching exists in phase {phase}, round {round}")]
    Infeasible { phase: u32, round: u32 },
    #[error(transparent)]
    Level(#[from] GroupConflict),
}

/// The seen matrix of a group plan. The ledger sets a pair's person and track
/// (MSW-267).
fn seen_matrix(
    participants: &[ParticipantId],
    tracks: &[TrackSpec],
    ledger: &[(ParticipantId, TrackCode)],
) -> Vec<Vec<bool>> {
    let mut seen = vec![vec![false; tracks.len()]; participants.len()];
    for (person, track) in ledger {
        let Some(person) = participants.iter().position(|other| other == person) else {
            continue;
        };
        let Some(track) = tracks.iter().position(|other| &other.code == track) else {
            continue;
        };
        seen[person][track] = true;
    }
    seen
}

/// Generate a group-rotating classic schedule.
///
/// Participants are split into base groups in the given order. Each track
/// starts in the group of its owner. At each phase, the rotation decides what
/// moves: the people, the track pools, or both merged and split again. Each
/// group matches its K rounds. A matching never uses an own track or a track
/// that the person has seen. When a group cannot fill a phase, the phase uses
/// the global pool. The result is deterministic for the same input and seed.
pub fn group_schedule(
    participants: &[ParticipantId],
    tracks: &[TrackSpec],
    group_sizes: &[u32],
    rounds: u32,
    cadence: u32,
    seed: u64,
    rotation: GroupRotation,
) -> Result<GroupSchedule, GroupScheduleError> {
    group_schedule_with_seen(
        participants,
        tracks,
        group_sizes,
        &[],
        rounds,
        cadence,
        seed,
        rotation,
    )
}

/// Generate a group-rotating classic schedule that also honours the seen
/// ledger (MSW-267). A seen pair is forbidden in every phase, exactly like an
/// own track.
#[allow(clippy::too_many_arguments)]
pub fn group_schedule_with_seen(
    participants: &[ParticipantId],
    tracks: &[TrackSpec],
    group_sizes: &[u32],
    ledger: &[(ParticipantId, TrackCode)],
    rounds: u32,
    cadence: u32,
    seed: u64,
    rotation: GroupRotation,
) -> Result<GroupSchedule, GroupScheduleError> {
    if group_sizes.len() < 2 {
        return Err(GroupScheduleError::TooFewGroups);
    }
    if participants.is_empty()
        || participants.len() != tracks.len()
        || group_sizes.iter().map(|size| *size as usize).sum::<usize>() != participants.len()
    {
        return Err(GroupScheduleError::GroupSizes);
    }
    // A person cannot edit every track in their own group: the own track is
    // always forbidden and a group with b people exhausts after b - 1 edits.
    // A cadence of b (the documented "home-venue exhaustion") would make the
    // last round impossible and silently drop every phase to the global pool,
    // so cap it at the smallest group minus one (R8 endgame).
    let group_cap = group_sizes
        .iter()
        .copied()
        .min()
        .unwrap_or(2)
        .saturating_sub(1)
        .max(1);
    let cadence = cadence.max(1).min(rounds.max(1)).min(group_cap);

    let mut base_groups: Vec<Vec<ParticipantId>> = Vec::with_capacity(group_sizes.len());
    let mut group_of_person: HashMap<ParticipantId, usize> = HashMap::new();
    let mut start = 0;
    for (group, size) in group_sizes.iter().enumerate() {
        let end = start + *size as usize;
        let members = participants[start..end].to_vec();
        for person in &members {
            group_of_person.insert(person.clone(), group);
        }
        base_groups.push(members);
        start = end;
    }

    let mut group_tracks: Vec<Vec<TrackSpec>> = vec![Vec::new(); group_sizes.len()];
    for track in tracks {
        let group = group_of_person
            .get(&track.owner)
            .copied()
            .ok_or(GroupScheduleError::GroupSizes)?;
        group_tracks[group].push(track.clone());
    }
    for (group, members) in base_groups.iter().enumerate() {
        if group_tracks[group].len() != members.len() {
            return Err(GroupScheduleError::GroupShape);
        }
        group_tracks[group].sort_by(|left, right| left.code.0.cmp(&right.code.0));
    }

    let person_index: HashMap<ParticipantId, usize> = participants
        .iter()
        .cloned()
        .enumerate()
        .map(|(index, person)| (person, index))
        .collect();
    let track_index: HashMap<String, usize> = tracks
        .iter()
        .enumerate()
        .map(|(index, track)| (track.code.0.clone(), index))
        .collect();
    let mut seen = seen_matrix(participants, tracks, ledger);
    let mut assignments = Vec::with_capacity(rounds as usize * participants.len());
    let mut phases = Vec::new();
    let phase_count = rounds.div_ceil(cadence);
    let group_count = group_sizes.len();

    for phase in 0..phase_count {
        let start_round = phase * cadence;
        let phase_rounds = cadence.min(rounds - start_round);
        let mut phase_assignments = Vec::new();
        let mut phase_seen = seen.clone();
        let mut local_ok = true;

        let shift = phase as usize % group_count;
        let phase_groups: Vec<(Vec<ParticipantId>, Vec<TrackSpec>)> = match rotation {
            GroupRotation::Participants => (0..group_count)
                .map(|group| {
                    let source = (group + group_count - shift) % group_count;
                    (base_groups[source].clone(), group_tracks[group].clone())
                })
                .collect(),
            GroupRotation::TrackPools => (0..group_count)
                .map(|group| {
                    let source = (group + shift) % group_count;
                    (base_groups[group].clone(), group_tracks[source].clone())
                })
                .collect(),
            GroupRotation::MergeResplit if phase > 0 => {
                resplit_groups(participants, tracks, group_sizes, seed, phase)
            }
            GroupRotation::MergeResplit => base_groups
                .iter()
                .cloned()
                .zip(group_tracks.iter().cloned())
                .collect(),
        };

        for (group, (people, group_tracks)) in phase_groups.iter().enumerate() {
            if people.len() != group_tracks.len() {
                // Unequal groups cannot swap people or pools 1:1. Use the
                // global pool for the phase (D-012).
                local_ok = false;
                break;
            }
            for round in 0..phase_rounds {
                let mut forbidden = HashSet::new();
                for (local_person, person) in people.iter().enumerate() {
                    let global_person = person_index[person];
                    for (local_track, track) in group_tracks.iter().enumerate() {
                        let global_track = track_index[&track.code.0];
                        if track.owner == *person || phase_seen[global_person][global_track] {
                            forbidden.insert((local_person, local_track));
                        }
                    }
                }
                let match_seed = seed
                    ^ (phase as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    ^ ((group as u64) << 32)
                    ^ round as u64;
                let Some(matched) =
                    match_round(people.len(), group_tracks.len(), &forbidden, match_seed)
                else {
                    local_ok = false;
                    break;
                };
                for (local_track, local_person) in matched.iter().enumerate() {
                    let person = &people[*local_person];
                    let track = &group_tracks[local_track];
                    phase_assignments.push(ScheduledAssignment {
                        round: start_round + round,
                        track: track.code.clone(),
                        participant: person.clone(),
                    });
                    phase_seen[person_index[person]][track_index[&track.code.0]] = true;
                }
            }
            if !local_ok {
                break;
            }
        }

        if local_ok {
            assignments.extend(phase_assignments);
            seen = phase_seen;
            phases.push(GroupPhase {
                index: phase,
                start_round,
                rounds: phase_rounds,
                global_pool: false,
            });
            continue;
        }

        // A group could not fill its phase. Use the global pool for the whole
        // phase, preserve the seen ledger, and restore groups next phase.
        phase_assignments.clear();
        phase_seen = seen.clone();
        for round in 0..phase_rounds {
            let mut forbidden = HashSet::new();
            for (person_index, person) in participants.iter().enumerate() {
                for (track_index, track) in tracks.iter().enumerate() {
                    if track.owner == *person || phase_seen[person_index][track_index] {
                        forbidden.insert((person_index, track_index));
                    }
                }
            }
            let match_seed = seed
                ^ 0xC0FF_EE00_1234_5678
                ^ (phase as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                ^ round as u64;
            let Some(matched) =
                match_round(participants.len(), tracks.len(), &forbidden, match_seed)
            else {
                return Err(GroupScheduleError::Infeasible { phase, round });
            };
            for (track_index, person_index) in matched.iter().enumerate() {
                phase_assignments.push(ScheduledAssignment {
                    round: start_round + round,
                    track: tracks[track_index].code.clone(),
                    participant: participants[*person_index].clone(),
                });
                phase_seen[*person_index][track_index] = true;
            }
        }
        assignments.extend(phase_assignments);
        seen = phase_seen;
        phases.push(GroupPhase {
            index: phase,
            start_round,
            rounds: phase_rounds,
            global_pool: true,
        });
    }

    assignments.sort_by(|left, right| {
        left.round
            .cmp(&right.round)
            .then_with(|| left.track.0.cmp(&right.track.0))
            .then_with(|| left.participant.0.cmp(&right.participant.0))
    });
    Ok(GroupSchedule {
        assignments,
        phases,
        cadence,
        group_sizes: group_sizes.to_vec(),
    })
}

/// Generate a nested group schedule (MSW-071).
///
/// Level 1 is the matching ring. Level 2 and deeper split each ring into
/// movement units, for example pairs inside a group of five. When every level
/// moves whole groups, each unit travels with its ring, so its members stay
/// together for the phase. When a level moves people, each person crosses on
/// their own and a deeper unit can separate.
///
/// The hard invariants hold across every level: a person never receives their
/// own track, and a person never receives the same track twice. A phase that a
/// ring cannot fill uses the global pool and sets its phase flag.
pub fn nested_group_schedule(
    participants: &[ParticipantId],
    tracks: &[TrackSpec],
    levels: &[GroupLevel],
    rounds: u32,
    cadence: u32,
    seed: u64,
) -> Result<GroupSchedule, GroupScheduleError> {
    nested_group_schedule_with_seen(participants, tracks, levels, &[], rounds, cadence, seed)
}

/// Generate a nested group schedule that also honours the seen ledger
/// (MSW-267).
pub fn nested_group_schedule_with_seen(
    participants: &[ParticipantId],
    tracks: &[TrackSpec],
    levels: &[GroupLevel],
    ledger: &[(ParticipantId, TrackCode)],
    rounds: u32,
    cadence: u32,
    seed: u64,
) -> Result<GroupSchedule, GroupScheduleError> {
    if levels.is_empty() {
        return Err(GroupScheduleError::Level(GroupConflict::MissingLevel {
            level: 1,
        }));
    }
    if let Some(conflict) = level_conflict(levels, participants.len(), rounds) {
        return Err(GroupScheduleError::Level(conflict));
    }
    if participants.is_empty() && tracks.is_empty() {
        return Err(GroupScheduleError::GroupSizes);
    }
    if participants.len() != tracks.len() {
        return Err(GroupScheduleError::GroupSizes);
    }
    let ring_sizes = balanced_sizes(participants.len(), levels[0].count);
    let ring_count = ring_sizes.len();
    // A person cannot edit every track in their own group: the own track is
    // always forbidden and a group with b people exhausts after b - 1 edits.
    // A cadence of b (the documented "home-venue exhaustion") would make the
    // last round impossible and silently drop every phase to the global pool,
    // so cap it at the smallest ring minus one (R8 endgame).
    let group_cap = ring_sizes
        .iter()
        .copied()
        .min()
        .unwrap_or(2)
        .saturating_sub(1)
        .max(1);
    let cadence = cadence.max(1).min(rounds.max(1)).min(group_cap);

    let person_index: HashMap<ParticipantId, usize> = participants
        .iter()
        .cloned()
        .enumerate()
        .map(|(index, person)| (person, index))
        .collect();
    let track_index: HashMap<String, usize> = tracks
        .iter()
        .enumerate()
        .map(|(index, track)| (track.code.0.clone(), index))
        .collect();
    if person_index.len() != participants.len() || track_index.len() != tracks.len() {
        return Err(GroupScheduleError::GroupSizes);
    }

    // The base ring of each person follows the input order.
    let mut base_ring = vec![0usize; participants.len()];
    let mut start = 0;
    for (ring, size) in ring_sizes.iter().enumerate() {
        for slot in &mut base_ring[start..start + *size as usize] {
            *slot = ring;
        }
        start += *size as usize;
    }

    // A track stays in the base ring of its owner.
    let mut ring_tracks: Vec<Vec<TrackSpec>> = vec![Vec::new(); ring_count];
    for track in tracks {
        let owner = person_index
            .get(&track.owner)
            .copied()
            .ok_or(GroupScheduleError::GroupSizes)?;
        ring_tracks[base_ring[owner]].push(track.clone());
    }
    for pool in &mut ring_tracks {
        pool.sort_by(|left, right| left.code.0.cmp(&right.code.0));
    }

    let whole_groups = levels
        .iter()
        .all(|level| level.movement == LevelMovement::WholeGroups);
    let mut seen = seen_matrix(participants, tracks, ledger);
    let mut assignments = Vec::with_capacity(rounds as usize * participants.len());
    let mut phases = Vec::new();
    let phase_count = rounds.div_ceil(cadence);

    for phase in 0..phase_count {
        let start_round = phase * cadence;
        let phase_rounds = cadence.min(rounds - start_round);
        let mut phase_assignments = Vec::new();
        let mut phase_seen = seen.clone();
        let mut local_ok = true;

        let ring_of = if whole_groups {
            (0..participants.len())
                .map(|index| (base_ring[index] + phase as usize) % ring_count)
                .collect::<Vec<_>>()
        } else {
            redeal(participants, &ring_sizes, seed, phase)
        };
        let mut ring_people: Vec<Vec<ParticipantId>> = vec![Vec::new(); ring_count];
        for (index, person) in participants.iter().enumerate() {
            ring_people[ring_of[index]].push(person.clone());
        }

        for (ring, people) in ring_people.iter().enumerate() {
            let pool = &ring_tracks[ring];
            if people.len() != pool.len() {
                local_ok = false;
                break;
            }
            for round in 0..phase_rounds {
                let mut forbidden = HashSet::new();
                for (local_person, person) in people.iter().enumerate() {
                    let global_person = person_index[person];
                    for (local_track, track) in pool.iter().enumerate() {
                        let global_track = track_index[&track.code.0];
                        if track.owner == *person || phase_seen[global_person][global_track] {
                            forbidden.insert((local_person, local_track));
                        }
                    }
                }
                let match_seed = seed
                    ^ (phase as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    ^ ((ring as u64) << 32)
                    ^ round as u64;
                let Some(matched) = match_round(people.len(), pool.len(), &forbidden, match_seed)
                else {
                    local_ok = false;
                    break;
                };
                for (local_track, local_person) in matched.iter().enumerate() {
                    let person = &people[*local_person];
                    let track = &pool[local_track];
                    phase_assignments.push(ScheduledAssignment {
                        round: start_round + round,
                        track: track.code.clone(),
                        participant: person.clone(),
                    });
                    phase_seen[person_index[person]][track_index[&track.code.0]] = true;
                }
            }
            if !local_ok {
                break;
            }
        }

        if local_ok {
            assignments.extend(phase_assignments);
            seen = phase_seen;
            phases.push(GroupPhase {
                index: phase,
                start_round,
                rounds: phase_rounds,
                global_pool: false,
            });
            continue;
        }

        // A ring could not fill its phase. Use the global pool, keep the seen
        // ledger, and restore the nesting next phase.
        phase_assignments.clear();
        phase_seen = seen.clone();
        for round in 0..phase_rounds {
            let mut forbidden = HashSet::new();
            for (person_index, person) in participants.iter().enumerate() {
                for (track_index, track) in tracks.iter().enumerate() {
                    if track.owner == *person || phase_seen[person_index][track_index] {
                        forbidden.insert((person_index, track_index));
                    }
                }
            }
            let match_seed = seed
                ^ 0xC0FF_EE00_1234_5678
                ^ (phase as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                ^ round as u64;
            let Some(matched) =
                match_round(participants.len(), tracks.len(), &forbidden, match_seed)
            else {
                return Err(GroupScheduleError::Infeasible { phase, round });
            };
            for (track_index, person_index) in matched.iter().enumerate() {
                phase_assignments.push(ScheduledAssignment {
                    round: start_round + round,
                    track: tracks[track_index].code.clone(),
                    participant: participants[*person_index].clone(),
                });
                phase_seen[*person_index][track_index] = true;
            }
        }
        assignments.extend(phase_assignments);
        seen = phase_seen;
        phases.push(GroupPhase {
            index: phase,
            start_round,
            rounds: phase_rounds,
            global_pool: true,
        });
    }

    assignments.sort_by(|left, right| {
        left.round
            .cmp(&right.round)
            .then_with(|| left.track.0.cmp(&right.track.0))
            .then_with(|| left.participant.0.cmp(&right.participant.0))
    });
    Ok(GroupSchedule {
        assignments,
        phases,
        cadence,
        group_sizes: ring_sizes,
    })
}

/// Deal each person into a ring for the phase. The deal is a deterministic
/// shuffle of the roster for the seed and the phase, so the ring sizes stay
/// balanced and a deeper cell can separate.
fn redeal(participants: &[ParticipantId], ring_sizes: &[u32], seed: u64, phase: u32) -> Vec<usize> {
    let mut order: Vec<usize> = (0..participants.len()).collect();
    order.sort_by_key(|&index| {
        (
            resplit_key(seed, phase, &participants[index].0),
            participants[index].0.clone(),
        )
    });
    let mut ring_of = vec![0usize; participants.len()];
    let mut start = 0;
    for (ring, size) in ring_sizes.iter().enumerate() {
        for &index in &order[start..start + *size as usize] {
            ring_of[index] = ring;
        }
        start += *size as usize;
    }
    ring_of
}

/// Split people and their own tracks into new groups for a merge and
/// re-split phase. Each person stays with their own track. The order is a
/// deterministic shuffle of the roster for the seed and the phase.
fn resplit_groups(
    participants: &[ParticipantId],
    tracks: &[TrackSpec],
    group_sizes: &[u32],
    seed: u64,
    phase: u32,
) -> Vec<(Vec<ParticipantId>, Vec<TrackSpec>)> {
    let mut order: Vec<&ParticipantId> = participants.iter().collect();
    order.sort_by_key(|person| (resplit_key(seed, phase, &person.0), person.0.clone()));
    let mut groups = Vec::with_capacity(group_sizes.len());
    let mut start = 0;
    for size in group_sizes {
        let members: Vec<ParticipantId> = order[start..start + *size as usize]
            .iter()
            .map(|person| (*person).clone())
            .collect();
        let pool = tracks
            .iter()
            .filter(|track| members.contains(&track.owner))
            .cloned()
            .collect();
        groups.push((members, pool));
        start += *size as usize;
    }
    groups
}

/// A SplitMix64 hash of the seed, the phase, and the person id.
fn resplit_key(seed: u64, phase: u32, person: &str) -> u64 {
    let mut value = seed ^ u64::from(phase).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    for byte in person.bytes() {
        value = (value ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01B3);
    }
    value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ (value >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn the_lookup_matches_the_setting_table() {
        assert_eq!(suggest_groups(9), GroupShape { count: 1, size: 9 });
        assert_eq!(suggest_groups(10), GroupShape { count: 2, size: 5 });
        assert_eq!(suggest_groups(18), GroupShape { count: 3, size: 6 });
        assert_eq!(suggest_groups(19), GroupShape { count: 4, size: 5 });
        assert_eq!(suggest_groups(22), GroupShape { count: 4, size: 6 });
        assert_eq!(suggest_groups(20), GroupShape { count: 4, size: 5 });
        assert_eq!(suggest_groups(23), GroupShape { count: 3, size: 8 });
        assert_eq!(suggest_groups(33), GroupShape { count: 4, size: 9 });
        assert_eq!(suggest_groups(40), GroupShape { count: 4, size: 10 });
        assert_eq!(suggest_groups(41), GroupShape { count: 4, size: 11 });
    }

    #[test]
    fn manual_sizes_can_be_unequal() {
        assert_eq!(group_sizes(17, 2, 12), vec![12, 5]);
        assert_eq!(group_sizes(17, 2, 0), vec![9, 8]);
        assert_eq!(group_sizes(13, 4, 0), vec![4, 4, 4, 1]);
    }

    // scenario: The swap cadence targets 3 to 5 phases
    #[test]
    fn the_default_cadence_targets_three_to_five_phases() {
        assert_eq!(default_cadence(8), 2);
        assert_eq!(phase_count(8, 2), 4);
        assert_eq!(default_cadence(4), 1);
        assert_eq!(phase_count(4, 1), 4);
        assert_eq!(default_cadence(20), 5);
        assert_eq!(phase_count(20, 5), 4);
        assert_eq!(default_cadence(3), 1);
        assert_eq!(phase_count(3, 1), 3);
    }

    // scenario: Group sizes stay in the soft bounds
    #[test]
    fn soft_warnings_do_not_block() {
        let warnings = group_warnings(&[3, 3], 8);
        assert!(warnings.contains(&GroupWarning::Small { size: 3 }));
        assert!(!warnings.contains(&GroupWarning::Cadence { phases: 4 }));
        let warnings = group_warnings(&[12, 5], 8);
        assert!(warnings.contains(&GroupWarning::Unequal {
            smallest: 5,
            largest: 12
        }));
        assert!(!warnings.contains(&GroupWarning::Large { size: 12 }));
    }

    // scenario: Unequal groups get a warning
    #[test]
    fn unequal_groups_warn_and_suggest_a_rebalance() {
        let warnings = group_warnings(&[12, 5], 8);
        assert!(warnings.contains(&GroupWarning::Unequal {
            smallest: 5,
            largest: 12
        }));
        // The rebalance is the balanced split of the same roster.
        assert_eq!(group_sizes(17, 2, 0), vec![9, 8]);
        // The warning does not block the plan. The host can keep the
        // override, and the schedule still protects both hard invariants.
        let (people, tracks) = roster(17);
        let schedule = group_schedule(
            &people,
            &tracks,
            &[12, 5],
            2,
            1,
            7,
            GroupRotation::TrackPools,
        )
        .unwrap();
        assert_eq!(schedule.group_sizes, vec![12, 5]);
        assert_rotation_valid(&schedule, &people, &tracks);
    }

    fn roster(count: usize) -> (Vec<ParticipantId>, Vec<TrackSpec>) {
        let people = (0..count)
            .map(|index| ParticipantId::new(format!("P{index:02}")))
            .collect::<Vec<_>>();
        let tracks = (0..count)
            .map(|index| TrackSpec {
                code: crate::ids::TrackCode::new(format!("T{index:02}")),
                owner: ParticipantId::new(format!("P{index:02}")),
            })
            .collect::<Vec<_>>();
        (people, tracks)
    }

    #[test]
    fn a_group_conflict_names_its_level() {
        assert_eq!(GroupConflict::MissingLevel { level: 3 }.level(), 3);
        assert_eq!(
            GroupConflict::TooManyLevels { levels: 9, max: 4 }.level(),
            1
        );
        assert_eq!(
            GroupConflict::TooFewChildren { level: 2, count: 1 }.level(),
            2
        );
        assert_eq!(GroupConflict::GroupOfOne { level: 3, size: 1 }.level(), 3);
    }

    #[test]
    fn balanced_sizes_puts_the_extra_people_in_the_first_groups() {
        assert_eq!(balanced_sizes(11, 3), vec![4, 4, 3]);
        assert_eq!(balanced_sizes(10, 4), vec![3, 3, 2, 2]);
        assert_eq!(balanced_sizes(0, 4), Vec::<u32>::new());
    }

    #[test]
    fn level_boundaries_report_the_first_conflict() {
        let level = |count: u32| GroupLevel {
            count,
            movement: LevelMovement::WholeGroups,
        };
        assert!(matches!(
            level_conflict(&[level(0)], 10, 0),
            Some(GroupConflict::TooFewChildren { .. })
        ));
        assert!(matches!(
            level_conflict(&[level(99)], 10, 0),
            Some(GroupConflict::TooManyChildren { .. })
        ));
        assert!(matches!(
            level_conflict(&[level(5)], 3, 0),
            Some(GroupConflict::MoreChildrenThanPeople { .. })
        ));
        assert!(matches!(
            level_conflict(&[level(1)], 1, 0),
            Some(GroupConflict::GroupOfOne { .. })
        ));
        assert!(matches!(
            level_conflict(&[level(2)], 3, 5),
            Some(GroupConflict::NotEnoughTracks { .. })
        ));
        let many: Vec<GroupLevel> = (0..=MAX_LEVELS).map(|_| level(2)).collect();
        assert!(matches!(
            level_conflict(&many, 100, 0),
            Some(GroupConflict::TooManyLevels { .. })
        ));
    }

    // A cadence equal to the group size would exhaust the group before the
    // last round, silently dropping every phase to the global pool. The
    // planner caps it at the smallest group minus one.
    #[test]
    fn a_long_group_plan_keeps_local_phases_at_the_group_size() {
        let (people, tracks) = roster(40);
        let schedule = group_schedule(
            &people,
            &tracks,
            &[10, 10, 10, 10],
            39,
            10,
            42,
            GroupRotation::Participants,
        )
        .unwrap();
        assert_eq!(schedule.cadence, 9);
        assert!(
            schedule.phases.iter().any(|phase| !phase.global_pool),
            "at least one local phase must survive the cap"
        );
    }

    #[test]
    fn the_level_maximums_are_inclusive() {
        let level = |count: u32| GroupLevel {
            count,
            movement: LevelMovement::WholeGroups,
        };
        let at_max: Vec<GroupLevel> = (0..MAX_LEVELS).map(|_| level(2)).collect();
        assert_eq!(level_conflict(&at_max, 100, 0), None);
        assert_eq!(
            level_conflict(&[level(MAX_CHILD_COUNT)], 64, 0),
            None,
            "a child count equal to the maximum is allowed"
        );
        assert_eq!(
            level_conflict(&[level(2)], 4, 0),
            None,
            "a group of exactly two people is allowed"
        );
        assert_eq!(
            level_conflict(&[level(2), level(4)], 8, 0),
            None,
            "a level may split a parent into exactly as many children"
        );
    }

    // scenario: Participants rotate between groups
    #[test]
    fn group_rotation_keeps_tracks_and_avoids_repeats() {
        let (people, tracks) = roster(10);
        let schedule = group_schedule(
            &people,
            &tracks,
            &[5, 5],
            8,
            2,
            42,
            GroupRotation::Participants,
        )
        .unwrap();
        assert_eq!(schedule.phases.len(), 4);
        assert!(schedule.phases.iter().all(|phase| !phase.global_pool));
        assert_eq!(schedule.assignments.len(), 80);

        let mut seen = std::collections::HashSet::new();
        for assignment in &schedule.assignments {
            assert_ne!(
                assignment.track.0,
                assignment.participant.0.replace('P', "T")
            );
            assert!(
                seen.insert((assignment.participant.0.clone(), assignment.track.0.clone())),
                "repeat for {} on {}",
                assignment.participant.0,
                assignment.track.0
            );
            let phase = (assignment.round / 2) as usize;
            let track_group = assignment.track.0[1..].parse::<usize>().unwrap() / 5;
            let person_group = assignment.participant.0[1..].parse::<usize>().unwrap() / 5;
            let expected = (track_group + 2 - (phase % 2)) % 2;
            assert_eq!(person_group, expected, "round {}", assignment.round);
        }
        for round in 0..8 {
            let people_in_round = schedule
                .assignments
                .iter()
                .filter(|assignment| assignment.round == round)
                .map(|assignment| assignment.participant.0.as_str())
                .collect::<std::collections::HashSet<_>>();
            let tracks_in_round = schedule
                .assignments
                .iter()
                .filter(|assignment| assignment.round == round)
                .map(|assignment| assignment.track.0.as_str())
                .collect::<std::collections::HashSet<_>>();
            assert_eq!(people_in_round.len(), 10);
            assert_eq!(tracks_in_round.len(), 10);
        }
    }

    #[test]
    fn group_sizes_keep_every_participant_when_the_shape_overflows() {
        assert_eq!(group_sizes(100, 1, 10), vec![10, 10, 10, 70]);
        assert_eq!(group_sizes(0, 2, 0), Vec::<u32>::new());
        // The balanced branch still splits a roster into at most four groups.
        assert_eq!(group_sizes(41, 4, 0), vec![11, 11, 11, 8]);
    }

    #[test]
    fn the_default_cadence_table_is_stable() {
        let expected = [
            1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 6, 6, 6, 6,
        ];
        for (rounds, cadence) in expected.into_iter().enumerate() {
            assert_eq!(default_cadence(rounds as u32), cadence, "rounds {rounds}");
        }
        for rounds in 3..=200 {
            let cadence = default_cadence(rounds);
            let phases = phase_count(rounds, cadence);
            assert!(
                (MIN_PHASES..=MAX_PHASES).contains(&phases),
                "rounds {rounds}: cadence {cadence}, phases {phases}"
            );
        }
    }

    #[test]
    fn phase_count_handles_a_zero_input() {
        assert_eq!(phase_count(0, 5), 0);
        assert_eq!(phase_count(5, 0), 0);
        assert_eq!(phase_count(1, 1), 1);
        assert_eq!(phase_count(9, 2), 5);
    }

    #[test]
    fn group_warnings_cover_each_boundary() {
        assert!(group_warnings(&[4], 8).contains(&GroupWarning::Small { size: 4 }));
        assert!(!group_warnings(&[5], 8).contains(&GroupWarning::Small { size: 5 }));
        assert!(group_warnings(&[13], 8).contains(&GroupWarning::Large { size: 13 }));
        assert!(!group_warnings(&[5], 8).contains(&GroupWarning::Large { size: 5 }));
        assert!(group_warnings(&[5, 7], 8).contains(&GroupWarning::Unequal {
            smallest: 5,
            largest: 7
        }));
        assert!(
            !group_warnings(&[5, 6], 8).contains(&GroupWarning::Unequal {
                smallest: 5,
                largest: 6
            })
        );
        assert!(!group_warnings(&[5], 0).contains(&GroupWarning::Cadence { phases: 0 }));
        assert!(group_warnings(&[5], 2).contains(&GroupWarning::Cadence { phases: 2 }));
    }

    #[test]
    fn group_schedule_refuses_each_bad_shape() {
        let (people, tracks) = roster(10);
        assert_eq!(
            group_schedule(
                &[people[0].clone()],
                &[],
                &[1, 0],
                1,
                1,
                1,
                GroupRotation::Participants
            ),
            Err(GroupScheduleError::GroupSizes)
        );
        assert_eq!(
            group_schedule(&[], &[], &[0, 0], 1, 1, 1, GroupRotation::Participants),
            Err(GroupScheduleError::GroupSizes)
        );
        assert_eq!(
            group_schedule(
                &people,
                &tracks,
                &[5, 5],
                8,
                0,
                42,
                GroupRotation::Participants
            )
            .unwrap()
            .cadence,
            1
        );
    }

    // scenario: Participants rotate between groups
    #[test]
    fn group_rotation_uses_three_groups_in_order() {
        let (people, tracks) = roster(12);
        let schedule = group_schedule(
            &people,
            &tracks,
            &[4, 4, 4],
            6,
            2,
            42,
            GroupRotation::Participants,
        )
        .unwrap();
        assert_eq!(schedule.phases.len(), 3);
        for assignment in &schedule.assignments {
            let track_group = assignment.track.0[1..].parse::<usize>().unwrap() / 4;
            let person_group = assignment.participant.0[1..].parse::<usize>().unwrap() / 4;
            let phase = assignment.round / 2;
            let expected = (track_group + 3 - (phase as usize % 3)) % 3;
            assert_eq!(person_group, expected, "round {}", assignment.round);
        }
    }

    #[test]
    fn match_round_refuses_a_mismatched_shape() {
        let forbidden = HashSet::new();
        assert_eq!(match_round(2, 3, &forbidden, 1), None);
        assert_eq!(match_round(0, 0, &forbidden, 1), None);
        assert!(match_round(3, 3, &forbidden, 1).is_some());
    }

    #[test]
    fn a_short_final_phase_is_clamped() {
        let (people, tracks) = roster(10);
        let schedule = group_schedule(
            &people,
            &tracks,
            &[5, 5],
            5,
            2,
            42,
            GroupRotation::Participants,
        )
        .unwrap();
        assert_eq!(schedule.phases.len(), 3);
        assert_eq!(schedule.phases.last().unwrap().rounds, 1);
        assert_eq!(schedule.assignments.len(), 50);
        let rounds: HashSet<u32> = schedule
            .assignments
            .iter()
            .map(|assignment| assignment.round)
            .collect();
        assert_eq!(rounds.len(), 5);
    }

    fn group_fingerprint(schedule: &GroupSchedule) -> u64 {
        let mut hash = 0xCBF2_9CE4_8422_2325_u64;
        let mut eat = |bytes: &[u8]| {
            for byte in bytes {
                hash ^= u64::from(*byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01B3);
            }
        };
        for assignment in &schedule.assignments {
            eat(&assignment.round.to_le_bytes());
            eat(assignment.track.0.as_bytes());
            eat(b":");
            eat(assignment.participant.0.as_bytes());
            eat(b";");
        }
        for phase in &schedule.phases {
            eat(&phase.index.to_le_bytes());
            eat(&phase.start_round.to_le_bytes());
            eat(&phase.rounds.to_le_bytes());
            eat(&[u8::from(phase.global_pool)]);
        }
        hash
    }

    #[test]
    fn known_group_seeds_produce_known_schedules() {
        let (people, tracks) = roster(10);
        let local = group_schedule(
            &people,
            &tracks,
            &[5, 5],
            8,
            2,
            42,
            GroupRotation::Participants,
        )
        .unwrap();
        assert_eq!(group_fingerprint(&local), 0x4ceb27763a323a85);
        for (seed, expected) in [
            (1u64, 0xf9ac425bdacc1015),
            (7, 0x68cf1fbbf303e855),
            (9, 0x52b4db43fba32abd),
            (42, 0xa1bedf5f6ad83685),
            (123, 0x392c53057a6907fd),
        ] {
            let fallback = group_schedule(
                &people,
                &tracks,
                &[5, 5],
                9,
                3,
                seed,
                GroupRotation::Participants,
            )
            .unwrap();
            assert_eq!(group_fingerprint(&fallback), expected, "seed {seed}");
        }
    }

    #[test]
    fn the_group_schedule_is_deterministic() {
        let (people, tracks) = roster(10);
        let first = group_schedule(
            &people,
            &tracks,
            &[5, 5],
            8,
            2,
            42,
            GroupRotation::Participants,
        )
        .unwrap();
        let second = group_schedule(
            &people,
            &tracks,
            &[5, 5],
            8,
            2,
            42,
            GroupRotation::Participants,
        )
        .unwrap();
        assert_eq!(first, second);
    }

    #[test]
    fn an_extra_round_falls_back_to_the_global_pool() {
        let (people, tracks) = roster(10);
        let schedule = group_schedule(
            &people,
            &tracks,
            &[5, 5],
            9,
            3,
            42,
            GroupRotation::Participants,
        )
        .unwrap();
        assert_eq!(schedule.phases.len(), 3);
        assert!(schedule.phases.last().unwrap().global_pool);
        assert_eq!(schedule.assignments.len(), 90);
        let mut seen = std::collections::HashSet::new();
        let mut rounds = std::collections::HashSet::new();
        for assignment in &schedule.assignments {
            assert_ne!(
                assignment.track.0,
                assignment.participant.0.replace('P', "T"),
                "own track in the global fallback"
            );
            assert!(assignment.round < 9);
            rounds.insert(assignment.round);
            assert!(seen.insert((assignment.participant.0.clone(), assignment.track.0.clone())));
        }
        assert_eq!(rounds.len(), 9);
    }

    #[test]
    fn group_sizes_must_cover_the_roster() {
        let (people, tracks) = roster(10);
        assert_eq!(
            group_schedule(
                &people,
                &tracks,
                &[5, 4],
                8,
                2,
                42,
                GroupRotation::Participants
            ),
            Err(GroupScheduleError::GroupSizes)
        );
        assert_eq!(
            group_schedule(
                &people,
                &tracks,
                &[5],
                8,
                2,
                42,
                GroupRotation::Participants
            ),
            Err(GroupScheduleError::TooFewGroups)
        );
    }

    fn assert_rotation_valid(
        schedule: &GroupSchedule,
        people: &[ParticipantId],
        tracks: &[TrackSpec],
    ) {
        let rounds = schedule
            .phases
            .iter()
            .map(|phase| phase.rounds)
            .sum::<u32>();
        assert_eq!(schedule.assignments.len(), rounds as usize * people.len());
        let mut seen = HashSet::new();
        for assignment in &schedule.assignments {
            let spec = tracks
                .iter()
                .find(|track| track.code == assignment.track)
                .expect("track exists");
            assert_ne!(spec.owner, assignment.participant, "own track");
            assert!(
                seen.insert((assignment.participant.clone(), assignment.track.clone())),
                "repeat for {} on {}",
                assignment.participant.0,
                assignment.track.0
            );
        }
        for round in 0..rounds {
            let in_round = |pick: fn(&ScheduledAssignment) -> String| {
                schedule
                    .assignments
                    .iter()
                    .filter(|assignment| assignment.round == round)
                    .map(pick)
                    .collect::<HashSet<_>>()
                    .len()
            };
            assert_eq!(in_round(|a| a.participant.0.clone()), people.len());
            assert_eq!(in_round(|a| a.track.0.clone()), tracks.len());
        }
    }

    fn group_of(code: &str) -> usize {
        code[1..].parse::<usize>().unwrap() / 5
    }

    #[test]
    fn a_group_plan_honours_the_seen_ledger() {
        let (people, tracks) = roster(10);
        let seen: Vec<(ParticipantId, TrackCode)> = (0..10)
            .map(|index| (people[index].clone(), tracks[(index + 1) % 10].code.clone()))
            .collect();
        let schedule = group_schedule_with_seen(
            &people,
            &tracks,
            &[5, 5],
            &seen,
            4,
            2,
            42,
            GroupRotation::TrackPools,
        )
        .unwrap();
        assert_rotation_valid(&schedule, &people, &tracks);
        for assignment in &schedule.assignments {
            assert!(
                !seen.iter().any(|(person, track)| {
                    person == &assignment.participant && track == &assignment.track
                }),
                "seen pair planned: {assignment:?}"
            );
        }
    }

    // scenario: Track pools rotate between groups
    #[test]
    fn track_pools_rotate_between_groups() {
        let (people, tracks) = roster(10);
        let schedule = group_schedule(
            &people,
            &tracks,
            &[5, 5],
            8,
            2,
            42,
            GroupRotation::TrackPools,
        )
        .unwrap();
        assert!(schedule.phases.iter().all(|phase| !phase.global_pool));
        assert_rotation_valid(&schedule, &people, &tracks);
        for assignment in &schedule.assignments {
            let phase = (assignment.round / 2) as usize;
            assert_eq!(
                group_of(&assignment.track.0),
                (group_of(&assignment.participant.0) + phase) % 2,
                "round {}",
                assignment.round
            );
        }
    }

    #[test]
    fn merge_resplit_changes_groups_and_keeps_the_invariants() {
        let (people, tracks) = roster(10);
        let schedule = group_schedule(
            &people,
            &tracks,
            &[5, 5],
            8,
            2,
            42,
            GroupRotation::MergeResplit,
        )
        .unwrap();
        assert_rotation_valid(&schedule, &people, &tracks);
        // Phase 1 must re-split inside its local groups. A global-pool
        // fallback means the re-split produced no usable groups, and the
        // fallback would hide that behind the global path (MSW-194).
        assert!(
            !schedule.phases[1].global_pool,
            "phase 1 keeps local groups"
        );
        let partners = |phase: u32| {
            schedule
                .assignments
                .iter()
                .filter(|assignment| assignment.round / 2 == phase)
                .map(|assignment| (assignment.participant.0.clone(), assignment.track.0.clone()))
                .collect::<HashSet<_>>()
        };
        let base: HashSet<_> = partners(0)
            .into_iter()
            .map(|(person, track)| group_of(&person) == group_of(&track))
            .collect();
        assert_eq!(base, HashSet::from([true]), "phase 0 keeps the base groups");
        assert!(
            partners(1)
                .iter()
                .any(|(person, track)| group_of(person) != group_of(track)),
            "a re-split must mix the base groups in phase 1"
        );
    }

    #[test]
    fn resplit_order_depends_on_the_seed() {
        let (people, tracks) = roster(10);
        let first = resplit_groups(&people, &tracks, &[5, 5], 42, 1);
        let again = resplit_groups(&people, &tracks, &[5, 5], 42, 1);
        let second = resplit_groups(&people, &tracks, &[5, 5], 43, 1);
        assert_eq!(first, again, "the re-split is deterministic");
        assert_ne!(first, second, "the seed chooses the re-split");
        for (members, pool) in &first {
            assert_eq!(members.len(), pool.len(), "one track per person");
            for person in members {
                assert!(
                    pool.iter().any(|track| track.owner == *person),
                    "the own track stays with its owner"
                );
            }
        }
    }

    // scenario: An infeasible phase falls back to the global pool
    #[test]
    fn unequal_groups_use_the_global_pool_for_track_pools() {
        let (people, tracks) = roster(9);
        let schedule = group_schedule(
            &people,
            &tracks,
            &[5, 4],
            3,
            1,
            7,
            GroupRotation::TrackPools,
        )
        .unwrap();
        assert_eq!(schedule.phases.len(), 3);
        assert!(!schedule.phases[0].global_pool);
        // A group that cannot fill one phase uses the global pool for that
        // phase. The phase flag is the host warning.
        assert!(schedule.phases[1].global_pool);
        // Groups return in the next phase.
        assert!(!schedule.phases[2].global_pool);
        // The seen ledger is preserved across the fallback.
        assert_rotation_valid(&schedule, &people, &tracks);
    }

    #[test]
    fn rotation_parsing_refuses_rotate_both() {
        for (value, expected) in [
            ("Participants", GroupRotation::Participants),
            ("participants", GroupRotation::Participants),
            ("Track pools", GroupRotation::TrackPools),
            ("track_pools", GroupRotation::TrackPools),
            ("Merge/re-split", GroupRotation::MergeResplit),
            ("merge_resplit", GroupRotation::MergeResplit),
        ] {
            assert_eq!(GroupRotation::parse(value), Some(expected), "{value}");
        }
        for value in ["Both", "rotate both", "Rotate both", "fixed"] {
            assert_eq!(GroupRotation::parse(value), None, "{value}");
        }
        assert_eq!(GroupRotation::default(), GroupRotation::Participants);
    }

    // MSW-071: hierarchical groups.
    const NESTED: [GroupLevel; 2] = [
        GroupLevel::new(4, LevelMovement::WholeGroups),
        GroupLevel::new(3, LevelMovement::WholeGroups),
    ];

    #[test]
    fn nested_groups_keep_the_hard_invariants_for_twenty_people() {
        let (people, tracks) = roster(20);
        let schedule = nested_group_schedule(&people, &tracks, &NESTED, 12, 2, 42).unwrap();
        assert_eq!(schedule.group_sizes, vec![5, 5, 5, 5]);
        assert_eq!(schedule.phases.len(), 6);
        assert!(schedule.phases.iter().all(|phase| !phase.global_pool));
        assert_eq!(schedule.assignments.len(), 240);
        assert_rotation_valid(&schedule, &people, &tracks);
        // A person meets a distinct track in every round, across all levels.
        for assignment in &schedule.assignments {
            assert_ne!(
                assignment.track.0,
                assignment.participant.0.replace('P', "T"),
                "own track"
            );
        }
    }

    fn track_ring(code: &str) -> usize {
        code[1..].parse::<usize>().unwrap() / 5
    }

    fn pair_rings(schedule: &GroupSchedule, round: u32) -> Vec<(String, String, usize, usize)> {
        let ring_by_person: HashMap<String, usize> = schedule
            .assignments
            .iter()
            .filter(|assignment| assignment.round == round)
            .map(|assignment| {
                (
                    assignment.participant.0.clone(),
                    track_ring(&assignment.track.0),
                )
            })
            .collect();
        let mut pairs = Vec::new();
        for group in 0..4 {
            for pair in 0..2 {
                let left = format!("P{:02}", group * 5 + pair * 2);
                let right = format!("P{:02}", group * 5 + pair * 2 + 1);
                pairs.push((
                    left.clone(),
                    right.clone(),
                    ring_by_person[&left],
                    ring_by_person[&right],
                ));
            }
        }
        pairs
    }

    #[test]
    fn a_whole_group_move_keeps_pairs_together() {
        let (people, tracks) = roster(20);
        let schedule = nested_group_schedule(&people, &tracks, &NESTED, 8, 2, 42).unwrap();
        for round in 0..8 {
            for (left, right, left_ring, right_ring) in pair_rings(&schedule, round) {
                assert_eq!(
                    left_ring, right_ring,
                    "{left} and {right} separated in round {round}"
                );
            }
        }
        // A level that moves people lets a pair separate.
        let mixed = [
            GroupLevel::new(4, LevelMovement::Participants),
            GroupLevel::new(3, LevelMovement::WholeGroups),
        ];
        let mut separated = 0;
        for seed in 0..20 {
            let schedule = nested_group_schedule(&people, &tracks, &mixed, 2, 1, seed).unwrap();
            separated += pair_rings(&schedule, 1)
                .into_iter()
                .filter(|(_, _, left, right)| left != right)
                .count();
        }
        assert!(
            separated > 0,
            "a people level must let a pair separate across the rings"
        );
    }

    #[test]
    fn an_infeasible_nested_shape_names_the_level_and_the_reason() {
        let (people, tracks) = roster(20);
        let single = [GroupLevel::new(9, LevelMovement::WholeGroups)];
        let (nine, nine_tracks) = roster(9);
        let error = nested_group_schedule(&nine, &nine_tracks, &single, 3, 1, 42).unwrap_err();
        assert_eq!(
            error,
            GroupScheduleError::Level(GroupConflict::GroupOfOne { level: 1, size: 1 })
        );
        assert!(error.to_string().contains("group level 1"), "{error}");

        let crowded_level = [GroupLevel::new(11, LevelMovement::WholeGroups)];
        let error = nested_group_schedule(&people, &tracks, &crowded_level, 3, 1, 42).unwrap_err();
        assert_eq!(
            error,
            GroupScheduleError::Level(GroupConflict::TooManyChildren {
                level: 1,
                count: 11,
                max: MAX_CHILD_COUNT
            })
        );

        let rings = [GroupLevel::new(4, LevelMovement::WholeGroups)];
        let error = nested_group_schedule(&people, &tracks, &rings, 20, 1, 42).unwrap_err();
        assert_eq!(
            error,
            GroupScheduleError::Level(GroupConflict::NotEnoughTracks {
                level: 1,
                rounds: 20,
                available: 19
            })
        );
        assert!(error.to_string().contains("at most 19"), "{error}");

        let crowded = [
            GroupLevel::new(4, LevelMovement::WholeGroups),
            GroupLevel::new(9, LevelMovement::WholeGroups),
        ];
        let error = nested_group_schedule(&people, &tracks, &crowded, 3, 1, 42).unwrap_err();
        assert_eq!(
            error,
            GroupScheduleError::Level(GroupConflict::MoreChildrenThanPeople {
                level: 2,
                children: 9,
                people: 5
            })
        );
        assert!(error.to_string().contains("group level 2"), "{error}");
    }

    #[test]
    fn the_recommendation_matches_the_roster() {
        let recommendation = recommend_groups(20, 8);
        assert!(recommendation.feasible());
        assert_eq!(recommendation.levels, NESTED.to_vec());

        let single = recommend_groups(9, 4);
        assert_eq!(
            single.levels,
            vec![GroupLevel::new(1, LevelMovement::WholeGroups)]
        );
        assert!(single.feasible());

        let small = recommend_groups(6, 4);
        assert_eq!(small.levels.len(), 1, "three people have no pair level");

        let too_long = recommend_groups(20, 20);
        assert_eq!(
            too_long.conflict,
            Some(GroupConflict::NotEnoughTracks {
                level: 1,
                rounds: 20,
                available: 19
            })
        );
        assert!(!too_long.feasible());

        assert_eq!(
            recommend_groups(40, 12).levels,
            vec![
                GroupLevel::new(4, LevelMovement::WholeGroups),
                GroupLevel::new(5, LevelMovement::WholeGroups)
            ]
        );
    }

    #[test]
    fn the_nested_schedule_is_deterministic() {
        let (people, tracks) = roster(20);
        let first = nested_group_schedule(&people, &tracks, &NESTED, 8, 2, 42).unwrap();
        let again = nested_group_schedule(&people, &tracks, &NESTED, 8, 2, 42).unwrap();
        let other = nested_group_schedule(&people, &tracks, &NESTED, 8, 2, 43).unwrap();
        assert_eq!(first, again);
        assert_ne!(first, other, "the seed chooses the schedule");
        // A flat plan makes no level claim.
        assert_eq!(level_conflict(&[], 20, 8), None);
    }
}

// Kani bounded checks (MSW-135). These helpers are pure. The proofs cover the
// arithmetic that turns a roster into groups and a round count into a cadence.
// Run `scripts/kani.sh`.
#[cfg(kani)]
mod kani_proofs {
    use super::*;

    /// `group_sizes` never loses a participant and never returns more than the
    /// maximum number of groups. The roster bound is 64, well above the
    /// documented maximum of 40.
    #[kani::proof]
    #[kani::unwind(8)]
    fn group_sizes_cover_the_roster() {
        let participants: usize = kani::any();
        kani::assume(participants <= 64);
        let count: u32 = kani::any();
        let size: u32 = kani::any();
        let sizes = group_sizes(participants, count, size);
        let total: u64 = sizes.iter().map(|value| u64::from(*value)).sum();
        kani::assert(total == participants as u64, "no participant disappears");
        kani::assert(
            sizes.len() <= MAX_GROUP_COUNT as usize,
            "the group count stays bounded",
        );
    }

    /// The default cadence stays between one round and the round count, and it
    /// cannot overflow the `rounds + 2` arithmetic inside the documented bound.
    #[kani::proof]
    fn the_default_cadence_stays_in_range() {
        let rounds: u32 = kani::any();
        kani::assume(rounds <= 10_000);
        let cadence = default_cadence(rounds);
        kani::assert(cadence >= 1, "a cadence is at least one round");
        kani::assert(
            cadence <= rounds.max(1),
            "a cadence never exceeds the event",
        );
        let phases = phase_count(rounds, cadence);
        kani::assert(rounds == 0 || phases >= 1, "a started event has a phase");
    }
}

#[cfg(test)]
mod cadence_parity {
    use super::default_cadence;

    /// ui/src/cadence.test.ts checks the same table against the UI copy.
    #[test]
    fn default_cadence_matches_the_ui_table() {
        for (rounds, cadence) in [(1, 1), (2, 1), (8, 2), (11, 3), (20, 5), (30, 8)] {
            assert_eq!(default_cadence(rounds), cadence, "{rounds} rounds");
        }
    }
}
