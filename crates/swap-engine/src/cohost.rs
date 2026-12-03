//! Co-host invitations and audited decision commands (MSW-117, D-059).
//!
//! A co-host is a named Discord user. The command re-reads the role row on
//! every execute, so a revoke stops an action that is already on screen. The
//! permission matrix is deliberately small: the day-to-day decisions of the
//! host and nothing else. Every audit entry names the actor and the role.

use serde_json::{Value, json};
use swap_db::{AuditRepo, CoHostRecord, CoHostRepo, Db, DbError};
use thiserror::Error;

use crate::delivery::{DeliveryError, enqueue_effect};
use crate::effects::Effect;
use crate::engine::{
    DeadlineDecisionOutcome, EngineError, ExpiryDecisionOutcome, ExtensionOutcome,
    OpenRoundOutcome, accept_late_seed_as, decide_deadline_as, decide_expiry_as,
    decide_extension_as, move_round_deadline_as, open_round_as, reject_late_seed_as,
};
use crate::fill_in_chain::pass_fill_in_unchanged_as;
use crate::mid_event::{NudgeOutcome, add_person_as, nudge_as};

/// An invite lives for seven days (MSW-117).
pub const COHOST_INVITE_TTL_SECS: i64 = 7 * 24 * 60 * 60;

/// The host or one named co-host. The audit log records the role, so a row
/// answers "who opened Round 3" without inference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Actor {
    Host,
    CoHost(String),
}

impl Actor {
    pub fn host() -> Self {
        Self::Host
    }

    pub fn cohost(user_id: impl Into<String>) -> Self {
        Self::CoHost(user_id.into())
    }

    pub fn is_cohost(&self) -> bool {
        matches!(self, Self::CoHost(_))
    }

    pub fn user_id(&self) -> Option<&str> {
        match self {
            Self::Host => None,
            Self::CoHost(user_id) => Some(user_id),
        }
    }

    /// The audit actor column. A co-host row names the Discord user, so the
    /// log never needs the role table to answer who acted.
    pub fn label(&self) -> String {
        match self {
            Self::Host => "Host".to_string(),
            Self::CoHost(user_id) => format!("Co-host {user_id}"),
        }
    }

    /// The role and user that every decision audit entry carries.
    pub fn audit_fields(&self) -> Value {
        match self {
            Self::Host => json!({ "actorRole": "host" }),
            Self::CoHost(user_id) => {
                json!({ "actorRole": "co_host", "actorUserId": user_id })
            }
        }
    }
}

/// The one decision surface for a co-host. The first group is allowed; the
/// second group is refused by name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CoHostDecision<'a> {
    OpenRound {
        round: u32,
    },
    MissedTurn {
        assignment_id: &'a str,
        reason: &'a str,
    },
    ExtendTurn {
        assignment_id: &'a str,
        hours: i64,
        reason: &'a str,
    },
    ExtendRound {
        round: u32,
        due_at: i64,
        reason: &'a str,
    },
    PassTurn {
        track_code: &'a str,
        round_no: u32,
    },
    Nudge {
        user_id: &'a str,
    },
    AddPerson {
        user_id: &'a str,
        display_name: &'a str,
    },
    ResolveLateSeed {
        late_seed_id: &'a str,
        accept: bool,
        reason: &'a str,
    },
    /// Approve or refuse one extension request by its decision id (MSW-266).
    DecideExtension {
        decision_id: &'a str,
        approve: bool,
    },
    /// Close one expired-offer card from an older version (MSW-266, D-117).
    DecideExpiry {
        decision_id: &'a str,
        action: &'a str,
    },
    /// Refused: only the host reveals.
    Reveal,
    /// Refused: only the host deletes.
    DeleteEvent,
    /// Refused: only the host restores a backup.
    RestoreBackup,
    /// Refused: only the host invites or revokes a co-host.
    ManageCoHost,
    /// Refused: only the host changes settings.
    ChangeSettings,
}

impl CoHostDecision<'_> {
    fn refusal(&self) -> Option<&'static str> {
        Some(match self {
            Self::Reveal => "A co-host cannot reveal the album. Only the host can reveal.",
            Self::DeleteEvent => "A co-host cannot delete the event. Only the host can delete.",
            Self::RestoreBackup => "A co-host cannot restore a backup. Only the host can restore.",
            Self::ManageCoHost => {
                "A co-host cannot invite or revoke a co-host. Only the host can manage co-hosts."
            }
            Self::ChangeSettings => {
                "A co-host cannot change the event settings. Only the host can change settings."
            }
            _ => return None,
        })
    }
}

