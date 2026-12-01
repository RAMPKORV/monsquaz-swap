//! Co-host decision cards (MSW-266).
//!
//! A co-host has no host app, so every decision reaches them as one DM: the
//! decision as one line, the consequence of each option, and numbered buttons
//! (D-086). A button calls [`crate::cohost::execute_decision`], which re-reads
//! the role on every press. One card exists per decision and person, keyed by
//! the decision id, so a second open of the same decision sends nothing.

use serde::{Deserialize, Serialize};
use swap_db::{
    CoHostCardRecord, CoHostCardRepo, CoHostRepo, Connection, Db, HostDecisionRepo, LateSeedRepo,
    RoundRepo,
};

use crate::cohost::{Actor, CoHostDecision, CoHostError, DecisionOutcome, execute_decision};
use crate::delivery::{DeliveryError, PendingDelivery, enqueue_pending};

/// The one day a round card can add.
pub const ROUND_DAY_SECS: i64 = 86_400;

/// The decision behind one card. The card stores this as JSON, so a press
/// after a restart still knows what to execute.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CardDecision {
    /// The start of a round.
    RoundOpen { round_no: u32, due_at: Option<i64> },
    /// A seed that arrived after the deadline. It waits for a decision.
    LateSeed {
        late_seed_id: String,
        track_code: String,
    },
    /// A turn that passed its deadline.
    MissedTurn {
        decision_id: String,
        assignment_id: String,
        track_code: String,
    },
    /// A participant asked for more time.
    Extension {
        decision_id: String,
        assignment_id: String,
        track_code: String,
        hours: i64,
    },
    /// An offer expired and the settings ask the host to decide.
    Expiry {
        decision_id: String,
        assignment_id: String,
        track_code: String,
    },
    /// A track has no person to take it in the next round.
    StrandedHole {
        decision_id: String,
        assignment_id: String,
        track_code: String,
        round_no: u32,
    },
}

impl CardDecision {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::RoundOpen { .. } => "round_open",
            Self::LateSeed { .. } => "late_seed",
            Self::MissedTurn { .. } => "missed_turn",
            Self::Extension { .. } => "extension",
            Self::Expiry { .. } => "expiry",
            Self::StrandedHole { .. } => "stranded_hole",
        }
    }

    /// The decision as one line. It names the facts and never a person.
    pub fn line(&self) -> String {
        match self {
            Self::RoundOpen { round_no, .. } => format!("Round {round_no} is open."),
            Self::LateSeed { track_code, .. } => {
                format!("A seed for track {track_code} arrived after the deadline.")
            }
            Self::MissedTurn { track_code, .. } => {
                format!("The turn on track {track_code} passed its deadline.")
            }
            Self::Extension {
                track_code, hours, ..
            } => format!(
                "The person editing track {track_code} asked for {hours} more {}.",
                if *hours == 1 { "hour" } else { "hours" }
            ),
            Self::Expiry { track_code, .. } => {
                format!("The offer of track {track_code} expired.")
            }
            Self::StrandedHole {
                track_code,
                round_no,
                ..
            } => format!("Track {track_code} has no person to take it in round {round_no}."),
        }
    }

    /// True while the decision still waits. A host decision or a finished
    /// round closes the card.
    pub fn is_open(&self, conn: &Connection, event_id: &str) -> Result<bool, swap_db::DbError> {
        match self {
            Self::RoundOpen { round_no, .. } => Ok(RoundRepo::get(conn, event_id, *round_no)?
                .is_some_and(|row| row.status == swap_core::RoundStatus::Open)),
            Self::LateSeed { late_seed_id, .. } => {
                Ok(LateSeedRepo::get(conn, event_id, late_seed_id)?
                    .is_some_and(|seed| seed.status == "pending"))
            }
            Self::MissedTurn { decision_id, .. }
            | Self::Extension { decision_id, .. }
            | Self::Expiry { decision_id, .. }
            | Self::StrandedHole { decision_id, .. } => {
                Ok(HostDecisionRepo::get(conn, decision_id)?
                    .is_some_and(|decision| decision.status == "open"))
            }
        }
    }

    /// The options of the card: a short label and the consequence.
    pub fn options(&self) -> Vec<(&'static str, &'static str)> {
        match self {
            Self::RoundOpen { .. } => vec![(
                "Add a day",
                "The round deadline moves 24 hours later. Every turn in the round keeps its place.",
            )],
            Self::LateSeed { .. } => vec![
                (
                    "Take the seed",
                    "The person joins the event and their track enters the swap.",
                ),
                (
                    "Decline the seed",
                    "The seed stays out. The person is told that the host said no.",
                ),
            ],
            Self::MissedTurn { .. } => vec![
                (
                    "6 more hours",
                    "The deadline moves 6 hours later. The person editing it can still send a file.",
                ),
                (
                    "12 more hours",
                    "The deadline moves 12 hours later. The person editing it can still send a file.",
                ),
                (
                    "Mark missed",
                    "The turn ends. The track goes on to the next person with no edit.",
                ),
            ],
            Self::Extension { .. } => vec![
                (
                    "Approve",
                    "The deadline moves by the asked hours. One extension is used.",
                ),
                (
                    "Refuse",
                    "The deadline stays as it is. The person editing it is told that the answer is no.",
                ),
            ],
            Self::Expiry { .. } => vec![
                (
                    "Ignore",
                    "The offer stays closed. The person keeps their place in the swap.",
                ),
                ("Pause 24 h", "The person gets no new offer for 24 hours."),
                (
                    "Pause offers",
                    "The person gets no offers until the host resumes them.",
                ),
            ],
            Self::StrandedHole { .. } => vec![(
                "Pass unchanged",
                "The track moves to the next round with no edit.",
            )],
        }
    }

    /// The DM text: the decision as one line and one numbered line for each
    /// consequence.
    pub fn text(&self) -> String {
        card_text("Co-host decision.", &self.line(), &self.options())
    }
}

