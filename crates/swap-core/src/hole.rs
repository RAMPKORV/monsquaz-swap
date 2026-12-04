//! A classic hole: a planned turn that cannot happen (D-052).
//!
//! The round opens for every planned person who can take a track. The cell of
//! a person who cannot take one becomes a hole. The hole records the reason
//! and starts the fill-in flow. A hole does not mark the pair seen, because
//! the person never received the track.

use crate::state::{Membership, Readiness};

/// Why a planned classic turn became a hole.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HoleReason {
    /// The person left or the host removed them (D-051, D-058).
    Left,
    /// The person is not active yet, or paused their turns.
    Paused,
    /// The person signed up without a seed, so they became a fill-in.
    NoSeed,
    /// The person reached the claim cap.
    CapReached,
}

impl HoleReason {
    /// The stable code that the audit log and the host UI use.
    pub fn code(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Paused => "paused",
            Self::NoSeed => "no_seed",
            Self::CapReached => "cap_reached",
        }
    }

    /// Read a reason code back. An unknown code is not a hole reason.
    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "left" => Some(Self::Left),
            "paused" => Some(Self::Paused),
            "no_seed" => Some(Self::NoSeed),
            "cap_reached" => Some(Self::CapReached),
            _ => None,
        }
    }
}

/// The reason why a planned person cannot take the turn, or `None` when the
/// round can offer it. The first reason in the list wins, so the host sees the
/// most fundamental fact. A claim cap of 0 means no cap.
pub fn round_hole_reason(
    membership: Membership,
    readiness: Readiness,
    has_seed: bool,
    seen: u32,
    claim_cap: u32,
) -> Option<HoleReason> {
    if matches!(membership, Membership::Left | Membership::Removed) {
        return Some(HoleReason::Left);
    }
    if membership != Membership::Active || readiness != Readiness::Ready {
        return Some(HoleReason::Paused);
    }
    if !has_seed {
        return Some(HoleReason::NoSeed);
    }
    if claim_cap > 0 && seen >= claim_cap {
        return Some(HoleReason::CapReached);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_left_person_is_a_hole_before_any_other_reason() {
        assert_eq!(
            round_hole_reason(Membership::Left, Readiness::Paused, false, 9, 1),
            Some(HoleReason::Left)
        );
        assert_eq!(
            round_hole_reason(Membership::Removed, Readiness::Ready, true, 0, 0),
            Some(HoleReason::Left)
        );
    }

    #[test]
    fn a_paused_or_unready_person_is_a_hole() {
        assert_eq!(
            round_hole_reason(Membership::Active, Readiness::Paused, true, 0, 3),
            Some(HoleReason::Paused)
        );
        assert_eq!(
            round_hole_reason(Membership::Seeded, Readiness::Ready, true, 0, 3),
            Some(HoleReason::Paused)
        );
    }

    #[test]
    fn a_person_without_a_seed_is_a_hole() {
        assert_eq!(
            round_hole_reason(Membership::Active, Readiness::Ready, false, 0, 3),
            Some(HoleReason::NoSeed)
        );
    }

    #[test]
    fn a_person_at_the_claim_cap_is_a_hole_and_zero_means_no_cap() {
        assert_eq!(
            round_hole_reason(Membership::Active, Readiness::Ready, true, 2, 2),
            Some(HoleReason::CapReached)
        );
        assert_eq!(
            round_hole_reason(Membership::Active, Readiness::Ready, true, 5, 0),
            None
        );
    }

    #[test]
    fn a_ready_seeded_person_below_the_cap_is_no_hole() {
        assert_eq!(
            round_hole_reason(Membership::Active, Readiness::Ready, true, 1, 2),
            None
        );
    }
}

#[cfg(test)]
mod code_tests {
    use super::HoleReason;

    #[test]
    fn every_hole_reason_round_trips_through_its_code() {
        for reason in [
            HoleReason::Left,
            HoleReason::Paused,
            HoleReason::NoSeed,
            HoleReason::CapReached,
        ] {
            assert_eq!(HoleReason::from_code(reason.code()), Some(reason));
        }
        assert_eq!(HoleReason::from_code(""), None);
        assert_eq!(HoleReason::from_code("unknown"), None);
    }
}