#[derive(Debug, Error)]
pub enum CoHostError {
    #[error("{0}")]
    Refused(String),
    #[error("there is no co-host invite for this person")]
    NoInvite,
    #[error("this co-host invite has expired")]
    InviteExpired,
    #[error("this person is already a co-host")]
    AlreadyCoHost,
    #[error("this person is not a co-host for this event")]
    NotCoHost,
    #[error("this decision card does not exist")]
    CardNotFound,
    #[error(transparent)]
    Db(#[from] DbError),
    #[error(transparent)]
    Delivery(#[from] DeliveryError),
    #[error(transparent)]
    Engine(#[from] EngineError),
}

/// What one co-host execution did. The variant carries the engine outcome so
/// a caller can show the same result as the host app.
#[derive(Debug, Clone, PartialEq)]
pub enum DecisionOutcome {
    Round(OpenRoundOutcome),
    Deadline(DeadlineDecisionOutcome),
    Extension(ExtensionOutcome),
    Expiry(ExpiryDecisionOutcome),
    Nudge(NudgeOutcome),
    Done,
}

/// One invite: its expiry and the one DM effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CoHostInvite {
    pub expires_at: i64,
    pub effects: Vec<Effect>,
}

/// The invite text. It names the one action and the expiry as a Discord
/// timestamp, so the person reads the time in their own zone.
pub fn invite_text(expires_at: i64) -> String {
    format!(
        "The host asks you to help run this swap as a co-host. You can open rounds and make the day-to-day decisions. You cannot reveal, delete, restore, change settings, or manage co-hosts. This invite expires <t:{expires_at}:f>."
    )
}

/// The one Accept and the one Decline button. The custom id binds the answer
/// to the person who received the DM; the handler re-checks the invite.
pub fn invite_buttons(event_id: &str) -> Vec<swap_discord::Button> {
    use swap_discord::{Action, Button, ButtonStyle, CustomId};
    let mut buttons = Vec::with_capacity(2);
    for (action, label, style) in [
        (Action::CoHostAccept, "Accept", ButtonStyle::Primary),
        (Action::CoHostDecline, "Decline", ButtonStyle::Secondary),
    ] {
        if let Ok(id) = CustomId::new(event_id, action, None) {
            buttons.push(Button {
                custom_id: id.to_string(),
                label: label.to_string(),
                style,
            });
        }
    }
    buttons
}

/// Invite one Discord user. The host calls this from the host app. The invite
/// is one DM and one row; it changes no event state.
pub fn invite_cohost(
    db: &Db,
    event_id: &str,
    user_id: &str,
    now: i64,
) -> Result<CoHostInvite, CoHostError> {
    let transaction = crate::engine::begin(db)?;
    if let Some(row) = CoHostRepo::get(&transaction, event_id, user_id)?
        && row.status == "active"
    {
        return Err(CoHostError::AlreadyCoHost);
    }
    let expires_at = now + COHOST_INVITE_TTL_SECS;
    CoHostRepo::upsert(
        &transaction,
        &CoHostRecord {
            event_id: event_id.to_string(),
            user_id: user_id.to_string(),
            status: "invited".to_string(),
            invited_at: now,
            expires_at,
            accepted_at: None,
            revoked_at: None,
        },
    )?;
    let mut detail = Actor::Host.audit_fields();
    detail["expiresAt"] = json!(expires_at);
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        &Actor::Host.label(),
        "Co-host invited",
        Some(user_id),
        &detail.to_string(),
    )?;
    let effect = Effect::CoHostInvite {
        user_id: user_id.to_string(),
        event_id: event_id.to_string(),
        expires_at,
    };
    enqueue_effect(&transaction, event_id, &effect, now)?;
    transaction.commit().map_err(DbError::from)?;
    Ok(CoHostInvite {
        expires_at,
        effects: vec![effect],
    })
}

/// Accept one invite. An invite past its seven days cannot be accepted.
pub fn accept_cohost_invite(
    db: &Db,
    event_id: &str,
    user_id: &str,
    now: i64,
) -> Result<(), CoHostError> {
    let transaction = crate::engine::begin(db)?;
    let row = CoHostRepo::get(&transaction, event_id, user_id)?.ok_or(CoHostError::NoInvite)?;
    match row.status.as_str() {
        "active" => {
            transaction.commit().map_err(DbError::from)?;
            return Ok(());
        }
        "invited" => {}
        _ => return Err(CoHostError::NoInvite),
    }
    if now >= row.expires_at {
        CoHostRepo::set_status(&transaction, event_id, user_id, "expired", now)?;
        let mut detail = Actor::Host.audit_fields();
        detail["expiresAt"] = json!(row.expires_at);
        AuditRepo::insert(
            &transaction,
            event_id,
            now,
            "worker",
            "Co-host invite expired",
            Some(user_id),
            &detail.to_string(),
        )?;
        transaction.commit().map_err(DbError::from)?;
        return Err(CoHostError::InviteExpired);
    }
    CoHostRepo::set_status(&transaction, event_id, user_id, "active", now)?;
    let actor = Actor::cohost(user_id);
    let mut detail = actor.audit_fields();
    detail["expiresAt"] = json!(row.expires_at);
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        &actor.label(),
        "Co-host accepted",
        Some(user_id),
        &detail.to_string(),
    )?;
    transaction.commit().map_err(DbError::from)?;
    Ok(())
}

