//! The one expression behind every host-visible count (MSW-285).
//!
//! The bot's status post, the host DTOs, the handover sheet, and the planner
//! all read these functions. A count that two surfaces show has one source
//! here, so a change to the rule changes every surface together.

use std::collections::{HashMap, HashSet};

use swap_core::{AssignmentStatus, Membership, Readiness, Role};
use swap_db::{AssignmentRecord, ExpiryStateRecord, ParticipantRecord, SeenPairRecord};

/// People who are on the roster, including the ones still signing up.
fn on_roster(membership: Membership) -> bool {
    matches!(
        membership,
        Membership::SignedUp | Membership::Seeded | Membership::Active
    )
}

/// People who have not left and are not removed.
fn present(membership: Membership) -> bool {
    !matches!(membership, Membership::Left | Membership::Removed)
}

/// Everyone who joined, never removed. The status post calls this "Joined".
pub fn joined(participants: &[ParticipantRecord]) -> usize {
    participants
        .iter()
        .filter(|participant| on_roster(participant.membership))
        .count()
}

/// People who have not left and are not removed. Fill-ins are people too.
pub fn people(participants: &[ParticipantRecord]) -> usize {
    participants
        .iter()
        .filter(|participant| present(participant.membership))
        .count()
}

/// People with a seed who can edit: participants only, never fill-ins.
pub fn active_seeders(participants: &[ParticipantRecord]) -> usize {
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

/// The people who joined without a seed and can step in.
pub fn fill_ins(participants: &[ParticipantRecord]) -> usize {
    participants
        .iter()
        .filter(|participant| {
            participant.role == Role::FillIn
                && matches!(
                    participant.membership,
                    Membership::Seeded | Membership::Active
                )
        })
        .count()
}

/// The participants a queue can offer a track to.
pub fn queue_people(participants: &[ParticipantRecord]) -> usize {
    participants
        .iter()
        .filter(|participant| {
            participant.membership == Membership::Active && participant.role == Role::Participant
        })
        .count()
}

/// People who paused their own turn. Fill-ins pause too.
pub fn paused(participants: &[ParticipantRecord]) -> usize {
    participants
        .iter()
        .filter(|participant| {
            present(participant.membership) && participant.readiness == Readiness::Paused
        })
        .count()
}

/// The people who hold a track now. Offered, claimed, and overdue all count.
pub fn holding_ids(assignments: &[AssignmentRecord]) -> HashSet<&str> {
    assignments
        .iter()
        .filter(|assignment| {
            // An open offer is not a held track yet. Ready means the person
            // can take a new offer, so an offer does not hide that.
            matches!(
                assignment.status,
                AssignmentStatus::Claimed | AssignmentStatus::Overdue
            )
        })
        .map(|assignment| assignment.participant_id.as_str())
        .collect()
}

/// The people the roster shows as Ready: no track held and no offer strikes.
/// It delegates to `roster_counts`, so the status post and the roster agree.
#[allow(clippy::implicit_hasher)]
pub fn ready(
    participants: &[ParticipantRecord],
    holders: &HashSet<&str>,
    strikes: &HashMap<&str, u32>,
) -> usize {
    roster_counts(participants, holders, &HashSet::new(), strikes).ready
}

/// The strikes map that `ready` reads.
pub fn strikes(states: &[ExpiryStateRecord]) -> HashMap<&str, u32> {
    states
        .iter()
        .map(|state| (state.participant_id.as_str(), state.strikes))
        .collect()
}

/// Claims taken. A claim, a submission, and a claim-then-skip are seen; a
/// pre-claim skip and an expired offer are not. Both DTO names read this.
pub fn claims(seen: &[SeenPairRecord]) -> usize {
    seen.len()
}

/// The most tracks one person can claim. The async cap wins when set;
/// otherwise nobody can claim more than every other track once.
pub fn claim_cap(cap: Option<u32>, tracks: usize) -> usize {
    cap.map(|cap| cap as usize)
        .unwrap_or_else(|| tracks.saturating_sub(1))
}

/// Claims that a person can still take: their cap less the claims they made.
/// Open offers are already out, so they are not waiting.
pub fn waiting_claims(
    participants: &[ParticipantRecord],
    seen: &[SeenPairRecord],
    cap: usize,
    offered: usize,
) -> usize {
    participants
        .iter()
        .filter(|participant| {
            participant.membership == Membership::Active && participant.role == Role::Participant
        })
        .map(|participant| {
            let used = seen
                .iter()
                .filter(|pair| pair.participant_id == participant.user_id)
                .count();
            cap.saturating_sub(used)
        })
        .sum::<usize>()
        .saturating_sub(offered)
}

/// The exchange rounds. A plan fixes them; before a plan, the seed count and
/// the host cap decide. N seeds allow at most N - 1 exchanges.
pub fn exchange_rounds(plan_rounds: Option<u32>, seeds: usize, cap: Option<u32>) -> u32 {
    match plan_rounds {
        Some(rounds) => rounds,
        None => {
            let possible = seeds.saturating_sub(1) as u32;
            cap.map_or(possible, |cap| cap.min(possible))
        }
    }
}

/// All rounds: the seed round R1 plus the exchange rounds.
pub fn total_rounds(
    plan_rounds: Option<u32>,
    seed_round_exists: bool,
    seeds: usize,
    cap: Option<u32>,
) -> u32 {
    let exchanges = exchange_rounds(plan_rounds, seeds, cap);
    if exchanges > 0 {
        exchanges + 1
    } else if seed_round_exists {
        1
    } else {
        0
    }
}

/// Empty cells in a plan: every exchange round has one cell per track.
pub fn plan_gaps(rounds: u32, tracks: usize, planned_cells: usize) -> u32 {
    (rounds as usize)
        .saturating_mul(tracks)
        .saturating_sub(planned_cells) as u32
}

/// How long the event has paused, from the server clock.
pub fn pause_secs(now: i64, paused_at: i64) -> i64 {
    now.saturating_sub(paused_at).max(0)
}

/// The roster totals. One row belongs to one status. A fill-in has its own
/// status, so it never inflates the active, ready, or editing total.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RosterCounts {
    pub active: usize,
    pub ready: usize,
    pub paused: usize,
    pub late: usize,
    pub editing: usize,
    pub expired: usize,
    pub gone: usize,
    pub fill_ins: usize,
}

