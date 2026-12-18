//! Change the length of a round that has not opened (MSW-114).
//!
//! The plan locks at the roster lock, so a host whose group needs more time
//! has no other move. This module changes the round length from the next
//! unopened round onward. It keeps the plan, the assignments, and every
//! opened round untouched. It writes one audit entry and one announcement.
//!
//! The length must hold the phase chain of a round. In classic mode the claim
//! deadline of an offer is the round deadline, so the round must last at least
//! the claim window. In queue mode the round is the edit window after a claim,
//! so one hour is enough.

use swap_core::{RoundKind, RoundStatus};
use swap_db::{AuditRepo, Connection, EventRepo, PlanRepo, RoundRepo};

use crate::delivery::enqueue_effect;
use crate::effects::Effect;
use crate::engine::{EngineError, begin_transition, commit, load_event, parse_settings};
use crate::settings::EventSettings;
use crate::settings_update::SettingsLock;
use crate::status_post;

/// The shortest queue round: one hour to edit and submit after a claim.
pub const MIN_ROUND_SECS: i64 = 60 * 60;

/// The longest allowed round. The setup range ends at fourteen days.
pub const MAX_ROUND_SECS: i64 = 14 * 24 * 60 * 60;

/// Why the host changed the length. The host picks one from this short list,
/// and the audit entry carries it. Nobody types it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoundLengthReason {
    /// The old round was too short for the group.
    TooShort,
    /// A holiday takes time from the group.
    Holiday,
    /// The group asked for more time.
    #[default]
    GroupNeedsTime,
    /// Any other reason.
    Other,
}

impl RoundLengthReason {
    /// The stable key in the audit entry.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TooShort => "too_short",
            Self::Holiday => "holiday",
            Self::GroupNeedsTime => "group_needs_time",
            Self::Other => "other",
        }
    }

    /// The host label of the reason.
    pub fn label(self) -> &'static str {
        match self {
            Self::TooShort => "The round was too short",
            Self::Holiday => "A holiday",
            Self::GroupNeedsTime => "The group needs time",
            Self::Other => "Other",
        }
    }

    /// Read a reason from the stored or form key. An unknown key is `Other`.
    pub fn parse(value: &str) -> Self {
        match value {
            "too_short" => Self::TooShort,
            "holiday" => Self::Holiday,
            "group_needs_time" => Self::GroupNeedsTime,
            _ => Self::Other,
        }
    }
}

/// The lengths that the phase chain of a round allows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoundLengthBound {
    /// The shortest round that holds its phase chain.
    pub min_secs: i64,
    /// The longest allowed round.
    pub max_secs: i64,
    /// The first round that a change can move. `None` when the event is past
    /// every round that can change, or the reveal is done.
    pub from_round: Option<u32>,
}

/// The shortest round for the mode. A classic offer is claimed inside its
/// round, so a queue claim window left in the settings is not a bound there.
pub fn min_length(settings: &EventSettings) -> i64 {
    let _ = settings;
    MIN_ROUND_SECS
}

/// The queue claim and edit windows lock when the queue starts (D-033,
/// MSW-279). A classic round length stays editable from the next round.
pub fn require_unlocked(
    state: swap_core::EventState,
    settings: &EventSettings,
) -> Result<(), EngineError> {
    if settings.mode == crate::settings::Mode::Queue
        && matches!(
            state,
            swap_core::EventState::Active | swap_core::EventState::Paused
        )
    {
        return Err(EngineError::QueueWindowLocked);
    }
    Ok(())
}

/// The bound for the current event, and the first round a change can move.
pub fn round_length_bound(
    db: &swap_db::Db,
    event_id: &str,
) -> Result<RoundLengthBound, EngineError> {
    let event = load_event(db, event_id)?;
    let settings = parse_settings(&event)?;
    let from_round = if SettingsLock::of(event.state) == SettingsLock::Revealed {
        None
    } else {
        target_round(db.conn(), event_id)?
    };
    Ok(RoundLengthBound {
        min_secs: min_length(&settings),
        max_secs: MAX_ROUND_SECS,
        from_round,
    })
}

/// The result of one length change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoundLengthOutcome {
    pub from_round: u32,
    pub to_round: u32,
    pub old_secs: i64,
    pub new_secs: i64,
    pub delta_secs: i64,
    /// The number of planned round deadlines that moved.
    pub shifted: usize,
    /// The number of people who received the announcement.
    pub announced: usize,
}