/// The numbered layout of every decision card (MSW-281). The co-host card and
/// the host card call this one function, so the surfaces cannot drift.
pub fn card_text<S: AsRef<str>, T: AsRef<str>>(
    header: &str,
    line: &str,
    options: &[(S, T)],
) -> String {
    let mut text = format!("{header} {line}");
    for (index, (label, consequence)) in options.iter().enumerate() {
        text.push_str(&format!(
            "\n{}. {}: {}",
            index + 1,
            label.as_ref(),
            consequence.as_ref()
        ));
    }
    text
}

/// The short token that a card button carries. Twelve hex characters stay
/// inside the custom-id limit whatever the event id. The person is part of the
/// hash, so two co-hosts who hold the same decision get different tokens.
pub fn card_id_of(decision_id: &str, user_id: &str) -> String {
    swap_files::sha256_hex(format!("{decision_id}:{user_id}").as_bytes())[..12].to_string()
}

/// The numbered buttons of one card. A card has at most five options, so the
/// buttons fit one row. The host card uses the same function (MSW-281).
pub fn numbered_buttons<S: AsRef<str>, T: AsRef<str>>(
    event_id: &str,
    card_id: &str,
    action: swap_discord::Action,
    options: &[(S, T)],
) -> Vec<swap_discord::Button> {
    use swap_discord::{Button, ButtonStyle, CustomId};
    let mut buttons = Vec::new();
    for (index, (label, _)) in options.iter().enumerate() {
        let token = format!("{card_id}-{}", index + 1);
        let Ok(custom_id) = CustomId::new(event_id, action, Some(token)) else {
            continue;
        };
        buttons.push(Button {
            custom_id: custom_id.to_string(),
            label: format!("{} · {}", index + 1, label.as_ref()),
            style: if index == 0 {
                ButtonStyle::Primary
            } else {
                ButtonStyle::Secondary
            },
        });
    }
    buttons
}

pub fn buttons(
    event_id: &str,
    card_id: &str,
    decision: &CardDecision,
) -> Vec<swap_discord::Button> {
    numbered_buttons(
        event_id,
        card_id,
        swap_discord::Action::CoHostDecide,
        &decision.options(),
    )
}