/// The roster totals that the People page and the status post share (MSW-285).
#[allow(clippy::implicit_hasher)]
pub fn roster_counts(
    participants: &[ParticipantRecord],
    holders: &HashSet<&str>,
    late: &HashSet<&str>,
    strikes: &HashMap<&str, u32>,
) -> RosterCounts {
    let mut counts = RosterCounts::default();
    for participant in participants {
        if !present(participant.membership) {
            counts.gone += 1;
            continue;
        }
        if participant.role == Role::FillIn {
            counts.fill_ins += 1;
            continue;
        }
        counts.active += 1;
        let id = participant.user_id.as_str();
        if participant.readiness == Readiness::Paused {
            counts.paused += 1;
        } else if late.contains(id) {
            counts.late += 1;
        } else if holders.contains(id) {
            counts.editing += 1;
        } else if strikes.get(id).copied().unwrap_or(0) > 0 {
            counts.expired += 1;
        } else {
            counts.ready += 1;
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{HashMap, HashSet};

    fn participant(role: Role, membership: Membership) -> ParticipantRecord {
        ParticipantRecord {
            event_id: "evt".to_string(),
            user_id: "user".to_string(),
            display_name: "User".to_string(),
            role,
            membership,
            readiness: Readiness::Ready,
            timezone: "UTC".to_string(),
            max_handoffs: 1,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn a_present_fill_in_is_its_own_total_not_an_active_person() {
        let counts = roster_counts(
            &[participant(Role::FillIn, Membership::Active)],
            &HashSet::new(),
            &HashSet::new(),
            &HashMap::new(),
        );
        assert_eq!(counts.fill_ins, 1);
        assert_eq!(counts.active, 0);
    }

    #[test]
    fn a_left_fill_in_is_gone_not_a_fill_in() {
        let counts = roster_counts(
            &[participant(Role::FillIn, Membership::Left)],
            &HashSet::new(),
            &HashSet::new(),
            &HashMap::new(),
        );
        assert_eq!(counts.gone, 1);
        assert_eq!(counts.fill_ins, 0);
        assert_eq!(counts.active, 0);
    }
}