/// Change the round length from the next unopened round onward, or from
/// `from_round` when the host names one. An open or closed round refuses.
pub fn change_round_length(
    db: &swap_db::Db,
    event_id: &str,
    from_round: Option<u32>,
    length_secs: i64,
    reason: RoundLengthReason,
    actor: &str,
    now: i64,
) -> Result<RoundLengthOutcome, EngineError> {
    let transaction = begin_transition(db, event_id)?;
    let event = EventRepo::get(&transaction, event_id)?
        .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?;
    if SettingsLock::of(event.state) == SettingsLock::Revealed {
        return Err(EngineError::SettingsLocked {
            label: "The round length",
            when: "after the reveal",
        });
    }
    let settings = parse_settings(&event)?;
    require_unlocked(event.state, &settings)?;
    let target = match from_round {
        Some(round) => named_round(&transaction, event_id, round)?,
        None => target_round(&transaction, event_id)?.ok_or_else(|| {
            EngineError::RoundLengthRoundOpen {
                round: last_opened_round(&transaction, event_id).unwrap_or(2),
            }
        })?,
    };
    check_length(&settings, length_secs)?;
    let outcome = apply(
        &transaction,
        &Change {
            event_id,
            settings: &settings,
            length_secs,
            from_round: target,
            reason,
            actor,
            now,
        },
    )?;
    let mut next = settings;
    next.round_window_secs = length_secs;
    EventRepo::set_setup(
        &transaction,
        event_id,
        &event.name,
        &serde_json::to_string(&next)?,
        now,
    )?;
    commit(transaction)?;
    status_post::refresh_quietly(db, event_id, None, now);
    Ok(outcome)
}

/// Refuse a length that the phase chain of a round cannot hold.
pub fn check_length(settings: &EventSettings, length_secs: i64) -> Result<(), EngineError> {
    let min = min_length(settings);
    if length_secs < min {
        return Err(EngineError::RoundLengthTooShort {
            min: crate::copy::hours(min / 3_600),
            max: crate::copy::hours(MAX_ROUND_SECS / 3_600),
        });
    }
    if length_secs > MAX_ROUND_SECS {
        return Err(EngineError::RoundLengthTooLong {
            min: crate::copy::hours(min / 3_600),
            max: crate::copy::hours(MAX_ROUND_SECS / 3_600),
        });
    }
    Ok(())
}

/// Change the length from the next unopened round, inside the settings save.
/// The bound names the fix when a round is open or the length is too short.
pub(crate) fn change_after_lock(
    conn: &Connection,
    event_id: &str,
    settings: &EventSettings,
    length_secs: i64,
    reason: RoundLengthReason,
    actor: &str,
    now: i64,
) -> Result<RoundLengthOutcome, EngineError> {
    let target = target_round(conn, event_id)?.ok_or(EngineError::RoundLengthRoundOpen {
        round: last_opened_round(conn, event_id)?,
    })?;
    check_length(settings, length_secs)?;
    apply(
        conn,
        &Change {
            event_id,
            settings,
            length_secs,
            from_round: target,
            reason,
            actor,
            now,
        },
    )
}

/// One confirmed length change inside an open transaction.
pub(crate) struct Change<'a> {
    pub event_id: &'a str,
    pub settings: &'a EventSettings,
    pub length_secs: i64,
    pub from_round: u32,
    pub reason: RoundLengthReason,
    pub actor: &'a str,
    pub now: i64,
}

