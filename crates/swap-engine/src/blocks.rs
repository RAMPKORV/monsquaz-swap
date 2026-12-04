//! Kick, ban, and block people in advance (D-110, MSW-304).
//!
//! Kick is the removal of `leave::remove_event`: the person is out of one
//! event, and the host can restore them. A block keeps a person out: of every
//! event of this host, or of one event. A ban is a block plus the removal of
//! every account of the person from the event in hand, in one transaction.
//!
//! The rules:
//!
//! * a block covers every account linked to the person (D-058);
//! * the ban revokes a held turn, keeps the seed and the edits, and lets the
//!   host choose whether the public credits name the person;
//! * a blocked person cannot join, seed, be added, be restored, or get an
//!   offer; `is_blocked` is the one check, and the offer guard repeats it;
//! * a blocked person gets one neutral reply to a command and no answer to a
//!   DM or a file. The bot never stores their file.

use swap_core::{EventState, Membership};
use swap_db::{
    AuditRepo, BlockRecord, BlockRepo, Connection, Db, EventRepo, HiddenCreditRepo, LinkRepo,
    ParticipantRepo,
};

use crate::engine::{EngineError, begin, commit};
use crate::leave::{RemoveReason, remove_in};

/// The one answer that a blocked person gets to a command. It is neutral: it
/// does not say why, and it names the host as the one to ask.
pub const BLOCKED_TEXT: &str =
    "You cannot join this swap. Ask the host if you think this is a mistake.";

/// The name that the public credits use for a banned person whose name the
/// host hid. The removal of `reveal_package` uses the same words.
pub const HIDDEN_CREDIT_NAME: &str = "Removed participant";

/// The reach of a block (D-125). The default is this event; "every event" is
/// an explicit option.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BlockScope {
    /// Only the event in the request.
    #[default]
    Event,
    /// Every event of this host.
    EveryEvent,
}

/// A ban or a block in advance.
#[derive(Debug, Clone, Copy)]
pub struct BlockRequest<'a> {
    /// The event in hand: the event of the Participants row, or the host's
    /// current event. `None` only for a block for every event with no event.
    pub event_id: Option<&'a str>,
    pub user_id: &'a str,
    /// The name the host sees in the list.
    pub display_name: &'a str,
    /// True: every event of this host. False: only `event_id`.
    pub every_event: bool,
    /// True: the public credits of `event_id` say "Removed participant".
    pub hide_credit: bool,
    /// The host's own note. The blocked person never reads it.
    pub note: &'a str,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BlockOutcome {
    /// Every account that the block covers now.
    pub blocked: Vec<String>,
    /// The accounts that the ban took out of the event.
    pub removed: Vec<String>,
}

impl<'a> BlockRequest<'a> {
    /// A block or ban in one event. This is the default scope (D-125); the
    /// caller sets `every_event` only when the host chose every event.
    pub fn in_event(
        event_id: &'a str,
        user_id: &'a str,
        display_name: &'a str,
        hide_credit: bool,
        note: &'a str,
    ) -> Self {
        Self {
            event_id: Some(event_id),
            user_id,
            display_name,
            every_event: false,
            hide_credit,
            note,
        }
    }

    /// The scope that the request names.
    pub fn scope(&self) -> BlockScope {
        if self.every_event {
            BlockScope::EveryEvent
        } else {
            BlockScope::Event
        }
    }
}

