//! The alt-account link (D-058, MSW-116).
//!
//! The host picks a participant and a second account of the same person from
//! the roster. The link merges two sets for every later offer decision:
//!
//! * the seen set: a track that either account has seen is never offered to
//!   either account;
//! * the own-track set: a track that either account seeded is never offered to
//!   either account.
//!
//! The merge is a read, never a copy of rows. The seen ledger therefore stays
//! the receipt of the account that received the track, and an unlink restores
//! the previous state without an undo step. A plan cell that the link makes a
//! repeat or an own track becomes a gap when its round opens, so the link
//! never blocks a round (D-052).
//!
//! The link never moves a turn, a seed, or a credit, and it never appears in
//! participant-facing text. Only the host reads it.

use swap_core::{EventState, Membership};
use swap_db::{AuditRepo, Db, EventRepo, LinkRepo, ParticipantRepo, SeenRepo, TrackRepo};

use crate::engine::{EngineError, begin, commit};

/// Why a link or an unlink was refused. Every text names the reason and the
/// next step for the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkOutcome {
    /// The participant that the host picked.
    pub participant_id: String,
    /// The second account that is now linked.
    pub linked_id: String,
}

/// Link a second account to a participant. Both accounts must be in the
/// roster, because the host picks both from the roster and types no id.
pub fn link_accounts(
    db: &Db,
    event_id: &str,
    participant_id: &str,
    linked_id: &str,
    now: i64,
) -> Result<LinkOutcome, EngineError> {
    if participant_id == linked_id {
        return Err(EngineError::LinkSameAccount);
    }
    let transaction = begin(db)?;
    let event = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if matches!(event.state, EventState::Reveal | EventState::Archived) {
        return Err(EngineError::WrongEventState {
            action: "link an account",
            state: event.state,
            expected: "draft, signup, schedule review, active, or paused",
        });
    }
    let participant = in_roster(&transaction, event_id, participant_id)?;
    let linked = in_roster(&transaction, event_id, linked_id)?;
    for (user_id, membership) in [
        (&participant.user_id, participant.membership),
        (&linked.user_id, linked.membership),
    ] {
        if matches!(membership, Membership::Left | Membership::Removed) {
            return Err(EngineError::LinkAccountOut(user_id.clone()));
        }
    }
    if let Some(open) = LinkRepo::active_for(&transaction, event_id, participant_id)? {
        let other = if open.participant_id == participant_id {
            open.linked_id.clone()
        } else {
            open.participant_id.clone()
        };
        if other != linked_id {
            return Err(EngineError::LinkAlreadyLinked(participant_id.to_string()));
        }
    }
    if let Some(open) = LinkRepo::active_for(&transaction, event_id, linked_id)?
        && open.participant_id != participant_id
        && open.linked_id != participant_id
    {
        return Err(EngineError::LinkAccountBusy(linked_id.to_string()));
    }
    LinkRepo::link(&transaction, event_id, participant_id, linked_id, now)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Alt account linked",
        Some(&participant.display_name),
        &serde_json::json!({
            "participantId": participant_id,
            "linkedId": linked_id,
            "linkedName": linked.display_name,
        })
        .to_string(),
    )?;
    commit(transaction)?;
    Ok(LinkOutcome {
        participant_id: participant_id.to_string(),
        linked_id: linked_id.to_string(),
    })
}

/// Unlink the second account of a participant. The seen ledger is untouched,
/// so the two accounts fall back to their own sets.
pub fn unlink_accounts(
    db: &Db,
    event_id: &str,
    user_id: &str,
    now: i64,
) -> Result<(), EngineError> {
    let transaction = begin(db)?;
    let event = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if matches!(event.state, EventState::Reveal | EventState::Archived) {
        return Err(EngineError::WrongEventState {
            action: "unlink an account",
            state: event.state,
            expected: "draft, signup, schedule review, active, or paused",
        });
    }
    let Some(open) = LinkRepo::active_for(&transaction, event_id, user_id)? else {
        return Err(EngineError::LinkNotFound(user_id.to_string()));
    };
    let (main, second) = if open.participant_id == user_id {
        (open.participant_id.clone(), open.linked_id.clone())
    } else {
        (open.linked_id.clone(), open.participant_id.clone())
    };
    LinkRepo::unlink(&transaction, event_id, user_id, now)?;
    let subject = ParticipantRepo::get(&transaction, event_id, &main)?
        .map(|participant| participant.display_name)
        .unwrap_or_else(|| main.clone());
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Host",
        "Alt account unlinked",
        Some(&subject),
        &serde_json::json!({
            "participantId": main,
            "linkedId": second,
        })
        .to_string(),
    )?;
    commit(transaction)?;
    Ok(())
}

/// True when any account of the person has seen the track. The seen ledger
/// stays per account; the union is the rule.
pub(crate) fn has_seen(
    conn: &swap_db::Connection,
    event_id: &str,
    track_code: &str,
    user_id: &str,
) -> Result<bool, EngineError> {
    for account in LinkRepo::accounts(conn, event_id, user_id)? {
        if SeenRepo::has(conn, event_id, track_code, &account)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// True when any account of the person seeded the track.
pub(crate) fn owns_track(
    conn: &swap_db::Connection,
    event_id: &str,
    track_code: &str,
    user_id: &str,
) -> Result<bool, EngineError> {
    let Some(track) = TrackRepo::get(conn, event_id, track_code)? else {
        return Ok(false);
    };
    Ok(LinkRepo::accounts(conn, event_id, user_id)?.contains(&track.owner_id))
}

fn in_roster(
    conn: &swap_db::Connection,
    event_id: &str,
    user_id: &str,
) -> Result<swap_db::ParticipantRecord, EngineError> {
    ParticipantRepo::get(conn, event_id, user_id)?
        .ok_or_else(|| EngineError::ParticipantNotFound(user_id.to_string()))
}