/// Send one card for one decision to every active co-host. A repeat of the
/// same decision inserts nothing and enqueues nothing.
pub fn open_cards(
    conn: &Connection,
    event_id: &str,
    decision_id: &str,
    decision: &CardDecision,
    now: i64,
) -> Result<usize, DeliveryError> {
    let users = CoHostRepo::active_user_ids(conn, event_id)?;
    if users.is_empty() {
        return Ok(0);
    }
    let payload_json =
        serde_json::to_string(decision).map_err(|error| DeliveryError::Codec(error.to_string()))?;
    let mut opened = 0;
    for user_id in users {
        let card_id = card_id_of(decision_id, &user_id);
        let inserted = CoHostCardRepo::insert_if_absent(
            conn,
            &CoHostCardRecord {
                event_id: event_id.to_string(),
                decision_id: decision_id.to_string(),
                user_id: user_id.clone(),
                card_id: card_id.clone(),
                kind: decision.kind().to_string(),
                status: "open".to_string(),
                payload_json: payload_json.clone(),
                created_at: now,
                updated_at: now,
            },
        )?;
        if !inserted {
            continue;
        }
        enqueue_pending(
            conn,
            event_id,
            &PendingDelivery::CoHostCard {
                user_id,
                event_id: event_id.to_string(),
                decision_id: decision_id.to_string(),
            },
            now,
        )?;
        opened += 1;
    }
    Ok(opened)
}

/// What one press did. The inbound handler answers the interaction with the
/// content and edits the card in place when `close` is true.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PressAnswer {
    /// The decision ran. The card becomes a receipt.
    Done { content: String },
    /// The role is gone or the card is not this person's. The card closes.
    Refused(String),
    /// The decision closed before the press. The card closes.
    Closed(String),
}

impl PressAnswer {
    pub fn content(&self) -> &str {
        match self {
            Self::Done { content } | Self::Refused(content) | Self::Closed(content) => content,
        }
    }
}

/// Run one button press. The token is `<card id>-<option>`.
pub fn press(
    db: &Db,
    event_id: &str,
    user_id: &str,
    token: &str,
    now: i64,
) -> Result<PressAnswer, CoHostError> {
    let Some((card_id, option)) = token.rsplit_once('-') else {
        return Err(CoHostError::CardNotFound);
    };
    let option: u8 = option.parse().map_err(|_| CoHostError::CardNotFound)?;
    let Some(card) = CoHostCardRepo::get_by_card(db.conn(), event_id, card_id)? else {
        return Err(CoHostError::CardNotFound);
    };
    if card.user_id != user_id {
        return Err(CoHostError::Refused(
            "This decision card is not yours.".to_string(),
        ));
    }
    if card.status != "open" {
        return Ok(PressAnswer::Closed(
            "This decision is already closed.".to_string(),
        ));
    }
    let decision: CardDecision =
        serde_json::from_str(&card.payload_json).map_err(|_| CoHostError::CardNotFound)?;
    let Some(action) = action_for(&decision, option, now) else {
        return Ok(PressAnswer::Closed(
            "That button belongs to an older card.".to_string(),
        ));
    };
    if !decision.is_open(db.conn(), event_id)? {
        CoHostCardRepo::set_status(
            db.conn(),
            event_id,
            &card.decision_id,
            user_id,
            "closed",
            now,
        )?;
        return Ok(PressAnswer::Closed(
            "The host already decided this. Nothing changed.".to_string(),
        ));
    }
    // The executor re-reads the role inside its own write transaction.
    let actor = Actor::cohost(user_id);
    match execute_decision(db, event_id, &actor, action, now) {
        Ok(outcome) => {
            CoHostCardRepo::set_status(
                db.conn(),
                event_id,
                &card.decision_id,
                user_id,
                "decided",
                now,
            )?;
            Ok(PressAnswer::Done {
                content: outcome_line(&outcome),
            })
        }
        Err(CoHostError::Refused(text)) => {
            CoHostCardRepo::set_status(
                db.conn(),
                event_id,
                &card.decision_id,
                user_id,
                "refused",
                now,
            )?;
            Ok(PressAnswer::Refused(text))
        }
        Err(error) => {
            CoHostCardRepo::set_status(
                db.conn(),
                event_id,
                &card.decision_id,
                user_id,
                "closed",
                now,
            )?;
            Ok(PressAnswer::Closed(error.to_string()))
        }
    }
}