/// True when a block covers this account, or an account linked to it, in this
/// event.
pub fn is_blocked(conn: &Connection, event_id: &str, user_id: &str) -> Result<bool, EngineError> {
    for account in LinkRepo::accounts(conn, event_id, user_id)? {
        if BlockRepo::covers(conn, event_id, &account)? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// True when a block for every event covers the account. The bot reads it
/// before it knows which event a message is for.
pub fn is_blocked_everywhere(conn: &Connection, user_id: &str) -> Result<bool, EngineError> {
    Ok(BlockRepo::covers_every_event(conn, user_id)?)
}

/// True when a block covers the account in an event that is still open: a
/// block for every event, or a block for an event that the host has not
/// revealed. The join reads it, so a person banned from a running event gets
/// the neutral reply instead of "there is no signup event".
pub fn is_blocked_anywhere(conn: &Connection, user_id: &str) -> Result<bool, EngineError> {
    if BlockRepo::covers_every_event(conn, user_id)? {
        return Ok(true);
    }
    let mut statement = conn
        .prepare(
            "SELECT 1 FROM blocks b JOIN events e ON e.id = b.event_id
             WHERE b.user_id = ?1 AND e.state NOT IN ('reveal', 'archived') LIMIT 1",
        )
        .map_err(swap_db::DbError::from)?;
    let mut rows = statement.query([user_id]).map_err(swap_db::DbError::from)?;
    Ok(rows.next().map_err(swap_db::DbError::from)?.is_some())
}

/// Ban or block one person. The block covers every account linked to the
/// person in the event in hand. Every account that is still in that event is
/// removed, and the host's credit choice is stored. A block of a person who is
/// in no event is a block in advance.
pub fn block(db: &Db, request: &BlockRequest<'_>, now: i64) -> Result<BlockOutcome, EngineError> {
    if !request.every_event && request.event_id.is_none() {
        return Err(EngineError::BlockNeedsEvent);
    }
    let user_id = request.user_id.trim();
    if user_id.is_empty() {
        return Err(EngineError::ParticipantNotFound(String::new()));
    }
    let transaction = begin(db)?;
    let event = match request.event_id {
        Some(event_id) => Some(
            EventRepo::get(&transaction, event_id)?
                .ok_or_else(|| EngineError::EventNotFound(event_id.to_string()))?,
        ),
        None => None,
    };
    let accounts = match &event {
        Some(event) => LinkRepo::accounts(&transaction, &event.id, user_id)?,
        None => vec![user_id.to_string()],
    };
    let scope_event = if request.every_event {
        None
    } else {
        event.as_ref().map(|event| event.id.clone())
    };
    let mut outcome = BlockOutcome::default();
    for account in &accounts {
        let name = event
            .as_ref()
            .map(|event| ParticipantRepo::get(&transaction, &event.id, account))
            .transpose()?
            .flatten()
            .map(|participant| participant.display_name)
            .unwrap_or_else(|| request.display_name.trim().to_string());
        BlockRepo::insert(
            &transaction,
            &BlockRecord {
                event_id: scope_event.clone(),
                user_id: account.clone(),
                display_name: name,
                note: request.note.trim().to_string(),
                created_at: now,
            },
        )?;
        outcome.blocked.push(account.clone());
    }
    if let Some(event) = &event
        && !matches!(event.state, EventState::Reveal | EventState::Archived)
    {
        for account in &accounts {
            let Some(participant) = ParticipantRepo::get(&transaction, &event.id, account)? else {
                continue;
            };
            if !matches!(
                participant.membership,
                Membership::Left | Membership::Removed
            ) {
                remove_in(&transaction, &event.id, account, RemoveReason::Other, now)?;
                outcome.removed.push(account.clone());
            } else if participant.membership == Membership::Left {
                // D-110/D-127: a block beats a pending restore. Cancel the
                // ask, close its card, and drop the unsent restore DM.
                crate::leave::cancel_restore_in(
                    &transaction,
                    &event.id,
                    account,
                    now,
                    "the person is blocked",
                )?;
            }
            if request.hide_credit {
                HiddenCreditRepo::hide(&transaction, &event.id, account, now)?;
            }
        }
        AuditRepo::insert(
            &transaction,
            &event.id,
            now,
            "Host",
            if outcome.removed.is_empty() {
                "Person blocked"
            } else {
                "Participant banned"
            },
            Some(request.display_name.trim()),
            &serde_json::json!({
                "participantId": user_id,
                "accounts": outcome.blocked,
                "removed": outcome.removed,
                "scope": if request.every_event { "every event" } else { "event" },
                "creditHidden": request.hide_credit,
                "note": request.note.trim(),
            })
            .to_string(),
        )?;
    }
    commit(transaction)?;
    Ok(outcome)
}

/// Lift one block. `event_id` names the scope: `None` for the block for every
/// event. `audit_event` is the event whose log records the unblock, when the
/// host has one. A removed person stays removed: the host restores them on
/// Participants.
pub fn unblock(
    db: &Db,
    event_id: Option<&str>,
    audit_event: Option<&str>,
    user_id: &str,
    now: i64,
) -> Result<bool, EngineError> {
    let transaction = begin(db)?;
    let name = BlockRepo::get(&transaction, event_id, user_id)?.map(|block| block.display_name);
    let lifted = BlockRepo::remove(&transaction, event_id, user_id)?;
    if lifted
        && let Some(log) = audit_event.or(event_id)
        && EventRepo::get(&transaction, log)?.is_some()
    {
        AuditRepo::insert(
            &transaction,
            log,
            now,
            "Host",
            "Person unblocked",
            name.as_deref(),
            &serde_json::json!({
                "participantId": user_id,
                "scope": if event_id.is_some() { "event" } else { "every event" },
            })
            .to_string(),
        )?;
    }
    commit(transaction)?;
    Ok(lifted)
}

/// Read a Discord account from what a host pastes (D-110): a user ID, a
/// mention such as `<@123>`, or a profile link such as
/// `https://discord.com/users/123`. A Discord user ID is a number of 17 to 20
/// digits. Anything else is `None`, so a typo never blocks a stranger.
pub fn parse_discord_user(text: &str) -> Option<String> {
    let text = text.trim();
    let candidate = if let Some(inner) = text
        .strip_prefix("<@")
        .and_then(|rest| rest.strip_suffix('>'))
    {
        inner.strip_prefix('!').unwrap_or(inner)
    } else if let Some(position) = text.find("/users/") {
        let rest = &text[position + "/users/".len()..];
        let end = rest
            .find(|character: char| !character.is_ascii_digit())
            .unwrap_or(rest.len());
        let (digits, tail) = rest.split_at(end);
        // A link may end with a slash or a query, never with more path.
        if !(tail.is_empty() || tail.starts_with('/') && tail.len() == 1 || tail.starts_with('?')) {
            return None;
        }
        if !(text.starts_with("https://discord.com/")
            || text.starts_with("https://discordapp.com/")
            || text.starts_with("discord.com/"))
        {
            return None;
        }
        digits
    } else {
        text
    };
    (17..=20)
        .contains(&candidate.len())
        .then_some(candidate)
        .filter(|digits| digits.chars().all(|character| character.is_ascii_digit()))
        .filter(|digits| !digits.starts_with('0'))
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pasted_id_a_mention_or_a_profile_link_names_one_account() {
        let id = "284019376512385024";
        for text in [
            id,
            " 284019376512385024 ",
            "<@284019376512385024>",
            "<@!284019376512385024>",
            "https://discord.com/users/284019376512385024",
            "https://discord.com/users/284019376512385024/",
            "https://discordapp.com/users/284019376512385024",
            "discord.com/users/284019376512385024?ref=share",
        ] {
            assert_eq!(parse_discord_user(text).as_deref(), Some(id), "{text}");
        }
        for text in [
            "",
            "Hana",
            "@Hana",
            "12345",
            "284019376512385024x",
            "0284019376512385024",
            "123456789012345678901",
            "https://evil.example/users/284019376512385024",
            "https://discord.com/users/284019376512385024/extra",
            "<@hana>",
        ] {
            assert_eq!(parse_discord_user(text), None, "{text}");
        }
    }

    proptest::proptest! {
        // The parser never panics, and anything it accepts is an ID.
        #[test]
        fn the_parser_returns_only_an_id(text in ".{0,80}") {
            if let Some(id) = parse_discord_user(&text) {
                proptest::prop_assert!((17..=20).contains(&id.len()));
                proptest::prop_assert!(id.chars().all(|character| character.is_ascii_digit()));
            }
        }

        // Every form of one ID gives that ID.
        #[test]
        fn every_form_of_an_id_gives_the_id(id in "[1-9][0-9]{16,19}") {
            for text in [
                id.clone(),
                format!("<@{id}>"),
                format!("<@!{id}>"),
                format!("https://discord.com/users/{id}"),
            ] {
                proptest::prop_assert_eq!(parse_discord_user(&text), Some(id.clone()));
            }
        }
    }

    #[test]
    fn the_neutral_reply_names_no_reason_and_names_the_host() {
        assert!(!BLOCKED_TEXT.to_lowercase().contains("block"));
        assert!(!BLOCKED_TEXT.to_lowercase().contains("ban"));
        assert!(BLOCKED_TEXT.contains("Ask the host"));
    }

    // D-125: a block covers this event unless the host picks every event.
    // scenario: A block defaults to this event
    #[test]
    fn a_block_defaults_to_this_event() {
        assert_eq!(BlockScope::default(), BlockScope::Event);
        let request = BlockRequest::in_event("evt-1", "u1", "Mira", false, "");
        assert_eq!(request.scope(), BlockScope::Event);
        assert!(!request.every_event);
        assert_eq!(request.event_id, Some("evt-1"));
    }
}