/// Change the length inside an open transaction. The caller saves the
/// settings. The plan and the assignments do not change.
pub(crate) fn apply(
    conn: &Connection,
    change: &Change<'_>,
) -> Result<RoundLengthOutcome, EngineError> {
    let event_id = change.event_id;
    let settings = change.settings;
    let length_secs = change.length_secs;
    let from_round = change.from_round;
    let old_secs = settings.round_window_secs;
    let delta = length_secs - old_secs;
    let rounds = planned_rounds(conn, event_id)?;
    let affected: Vec<&swap_db::EventRoundRecord> = rounds
        .iter()
        .filter(|round| round.round_no >= from_round)
        .collect();
    let to_round = affected
        .last()
        .map(|round| round.round_no)
        .or_else(|| plan_last_round(conn, event_id))
        .unwrap_or(from_round);
    let mut shifted = 0;
    if delta != 0 {
        // Chain from the first affected round: it keeps its start, and each
        // later round stays one length behind the one before. The final round
        // keeps its own length, and the reveal follows its real change.
        let old_length = |final_round: bool| {
            if final_round {
                settings.final_round_secs()
            } else {
                old_secs
            }
        };
        let new_length = |final_round: bool| {
            if final_round {
                // An explicit final length stays; otherwise it follows the
                // new normal length.
                settings.final_round_window_secs.unwrap_or(length_secs)
            } else {
                length_secs
            }
        };
        let mut previous: Option<i64> = None;
        let mut final_change = 0;
        for round in &affected {
            let Some(deadline) = round.deadline_at else {
                continue;
            };
            let start = previous.unwrap_or(deadline - old_length(round.final_round));
            let kept = start + new_length(round.final_round);
            if kept != deadline
                && RoundRepo::set_planned_deadline(conn, event_id, round.round_no, kept)?
            {
                shifted += 1;
                if round.final_round {
                    final_change = kept - deadline;
                }
            }
            previous = Some(kept);
        }
        if shifted > 0
            && final_change != 0
            && let Some(reveal_at) = EventRepo::reveal_at(conn, event_id)?
        {
            EventRepo::set_reveal_at(conn, event_id, Some(reveal_at + final_change))?;
        }
    }
    let announced = if delta == 0 {
        0
    } else {
        announce(conn, change, to_round)?
    };
    if delta != 0 {
        AuditRepo::insert(
            conn,
            event_id,
            change.now,
            change.actor,
            "Round length changed",
            Some(&round_range(from_round, to_round)),
            &serde_json::json!({
                "roundFrom": from_round,
                "roundTo": to_round,
                "oldSecs": old_secs,
                "newSecs": length_secs,
                "reason": change.reason.as_str(),
            })
            .to_string(),
        )?;
    }
    Ok(RoundLengthOutcome {
        from_round,
        to_round,
        old_secs,
        new_secs: length_secs,
        delta_secs: delta,
        shifted,
        announced,
    })
}

/// One channel note and one DM for each person with a planned turn in the
/// affected rounds. The text names no person, track, or owner.
fn announce(conn: &Connection, change: &Change<'_>, to_round: u32) -> Result<usize, EngineError> {
    let event_id = change.event_id;
    let settings = change.settings;
    let from_round = change.from_round;
    let length_secs = change.length_secs;
    let now = change.now;
    let hours = |secs: i64| secs / 3_600;
    if let Some(channel_id) = status_post::stored_channel(conn, event_id)? {
        enqueue_effect(
            conn,
            event_id,
            &Effect::Channel {
                channel_id,
                content: if settings.mode == crate::settings::Mode::Queue {
                    // A queue has no rounds or schedule: one window sentence.
                    format!(
                        "The host changed the edit window from {} h to {} h. Each claimed track uses the new time.",
                        hours(settings.round_window_secs),
                        hours(length_secs)
                    )
                } else {
                    format!(
                        "The host changed the round length from {} h to {} h. Rounds {} now end {}, so the schedule moved. Check your DM for your new date.",
                        hours(settings.round_window_secs),
                        hours(length_secs),
                        round_range(from_round, to_round),
                        if length_secs > settings.round_window_secs {
                            "later"
                        } else {
                            "earlier"
                        }
                    )
                },
            },
            now,
        )?;
    }
    let Some(plan) = PlanRepo::latest(conn, event_id)? else {
        return Ok(0);
    };
    let mut announced = 0;
    let mut told: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for assignment in PlanRepo::list_assignments(conn, event_id, plan.version)? {
        if assignment.round + 2 < from_round || assignment.round + 2 > to_round {
            continue;
        }
        // A person who holds several affected rounds gets one DM, for the
        // first of them.
        if !told.insert(assignment.participant_id.clone()) {
            continue;
        }
        let first = assignment.round + 2;
        // Read the stored value after the write, never the record from before.
        let Some(deadline) =
            RoundRepo::get(conn, event_id, first)?.and_then(|round| round.deadline_at)
        else {
            continue;
        };
        let content = format!(
            "The host changed the round length from {} h to {} h. Your turn in Round {first} is now due <t:{deadline}:f>.",
            hours(settings.round_window_secs),
            hours(length_secs)
        );
        if enqueue_effect(
            conn,
            event_id,
            &Effect::Dm {
                user_id: assignment.participant_id.clone(),
                content,
                file_ask: true,
            },
            now,
        )? {
            announced += 1;
        }
    }
    Ok(announced)
}