/// True while the decision waits. A late seed is open until it is decided.
fn action_for(decision: &CardDecision, option: u8, now: i64) -> Option<CoHostDecision<'_>> {
    match (decision, option) {
        (CardDecision::RoundOpen { round_no, due_at }, 1) => {
            let base = due_at.unwrap_or(now).max(now);
            Some(CoHostDecision::ExtendRound {
                round: round_no - 2,
                due_at: base + ROUND_DAY_SECS,
                reason: "the co-host gave the round one more day",
            })
        }
        (CardDecision::LateSeed { late_seed_id, .. }, 1) => Some(CoHostDecision::ResolveLateSeed {
            late_seed_id,
            accept: true,
            reason: "the co-host took the late seed",
        }),
        (CardDecision::LateSeed { late_seed_id, .. }, 2) => Some(CoHostDecision::ResolveLateSeed {
            late_seed_id,
            accept: false,
            reason: "the co-host declined the late seed",
        }),
        (CardDecision::MissedTurn { assignment_id, .. }, 1) => Some(CoHostDecision::ExtendTurn {
            assignment_id,
            hours: 6,
            reason: "the co-host gave more time",
        }),
        (CardDecision::MissedTurn { assignment_id, .. }, 2) => Some(CoHostDecision::ExtendTurn {
            assignment_id,
            hours: 12,
            reason: "the co-host gave more time",
        }),
        (CardDecision::MissedTurn { assignment_id, .. }, 3) => Some(CoHostDecision::MissedTurn {
            assignment_id,
            reason: "the co-host marked the turn missed",
        }),
        (CardDecision::Extension { decision_id, .. }, 1) => Some(CoHostDecision::DecideExtension {
            decision_id,
            approve: true,
        }),
        (CardDecision::Extension { decision_id, .. }, 2) => Some(CoHostDecision::DecideExtension {
            decision_id,
            approve: false,
        }),
        (CardDecision::Expiry { decision_id, .. }, 1) => Some(CoHostDecision::DecideExpiry {
            decision_id,
            action: "ignore",
        }),
        (CardDecision::Expiry { decision_id, .. }, 2) => Some(CoHostDecision::DecideExpiry {
            decision_id,
            action: "cooldown",
        }),
        (CardDecision::Expiry { decision_id, .. }, 3) => Some(CoHostDecision::DecideExpiry {
            decision_id,
            action: "pause",
        }),
        (
            CardDecision::StrandedHole {
                track_code,
                round_no,
                ..
            },
            1,
        ) => Some(CoHostDecision::PassTurn {
            track_code,
            round_no: *round_no - 2,
        }),
        _ => None,
    }
}

/// One line for the interaction answer after a successful press.
fn outcome_line(outcome: &DecisionOutcome) -> String {
    match outcome {
        DecisionOutcome::Round(_) => "Done. The round is open.".to_string(),
        DecisionOutcome::Deadline(deadline) if deadline.action == "extend" => {
            "Done. The deadline moved.".to_string()
        }
        DecisionOutcome::Deadline(_) => "Done. The turn is marked missed.".to_string(),
        DecisionOutcome::Extension(extension) => match extension.status {
            crate::engine::ExtensionStatus::Approved => "Done. The deadline moved.".to_string(),
            _ => "Done. The answer is no. The deadline stays.".to_string(),
        },
        DecisionOutcome::Expiry(_) => "Done. The expiry is handled.".to_string(),
        DecisionOutcome::Nudge(_) => "Done. The nudge is sent.".to_string(),
        DecisionOutcome::Done => "Done.".to_string(),
    }
}