/// Decline one invite. Nothing changes in the event.
pub fn decline_cohost_invite(
    db: &Db,
    event_id: &str,
    user_id: &str,
    now: i64,
) -> Result<(), CoHostError> {
    let transaction = crate::engine::begin(db)?;
    let row = CoHostRepo::get(&transaction, event_id, user_id)?.ok_or(CoHostError::NoInvite)?;
    if row.status != "invited" {
        return Err(CoHostError::NoInvite);
    }
    CoHostRepo::set_status(&transaction, event_id, user_id, "declined", now)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "worker",
        "Co-host declined",
        Some(user_id),
        &Actor::Host.audit_fields().to_string(),
    )?;
    transaction.commit().map_err(DbError::from)?;
    Ok(())
}

/// Revoke one co-host. The next execute re-reads the row and refuses.
pub fn revoke_cohost(db: &Db, event_id: &str, user_id: &str, now: i64) -> Result<(), CoHostError> {
    let transaction = crate::engine::begin(db)?;
    let row = CoHostRepo::get(&transaction, event_id, user_id)?.ok_or(CoHostError::NoInvite)?;
    if row.status == "revoked" {
        transaction.commit().map_err(DbError::from)?;
        return Ok(());
    }
    CoHostRepo::set_status(&transaction, event_id, user_id, "revoked", now)?;
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        &Actor::Host.label(),
        "Co-host revoked",
        Some(user_id),
        &Actor::Host.audit_fields().to_string(),
    )?;
    transaction.commit().map_err(DbError::from)?;
    Ok(())
}

pub fn list_cohosts(db: &Db, event_id: &str) -> Result<Vec<CoHostRecord>, CoHostError> {
    Ok(CoHostRepo::list_for_event(db.conn(), event_id)?)
}

fn require_active(db: &Db, event_id: &str, user_id: &str, now: i64) -> Result<(), CoHostError> {
    if CoHostRepo::is_active(db.conn(), event_id, user_id, now)? {
        return Ok(());
    }
    match CoHostRepo::get(db.conn(), event_id, user_id)? {
        Some(row) if row.status == "revoked" => Err(CoHostError::Refused(
            "You are no longer a co-host. The host revoked this role.".to_string(),
        )),
        Some(row) if row.status == "active" => Err(CoHostError::Refused(
            "You are no longer a co-host. The role ended.".to_string(),
        )),
        _ => Err(CoHostError::NotCoHost),
    }
}