/// "R3–R5". One round reads "R3".
fn round_range(from_round: u32, to_round: u32) -> String {
    if from_round == to_round {
        format!("R{from_round}")
    } else {
        format!("R{from_round}–R{to_round}")
    }
}

fn planned_rounds(
    conn: &Connection,
    event_id: &str,
) -> Result<Vec<swap_db::EventRoundRecord>, EngineError> {
    Ok(RoundRepo::list_for_event(conn, event_id)?
        .into_iter()
        .filter(|round| round.kind == RoundKind::Exchange && round.status == RoundStatus::Planned)
        .collect())
}

/// The first exchange round that a change can move. `None` means every round
/// already opened or closed. Before the start the round rows do not exist, so
/// Round 2 is the first exchange round.
fn target_round(conn: &Connection, event_id: &str) -> Result<Option<u32>, EngineError> {
    if let Some(round) = planned_rounds(conn, event_id)?.first() {
        return Ok(Some(round.round_no));
    }
    if opened_rounds(conn, event_id)?.is_empty() {
        return Ok(Some(2));
    }
    Ok(None)
}

/// The last exchange round that opened. A refusal names it.
fn last_opened_round(conn: &Connection, event_id: &str) -> Result<u32, EngineError> {
    Ok(opened_rounds(conn, event_id)?
        .iter()
        .map(|round| round.round_no)
        .max()
        .unwrap_or(2))
}

fn opened_rounds(
    conn: &Connection,
    event_id: &str,
) -> Result<Vec<swap_db::EventRoundRecord>, EngineError> {
    Ok(RoundRepo::list_for_event(conn, event_id)?
        .into_iter()
        .filter(|round| round.kind == RoundKind::Exchange && round.status != RoundStatus::Planned)
        .collect())
}

/// A round that the host named must still be planned.
fn named_round(conn: &Connection, event_id: &str, round: u32) -> Result<u32, EngineError> {
    if round < 2 {
        return Err(EngineError::RoundLengthRoundOpen { round });
    }
    match RoundRepo::get(conn, event_id, round)? {
        Some(row) if row.status == RoundStatus::Planned => Ok(round),
        Some(_) => Err(EngineError::RoundLengthRoundOpen { round }),
        None => Ok(round),
    }
}

/// The last exchange round of the latest plan, when the round rows do not
/// exist yet. The audit entry still names the range.
fn plan_last_round(conn: &Connection, event_id: &str) -> Option<u32> {
    PlanRepo::latest(conn, event_id)
        .ok()
        .flatten()
        .map(|plan| plan.rounds + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_classic_round_ignores_a_queue_claim_window() {
        let settings = EventSettings {
            claim_window_secs: 48 * 60 * 60,
            ..EventSettings::default()
        };
        assert_eq!(min_length(&settings), MIN_ROUND_SECS);
    }

    #[test]
    fn an_queue_round_needs_one_hour() {
        let settings = EventSettings {
            mode: crate::settings::Mode::Queue,
            ..EventSettings::default()
        };
        assert_eq!(min_length(&settings), MIN_ROUND_SECS);
    }

    #[test]
    fn the_reason_round_trips_through_its_key() {
        for reason in [
            RoundLengthReason::TooShort,
            RoundLengthReason::Holiday,
            RoundLengthReason::GroupNeedsTime,
            RoundLengthReason::Other,
        ] {
            assert_eq!(RoundLengthReason::parse(reason.as_str()), reason);
        }
        assert_eq!(
            RoundLengthReason::parse("not a reason"),
            RoundLengthReason::Other
        );
    }

    #[test]
    fn a_short_length_names_the_bound() {
        let settings = EventSettings::default();
        let error = check_length(&settings, 0).unwrap_err();
        assert_eq!(
            error.to_string(),
            "The round must last at least 1 hour. Pick 1 hour to 336 hours."
        );
    }

    #[test]
    fn a_long_length_names_the_ceiling() {
        let settings = EventSettings::default();
        let error = check_length(&settings, MAX_ROUND_SECS + 1).unwrap_err();
        assert_eq!(
            error.to_string(),
            "The round must end within 336 hours. Pick 1 hour to 336 hours."
        );
    }
}
