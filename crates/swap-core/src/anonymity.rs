//! Type-level anonymity (MSW-105, D-037).
//!
//! Before the reveal, the host may see the seed owner, a title, a comment, or
//! another person's data. This module makes that a type:
//!
//! - [`HostOnly`] wraps a value that only the host may see. It has no
//!   participant form: it does not implement [`serde::Serialize`].
//! - [`Participant`] wraps a value that is already safe for a participant. The
//!   only constructor requires a serializable value, so a `HostOnly` cannot
//!   enter.
//! - [`Revealed`] is the capability that the reveal transition mints. It is
//!   the only way to move a `HostOnly` value into a participant value.
//!
//! The tuple fields are private. Code outside this crate cannot build these
//! wrappers with a struct literal; it must use the constructors below.

use std::ops::Deref;

use serde::Serialize;

use crate::{AssignmentStatus, EventState};

/// A value that only the host may see before the reveal.
///
/// `HostOnly` deliberately implements no participant-facing trait. It has no
/// `Serialize`, `Display`, or `Deref`, so a host-only value cannot reach a
/// participant DTO, a Discord payload, or a JSON surface by accident.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostOnly<T>(T);

impl<T> HostOnly<T> {
    /// Wrap a host-only value at the host boundary.
    #[must_use]
    pub fn new(value: T) -> Self {
        Self(value)
    }

    /// Read the value for a host surface. The host may see it before the
    /// reveal; a participant surface must not call this.
    #[must_use]
    pub fn host_only(&self) -> &T {
        &self.0
    }

    /// Read the value at the reveal. The reveal transition mints the
    /// [`Revealed`] capability; before that instant the value stays host-only.
    #[must_use]
    pub fn at_reveal(self, _capability: &Revealed) -> T {
        self.0
    }
}

/// The capability that only the reveal transition holds.
///
/// The transition mints it for the state that it is about to commit. A caller
/// cannot build it with a struct literal, because its field is private.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Revealed(());

impl Revealed {
    /// Mint the capability for a revealed event.
    ///
    /// Returns `None` before the reveal, so a pre-reveal caller receives no
    /// capability to unwrap a [`HostOnly`] value.
    #[must_use]
    pub fn of(state: EventState) -> Option<Self> {
        matches!(state, EventState::Reveal | EventState::Archived).then_some(Self(()))
    }
}

/// A value that is already safe for a participant.
///
/// [`Participant::of`] is the only constructor. It accepts a serializable
/// value, and [`HostOnly`] refuses that form, so a host-only value cannot be
/// placed inside a participant value.
///
/// The doctest is the proof:
///
/// ```compile_fail
/// use swap_core::anonymity::{HostOnly, Participant};
///
/// let owner = HostOnly::new("the seed owner".to_string());
/// // A host-only value cannot become a participant value.
/// let leak = Participant::of(owner);
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Participant<T>(T);

impl<T: Serialize> Participant<T> {
    /// Wrap a value that is already safe for a participant.
    #[must_use]
    pub fn of(value: T) -> Self {
        Self(value)
    }
}

impl<T> Participant<T> {
    /// Read the participant-safe value.
    #[must_use]
    pub fn get(&self) -> &T {
        &self.0
    }

    /// Unwrap the participant-safe value.
    #[must_use]
    pub fn into_inner(self) -> T {
        self.0
    }
}

/// A participant value is already safe, so reading through it is allowed.
/// This keeps a projection call site unchanged when the payload becomes typed.
impl<T> Deref for Participant<T> {
    type Target = T;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

/// One turn that a person holds, as a participant may see it.
///
/// It carries the opaque track code, the round, the state, and the due time.
/// It never carries the seed owner, a title, a comment, or another person's
/// data.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HeldTurn {
    pub track_code: String,
    /// The round as people see it: R2 is the first exchange round.
    pub round_no: u32,
    pub status: AssignmentStatus,
    pub due_at: Option<i64>,
    /// The host added the current version after the deadline (MSW-201).
    pub late_added_by_host: bool,
}

/// The claim payload: the track that the person has just claimed.
///
/// Every value belongs to the claimant. It never names the seed owner, a
/// title, or another contributor (invariant 3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClaimPayload {
    pub assignment_id: String,
    pub track_code: String,
    pub filename: String,
}

/// The reveal DM text for one participant.
///
/// The text is built from host-only identity (owner and title). Only the
/// reveal capability turns it into a participant value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RevealDmText {
    pub content: String,
}

impl RevealDmText {
    /// Compose the reveal DM. The identity text is host-only until the reveal
    /// transition mints the capability.
    #[must_use]
    pub fn at_reveal(text: HostOnly<String>, capability: &Revealed) -> Participant<Self> {
        Participant::of(Self {
            content: text.at_reveal(capability),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reveal_capability_exists_only_after_the_reveal() {
        assert!(Revealed::of(EventState::Active).is_none());
        assert!(Revealed::of(EventState::Paused).is_none());
        assert!(Revealed::of(EventState::ScheduleReview).is_none());
        assert!(Revealed::of(EventState::Reveal).is_some());
        assert!(Revealed::of(EventState::Archived).is_some());
    }

    #[test]
    fn a_host_only_value_needs_the_capability() {
        let owner = HostOnly::new("the seed owner".to_string());
        let capability = Revealed::of(EventState::Reveal).unwrap();
        assert_eq!(owner.at_reveal(&capability), "the seed owner");
    }

    #[test]
    fn a_participant_value_keeps_its_wire_form() {
        let turn = Participant::of(HeldTurn {
            track_code: "S7F3A".to_string(),
            round_no: 2,
            status: AssignmentStatus::Claimed,
            due_at: Some(1_764_412_800),
            late_added_by_host: false,
        });
        assert_eq!(turn.track_code, "S7F3A");
        assert_eq!(turn.round_no, 2);
    }

    #[test]
    fn a_reveal_dm_is_built_only_at_the_reveal() {
        let text = HostOnly::new("Album is live.".to_string());
        let capability = Revealed::of(EventState::Reveal).unwrap();
        let dm = RevealDmText::at_reveal(text, &capability);
        assert_eq!(dm.content, "Album is live.");
    }
}