/// Execute one decision. A co-host re-checks the role inside the call, so a
/// revoke stops an action that is already on screen. The host path keeps the
/// same audit shape.
pub fn execute_decision(
    db: &Db,
    event_id: &str,
    actor: &Actor,
    decision: CoHostDecision<'_>,
    now: i64,
) -> Result<DecisionOutcome, CoHostError> {
    if let Actor::CoHost(user_id) = actor {
        require_active(db, event_id, user_id, now)?;
        if let Some(refusal) = decision.refusal() {
            // A refusal is an audited fact: who tried what.
            let mut detail = actor.audit_fields();
            detail["refused"] = json!(decision_name(&decision));
            AuditRepo::insert(
                db.conn(),
                event_id,
                now,
                &actor.label(),
                "Co-host action refused",
                None,
                &detail.to_string(),
            )?;
            return Err(CoHostError::Refused(refusal.to_string()));
        }
    }
    match decision {
        CoHostDecision::OpenRound { round } => Ok(DecisionOutcome::Round(open_round_as(
            db, event_id, round, now, actor,
        )?)),
        CoHostDecision::MissedTurn {
            assignment_id,
            reason,
        } => Ok(DecisionOutcome::Deadline(decide_deadline_as(
            db,
            assignment_id,
            "missed",
            0,
            reason,
            now,
            actor,
        )?)),
        CoHostDecision::ExtendTurn {
            assignment_id,
            hours,
            reason,
        } => Ok(DecisionOutcome::Deadline(decide_deadline_as(
            db,
            assignment_id,
            "extend",
            hours,
            reason,
            now,
            actor,
        )?)),
        CoHostDecision::ExtendRound {
            round,
            due_at,
            reason,
        } => {
            move_round_deadline_as(db, event_id, round, due_at, reason, now, actor)?;
            Ok(DecisionOutcome::Done)
        }
        CoHostDecision::PassTurn {
            track_code,
            round_no,
        } => {
            pass_fill_in_unchanged_as(db, event_id, track_code, round_no, now, actor)?;
            Ok(DecisionOutcome::Done)
        }
        CoHostDecision::Nudge { user_id } => Ok(DecisionOutcome::Nudge(nudge_as(
            db, event_id, user_id, now, actor,
        )?)),
        CoHostDecision::AddPerson {
            user_id,
            display_name,
        } => {
            let timezone =
                crate::engine::parse_settings(&crate::engine::load_event(db, event_id)?)?
                    .host_timezone
                    .clone()
                    .unwrap_or_else(|| "UTC".to_string());
            add_person_as(db, event_id, user_id, display_name, &timezone, now, actor)?;
            Ok(DecisionOutcome::Done)
        }
        CoHostDecision::ResolveLateSeed {
            late_seed_id,
            accept,
            reason,
        } => {
            if accept {
                accept_late_seed_as(db, event_id, late_seed_id, now, actor)?;
            } else {
                reject_late_seed_as(db, event_id, late_seed_id, reason, now, actor)?;
            }
            Ok(DecisionOutcome::Done)
        }
        CoHostDecision::DecideExtension {
            decision_id,
            approve,
        } => Ok(DecisionOutcome::Extension(decide_extension_as(
            db,
            decision_id,
            approve,
            "the co-host decided the extension request",
            now,
            actor,
        )?)),
        CoHostDecision::DecideExpiry {
            decision_id,
            action,
        } => Ok(DecisionOutcome::Expiry(decide_expiry_as(
            db,
            decision_id,
            action,
            now,
            actor,
        )?)),
        CoHostDecision::Reveal
        | CoHostDecision::DeleteEvent
        | CoHostDecision::RestoreBackup
        | CoHostDecision::ManageCoHost
        | CoHostDecision::ChangeSettings => {
            // The host path has no co-host command for these. The refusal is
            // the same text, so a caller never sees a silent failure.
            Err(CoHostError::Refused(
                decision
                    .refusal()
                    .unwrap_or("This action is not available to a co-host.")
                    .to_string(),
            ))
        }
    }
}

fn decision_name(decision: &CoHostDecision<'_>) -> &'static str {
    match decision {
        CoHostDecision::OpenRound { .. } => "open_round",
        CoHostDecision::MissedTurn { .. } => "missed_turn",
        CoHostDecision::ExtendTurn { .. } => "extend_turn",
        CoHostDecision::ExtendRound { .. } => "extend_round",
        CoHostDecision::PassTurn { .. } => "pass_turn",
        CoHostDecision::Nudge { .. } => "nudge",
        CoHostDecision::AddPerson { .. } => "add_person",
        CoHostDecision::ResolveLateSeed { .. } => "resolve_late_seed",
        CoHostDecision::DecideExtension { .. } => "decide_extension",
        CoHostDecision::DecideExpiry { .. } => "decide_expiry",
        CoHostDecision::Reveal => "reveal",
        CoHostDecision::DeleteEvent => "delete_event",
        CoHostDecision::RestoreBackup => "restore_backup",
        CoHostDecision::ManageCoHost => "manage_cohost",
        CoHostDecision::ChangeSettings => "change_settings",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_cohost_action_is_audited_by_role() {
        assert_eq!(Actor::Host.label(), "Host");
        assert_eq!(Actor::cohost("u1").label(), "Co-host u1");
        assert_eq!(Actor::Host.audit_fields()["actorRole"], "host");
        assert_eq!(Actor::cohost("u1").audit_fields()["actorRole"], "co_host");
    }

    #[test]
    fn the_refusals_name_the_limit() {
        for (decision, word) in [
            (CoHostDecision::Reveal, "reveal"),
            (CoHostDecision::DeleteEvent, "delete"),
            (CoHostDecision::RestoreBackup, "restore"),
            (CoHostDecision::ManageCoHost, "manage co-hosts"),
            (CoHostDecision::ChangeSettings, "settings"),
        ] {
            let text = decision.refusal().expect("a refusal");
            assert!(text.contains(word), "{text}");
            assert!(text.contains("Only the host"), "{text}");
        }
    }
}