/// The "what needs me" summary. One DM with every open decision and the same
/// buttons. `None` when the person is not an active co-host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    pub content: String,
    pub buttons: Vec<swap_discord::Button>,
}

pub fn summary(
    db: &Db,
    event_id: &str,
    user_id: &str,
    now: i64,
) -> Result<Option<Summary>, CoHostError> {
    if !CoHostRepo::is_active(db.conn(), event_id, user_id, now)? {
        return Ok(None);
    }
    let cards = CoHostCardRepo::list_open_for(db.conn(), event_id, user_id)?;
    let mut open = Vec::new();
    for card in cards {
        let Ok(decision) = serde_json::from_str::<CardDecision>(&card.payload_json) else {
            continue;
        };
        if !decision.is_open(db.conn(), event_id)? {
            CoHostCardRepo::set_status(
                db.conn(),
                event_id,
                &card.decision_id,
                user_id,
                "closed",
                now,
            )?;
            continue;
        }
        open.push((card, decision));
    }
    if open.is_empty() {
        return Ok(Some(Summary {
            content: "No co-host decisions are open. You are up to date.".to_string(),
            buttons: Vec::new(),
        }));
    }
    let mut content = format!("You have {} co-host decisions:", open.len());
    let mut buttons = Vec::new();
    let mut cut = false;
    for (index, (card, decision)) in open.iter().enumerate() {
        content.push_str(&format!("\n\n{}. {}", index + 1, decision.line()));
        for (option, (label, consequence)) in decision.options().iter().enumerate() {
            content.push_str(&format!("\n   {}. {label}: {consequence}", option + 1));
            if buttons.len() == 10 {
                cut = true;
                continue;
            }
            let token = format!("{}-{}", card.card_id, option + 1);
            let Ok(custom_id) = swap_discord::CustomId::new(
                event_id,
                swap_discord::Action::CoHostDecide,
                Some(token),
            ) else {
                continue;
            };
            buttons.push(swap_discord::Button {
                custom_id: custom_id.to_string(),
                label: format!("{}.{} {label}", index + 1, option + 1),
                style: if option == 0 {
                    swap_discord::ButtonStyle::Primary
                } else {
                    swap_discord::ButtonStyle::Secondary
                },
            });
        }
    }
    if cut {
        content.push_str("\n\nA card has the buttons that do not fit here. Open the card.");
    }
    Ok(Some(Summary { content, buttons }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_names_the_role_and_numbers_each_consequence() {
        let decision = CardDecision::MissedTurn {
            decision_id: "a1:overdue:5".to_string(),
            assignment_id: "a1".to_string(),
            track_code: "SAAAA".to_string(),
        };
        let text = decision.text();
        assert!(text.starts_with("Co-host decision."), "{text}");
        assert!(text.contains("1. 6 more hours"), "{text}");
        assert!(text.contains("3. Mark missed"), "{text}");
        assert_eq!(text.matches('\n').count(), 3);
    }

    #[test]
    fn a_card_has_at_most_five_numbered_buttons() {
        let decision = CardDecision::Expiry {
            decision_id: "a1:expiry".to_string(),
            assignment_id: "a1".to_string(),
            track_code: "SAAAA".to_string(),
        };
        let buttons = buttons("evt-1", "0123456789ab", &decision);
        assert_eq!(buttons.len(), 3);
        assert_eq!(buttons[0].label, "1 · Ignore");
        for button in &buttons {
            let id = swap_discord::CustomId::parse(&button.custom_id).unwrap();
            assert_eq!(id.action(), swap_discord::Action::CoHostDecide);
        }
    }

    #[test]
    fn a_short_card_id_fits_the_custom_id_limit() {
        let id = card_id_of(
            "assignment-with-a-long-identifier:extension:1764412800",
            "co-1",
        );
        assert_eq!(id.len(), 12);
        assert!(id.chars().all(|c| c.is_ascii_hexdigit()));
    }
}
