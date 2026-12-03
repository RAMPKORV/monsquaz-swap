//! The independent plan check before the roster lock (MSW-107).
//!
//! The planner is untrusted. `swap-plan-check::check_plan` checks the stored
//! plan before `start_event` locks it. When a strict round cannot be complete,
//! `find_hall_certificate` names the blocking tracks and the people who can
//! still take them, and the ported verified verifier checks that certificate.
//!
//! For a strict plan with one track per person, every earlier round is a
//! Latin rectangle row, and a Latin rectangle always extends, so a Hall
//! violation needs a non-standard input. The certificate is the explanation
//! for that case, not a routine path.

use std::collections::{BTreeMap, BTreeSet};

use swap_db::PlanAssignmentRecord;
use swap_plan_check::{
    Assignment, MAX_ASSIGNMENTS, MAX_PEOPLE, MAX_ROUNDS, MAX_TRACKS, PlanInput, PlanReject, Policy,
    check_plan, find_hall_certificate,
};

/// Why the plan cannot be locked. `tracks` and `eligible` are set when a
/// verified Hall certificate explains an incomplete round: the tracks have
/// fewer eligible people than tracks, and `eligible` names all of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanBlock {
    /// The round number as people see it (R2 is the first exchange round).
    pub round_no: u32,
    pub reason: String,
    pub tracks: Vec<String>,
    pub eligible: Vec<String>,
    /// The empty cells when the plan has gaps (MSW-217).
    pub holes: Vec<PlanHole>,
}

/// One empty planned cell: a round and the track that has no holder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanHole {
    /// The round number as people see it (R2 is the first exchange round).
    pub round_no: u32,
    pub track_code: String,
    /// The host name of the track, "Mira's track" (D-113, D-122).
    pub label: String,
}

/// The host name of one track: its seed owner (D-113).
fn label_of(lock: &LockInput<'_>, track: &str) -> String {
    lock.owners
        .get(track)
        .and_then(|owner| lock.names.get(owner))
        .map(|name| crate::copy::possessive_track(name))
        .unwrap_or_else(|| "a track with no known owner".to_string())
}

impl std::fmt::Display for PlanBlock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if !self.holes.is_empty() && self.tracks.is_empty() {
            write!(
                f,
                "R{:02} cannot be locked: {}. {} {} empty. Fill the cells, or confirm that they stay empty.",
                self.round_no,
                self.reason,
                cell_list(&self.holes),
                if self.holes.len() == 1 { "is" } else { "are" }
            )
        } else {
            write!(
                f,
                "R{:02} cannot be locked: {}.",
                self.round_no, self.reason
            )?;
            if self.tracks.is_empty() {
                write!(f, " Generate the schedule again.")
            } else {
                let people = if self.eligible.is_empty() {
                    "nobody".to_string()
                } else {
                    self.eligible.join(", ")
                };
                write!(
                    f,
                    " Tracks {} can go only to {people}. Use fewer rounds or change the participants, then generate the schedule again.",
                    self.tracks.join(", ")
                )
            }
        }
    }
}

/// The first cells in a readable list. A long plan names six cells and counts
/// the rest; the full list travels in `PlanBlock::holes`.
fn cell_list(holes: &[PlanHole]) -> String {
    let shown: Vec<String> = holes
        .iter()
        .take(6)
        .map(|hole| format!("R{:02} {}", hole.round_no, hole.label))
        .collect();
    let mut list = shown.join(", ");
    if holes.len() > shown.len() {
        list.push_str(&format!(" and {} more", holes.len() - shown.len()));
    }
    list
}

/// The roster and plan that the lock check reads.
pub(crate) struct LockInput<'a> {
    pub assignments: &'a [PlanAssignmentRecord],
    pub rounds: u32,
    pub active: &'a BTreeSet<String>,
    pub owners: &'a BTreeMap<String, String>,
    pub names: &'a BTreeMap<String, String>,
    pub departed: &'a BTreeSet<String>,
    pub allow_gaps: bool,
    /// The host confirmed that the empty cells stay empty (MSW-217).
    pub accept_gaps: bool,
    /// The nested group shape (MSW-071). An empty list makes no level claim.
    pub levels: &'a [swap_core::GroupLevel],
}

/// Check the plan with the independent checker. `Ok` also covers a plan that
/// the checker cannot represent; `validate_plan_assignments` still runs.
pub(crate) fn check_before_lock(lock: &LockInput<'_>) -> Result<(), PlanBlock> {
    // MSW-071: a nested level that cannot hold the plan is a level-shaped
    // conflict. The host sees it in the preview, before the lock.
    if let Some(conflict) = swap_core::level_conflict(lock.levels, lock.active.len(), lock.rounds) {
        return Err(PlanBlock {
            round_no: 2,
            reason: conflict.to_string(),
            tracks: Vec::new(),
            eligible: Vec::new(),
            holes: Vec::new(),
        });
    }
    // MSW-217: an empty cell is never locked in silence. The host must confirm
    // the empty cells with one explicit action.
    let holes = if lock.accept_gaps {
        Vec::new()
    } else {
        find_holes(lock)
    };
    let Some((input, people, tracks)) = plan_input(lock) else {
        return refuse_holes(holes);
    };
    let reject = match check_plan(&input) {
        Ok(()) => return refuse_holes(holes),
        Err(reject) => reject,
    };
    let name = |index: u16| {
        let id = &people[index as usize];
        lock.names.get(id).cloned().unwrap_or_else(|| id.clone())
    };
    let (round, reason) = describe(reject);
    let mut block = PlanBlock {
        round_no: round as u32 + 2,
        reason: reason.to_string(),
        tracks: Vec::new(),
        eligible: Vec::new(),
        holes: Vec::new(),
    };
    if matches!(
        reject,
        PlanReject::MissingParticipant { .. } | PlanReject::MissingTrack { .. }
    ) {
        if let Some(cert) = find_hall_certificate(&input, round) {
            block.reason = "no complete round exists".to_string();
            // `tracks` is a host list: it names each track by its seed owner.
            block.tracks = cert.tracks[..cert.tracks_len]
                .iter()
                .map(|&track| label_of(lock, &tracks[track as usize]))
                .collect();
            block.eligible = cert.neighbors[..cert.neighbors_len]
                .iter()
                .map(|&person| name(person))
                .collect();
        } else if !holes.is_empty() {
            let first = holes[0].round_no;
            block.round_no = first;
            block.reason = hole_reason(holes.len());
        }
    }
    block.holes = holes;
    Err(block)
}

fn hole_reason(count: usize) -> String {
    if count == 1 {
        "1 cell is empty".to_string()
    } else {
        format!("{count} cells are empty")
    }
}

fn refuse_holes(holes: Vec<PlanHole>) -> Result<(), PlanBlock> {
    match holes.first() {
        None => Ok(()),
        Some(first) => {
            let round_no = first.round_no;
            let reason = hole_reason(holes.len());
            Err(PlanBlock {
                round_no,
                reason,
                tracks: Vec::new(),
                eligible: Vec::new(),
                holes,
            })
        }
    }
}

/// Every planned cell without a holder, in round then track order. The set of
/// tracks matches the independent checker: a track whose owner is still known.
pub(crate) fn find_holes(lock: &LockInput<'_>) -> Vec<PlanHole> {
    let known = |id: &String| lock.active.contains(id) || lock.departed.contains(id);
    let mut holes = Vec::new();
    for round in 0..lock.rounds {
        for (track, owner) in lock.owners {
            if !known(owner) {
                continue;
            }
            let filled = lock
                .assignments
                .iter()
                .any(|assignment| assignment.round == round && &assignment.track_code == track);
            if !filled {
                holes.push(PlanHole {
                    round_no: round + 2,
                    track_code: track.clone(),
                    label: label_of(lock, track),
                });
            }
        }
    }
    holes
}

fn describe(reject: PlanReject) -> (usize, &'static str) {
    match reject {
        PlanReject::OwnTrack { round, .. } => (round, "a person gets their own track"),
        PlanReject::RepeatedPair { round, .. } => (round, "a person gets a track a second time"),
        PlanReject::DuplicateParticipantInRound { round, .. } => {
            (round, "the round gives one person two tracks")
        }
        PlanReject::DuplicateTrackInRound { round, .. } => {
            (round, "the round gives one track to two people")
        }
        PlanReject::MissingParticipant { round, .. } => (round, "the round leaves a person out"),
        PlanReject::MissingTrack { round, .. } => (round, "the round leaves a track out"),
        PlanReject::UnknownParticipant { round, .. } | PlanReject::UnknownTrack { round, .. } => (
            round,
            "the plan names a person or a track outside the event",
        ),
        _ => (0, "the plan does not match the event"),
    }
}

/// Map the plan to the dense checker input. `None` means that the checker
/// cannot represent the plan.
fn plan_input(lock: &LockInput<'_>) -> Option<(PlanInput, Vec<String>, Vec<String>)> {
    // shortcut: a plan above 16 people, tracks, or rounds skips the independent check, upgrade when an event above 16 people is supported.
    let known = |id: &String| lock.active.contains(id) || lock.departed.contains(id);
    let people: Vec<String> = lock
        .active
        .iter()
        .chain(
            lock.assignments
                .iter()
                .map(|assignment| &assignment.participant_id)
                .filter(|id| lock.departed.contains(*id)),
        )
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    let tracks: Vec<String> = lock
        .owners
        .iter()
        .filter(|(_, owner)| known(owner))
        .map(|(track, _)| track.clone())
        .collect();
    let rounds = lock.rounds as usize;
    if people.len() > MAX_PEOPLE || tracks.len() > MAX_TRACKS || rounds > MAX_ROUNDS {
        return None;
    }
    let mut input = PlanInput {
        active_people_len: people.len(),
        active_tracks_len: tracks.len(),
        rounds_len: rounds,
        policy: Policy::Strict,
        ..PlanInput::default()
    };
    let person_index = |id: &str| people.iter().position(|person| person == id);
    for (index, _) in people.iter().enumerate() {
        input.active_people[index] = index as u16;
    }
    let mut free_track = false;
    for (index, track) in tracks.iter().enumerate() {
        input.active_tracks[index] = index as u16;
        let owner = &lock.owners[track];
        input.owners[index] = match person_index(owner) {
            Some(person) if lock.active.contains(owner) => person as u16,
            Some(person) => {
                free_track = true;
                person as u16
            }
            // A seed whose owner left keeps circulating; no person owns it.
            None => {
                free_track = true;
                1_000 + index as u16
            }
        };
    }
    if lock.allow_gaps || lock.accept_gaps || !lock.departed.is_empty() || free_track {
        input.policy = Policy::Flexible;
    }
    for assignment in lock.assignments {
        let round = assignment.round as usize;
        let participant = person_index(&assignment.participant_id)?;
        let track = tracks
            .iter()
            .position(|code| code == &assignment.track_code)?;
        if round >= rounds || input.rounds[round].len >= MAX_ASSIGNMENTS {
            return None;
        }
        let slot = input.rounds[round].len;
        input.rounds[round].assignments[slot] = Assignment::new(participant as u16, track as u16);
        input.rounds[round].len += 1;
    }
    Some((input, people, tracks))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(round: u32, track: &str, participant: &str) -> PlanAssignmentRecord {
        PlanAssignmentRecord {
            event_id: "e".to_string(),
            plan_version: 1,
            round,
            track_code: track.to_string(),
            participant_id: participant.to_string(),
        }
    }

    fn check(
        assignments: &[PlanAssignmentRecord],
        owners: &[(&str, &str)],
    ) -> Result<(), PlanBlock> {
        let active: BTreeSet<String> = ["a", "b", "c"].iter().map(|id| id.to_string()).collect();
        let owners: BTreeMap<String, String> = owners
            .iter()
            .map(|(track, owner)| (track.to_string(), owner.to_string()))
            .collect();
        let names: BTreeMap<String, String> = [("a", "Ann"), ("b", "Bo"), ("c", "Cy")]
            .iter()
            .map(|(id, name)| (id.to_string(), name.to_string()))
            .collect();
        check_before_lock(&LockInput {
            assignments,
            rounds: 2,
            active: &active,
            owners: &owners,
            names: &names,
            departed: &BTreeSet::new(),
            allow_gaps: false,
            accept_gaps: false,
            levels: &[],
        })
    }

    const OWNERS: [(&str, &str); 3] = [("SA", "a"), ("SB", "b"), ("SC", "c")];

    #[test]
    fn a_complete_plan_passes() {
        let plan = [
            row(0, "SA", "b"),
            row(0, "SB", "c"),
            row(0, "SC", "a"),
            row(1, "SA", "c"),
            row(1, "SB", "a"),
            row(1, "SC", "b"),
        ];
        assert_eq!(check(&plan, &OWNERS), Ok(()));
    }

    #[test]
    fn a_repeat_is_refused_with_its_round() {
        let plan = [
            row(0, "SA", "b"),
            row(0, "SB", "c"),
            row(0, "SC", "a"),
            row(1, "SA", "b"),
            row(1, "SB", "a"),
            row(1, "SC", "c"),
        ];
        let block = check(&plan, &OWNERS).unwrap_err();
        assert_eq!(block.round_no, 3);
        assert!(block.tracks.is_empty());
    }

    #[test]
    fn a_missing_cell_is_named_before_the_independent_check() {
        let plan = [
            row(0, "SA", "b"),
            row(0, "SB", "c"),
            row(0, "SC", "a"),
            row(1, "SA", "c"),
            row(1, "SB", "a"),
        ];
        let block = check(&plan, &OWNERS).unwrap_err();
        assert_eq!(block.round_no, 3);
        assert_eq!(block.holes.len(), 1);
        assert_eq!(block.holes[0].track_code, "SC");
        assert!(block.to_string().contains("R03 Cy's track"), "{block}");

        let active: BTreeSet<String> = ["a", "b", "c"].iter().map(|id| id.to_string()).collect();
        let owners: BTreeMap<String, String> = OWNERS
            .iter()
            .map(|(track, owner)| (track.to_string(), owner.to_string()))
            .collect();
        let names: BTreeMap<String, String> = [("a", "Ann"), ("b", "Bo"), ("c", "Cy")]
            .iter()
            .map(|(id, name)| (id.to_string(), name.to_string()))
            .collect();
        assert_eq!(
            check_before_lock(&LockInput {
                assignments: &plan,
                rounds: 2,
                active: &active,
                owners: &owners,
                names: &names,
                departed: &BTreeSet::new(),
                allow_gaps: true,
                accept_gaps: true,
                levels: &[],
            }),
            Ok(())
        );
    }

    #[test]
    fn an_incomplete_feasible_round_names_no_certificate() {
        let plan = [
            row(0, "SA", "b"),
            row(0, "SB", "c"),
            row(0, "SC", "a"),
            row(1, "SA", "c"),
        ];
        let block = check(&plan, &OWNERS).unwrap_err();
        assert_eq!(block.round_no, 3);
        assert!(block.tracks.is_empty(), "R03 can still be complete");
    }

    // scenario: The plan check explains a round that cannot be complete
    #[test]
    fn an_infeasible_round_names_the_tracks_and_the_eligible_people() {
        // Ann seeded two tracks. Three tracks, two people besides the
        // owners: R02 cannot cover every track.
        let owners = [("SA", "a"), ("SB", "b"), ("SC", "a"), ("SD", "c")];
        let plan = [row(0, "SA", "b"), row(0, "SB", "c"), row(0, "SD", "a")];
        let block = check(&plan, &owners).unwrap_err();
        assert_eq!(block.round_no, 2);
        assert_eq!(block.reason, "no complete round exists");
        let mut tracks = block.tracks.clone();
        tracks.sort();
        // D-113: the host list names each track by its seed owner.
        assert_eq!(
            tracks,
            vec!["Ann's track", "Ann's track", "Bo's track", "Cy's track"]
        );
        let mut eligible = block.eligible.clone();
        eligible.sort();
        assert_eq!(
            eligible,
            vec!["Ann".to_string(), "Bo".to_string(), "Cy".to_string()],
            "every person who can take the named tracks is listed"
        );
        assert!(block.eligible.len() < block.tracks.len());
        assert!(block.to_string().contains("can go only to"));
    }

    // MSW-071: a nested level that cannot hold the plan blocks the lock.
    #[test]
    fn a_level_shape_that_cannot_hold_the_plan_blocks_the_lock() {
        let plan = [
            row(0, "SA", "b"),
            row(0, "SB", "c"),
            row(0, "SC", "a"),
            row(1, "SA", "c"),
            row(1, "SB", "a"),
            row(1, "SC", "b"),
        ];
        let active: BTreeSet<String> = ["a", "b", "c"].iter().map(|id| id.to_string()).collect();
        let owners: BTreeMap<String, String> = OWNERS
            .iter()
            .map(|(track, owner)| (track.to_string(), owner.to_string()))
            .collect();
        let names: BTreeMap<String, String> = BTreeMap::new();
        let levels = [swap_core::GroupLevel::new(
            3,
            swap_core::LevelMovement::WholeGroups,
        )];
        let block = check_before_lock(&LockInput {
            assignments: &plan,
            rounds: 2,
            active: &active,
            owners: &owners,
            names: &names,
            departed: &BTreeSet::new(),
            allow_gaps: false,
            accept_gaps: false,
            levels: &levels,
        })
        .unwrap_err();
        assert_eq!(block.round_no, 2);
        assert_eq!(
            block.reason,
            "group level 1 leaves a group of 1; a group needs at least two people to swap"
        );
        assert!(block.holes.is_empty());
        assert!(
            block
                .to_string()
                .contains("group level 1 leaves a group of 1"),
            "{block}"
        );
    }
}
