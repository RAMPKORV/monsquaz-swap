//! Durable delivery outbox and dispatcher.
//!
//! The engine enqueues a delivery in the same transaction as the state change.
//! The worker drains pending rows at startup, on a timer, and when inbound work
//! wakes it. The outbox id dedupes effects inside one transaction. Message and
//! channel keys also include the command time, so a later equal message is a
//! distinct delivery.

use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use swap_core::{AssignmentStatus, EventState, Membership};
use swap_db::{
    AssignmentRepo, AuditRepo, Connection, Db, DbError, DeliveryRecord, DeliveryRepo, DmCursorRepo,
    EventRepo, FallbackThreadRepo, HostDecisionRepo, MetaRepo, ParticipantRepo, Transaction,
    TransactionBehavior,
};
use swap_discord::{
    Action, Button, ButtonStyle, CustomId, DiscordChannelId, DiscordError, DiscordPort,
    DiscordUserId, MessageId, OutboundFile, OutboundMessage,
};
use swap_files::{BlobStore, StoreError, sha256_hex};
use thiserror::Error;

use crate::effects::{Effect, PromptAction, prompt_buttons};

const BACKOFF_BASE_SECS: i64 = 30;
const BACKOFF_CAP_SECS: i64 = 900;
/// A row fails after this long of transient errors since the first one, and
/// only after `MIN_FAILED_ATTEMPTS` failed attempts. The attempts happen only
/// while the app runs, so a long shutdown alone cannot fail a row.
const RETRY_WINDOW_SECS: i64 = 86_400;
const MIN_FAILED_ATTEMPTS: i64 = 12;
/// A status post is tried twice, because an edit can fail while the post
/// itself is still deliverable.
const STATUS_POST_ATTEMPTS: i64 = 2;
const PAYLOAD_VERSION: u8 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PendingDelivery {
    /// A DM. `file_ask` marks a text that asks for a file, so its thread copy
    /// gets the @mention line (D-122, R4 participant M2). Older rows have no
    /// flag and read as false.
    Dm {
        user_id: String,
        content: String,
        #[serde(default)]
        file_ask: bool,
    },
    Offer {
        user_id: String,
        event_id: String,
        assignment_id: String,
        track_code: String,
        due_at: i64,
        claim_window_secs: i64,
    },
    File {
        user_id: String,
        track_code: String,
        filename: String,
        sha256: String,
        caption: String,
    },
    Pack {
        user_id: String,
        filename: String,
        sha256: String,
        caption: String,
    },
    Channel {
        channel_id: String,
        content: String,
    },
    HostAlert {
        key: String,
        content: String,
    },
    /// A reminder or a deadline prompt. It carries a Leave button (D-051).
    /// New variants go at the end: the payload encodes the variant index.
    Prompt {
        user_id: String,
        event_id: String,
        content: String,
        #[serde(default)]
        file_ask: bool,
    },
    /// The one restore DM to a person who left (D-051). It carries Confirm
    /// and Decline buttons. It is the only DM that a leaver can get.
    Restore {
        user_id: String,
        event_id: String,
        issued_at: i64,
    },
    /// A claim reminder for an offer (MSW-086). The worker re-checks the
    /// offer status before it sends the DM. `step` keeps one row per step of
    /// the rounds-mode ladder (R4 participant M1); the queue reminder is 0.
    ClaimReminder {
        user_id: String,
        event_id: String,
        assignment_id: String,
        content: String,
        #[serde(default)]
        step: u8,
    },
    /// A prompt with action buttons besides Leave (D-086): extension hours
    /// or the title modal.
    ActionPrompt {
        user_id: String,
        event_id: String,
        content: String,
        action: PromptAction,
        #[serde(default)]
        file_ask: bool,
    },
    /// A DM with choice buttons (D-086): the claim cap, the timezone, the
    /// title, or the extension hours. The buttons are stored as sent.
    ButtonDm {
        user_id: String,
        content: String,
        buttons: Vec<Button>,
        #[serde(default)]
        file_ask: bool,
    },
    /// A file in a public channel. The payload holds the bytes, so a restart
    /// sends the same file.
    ChannelFile {
        channel_id: String,
        filename: String,
        bytes: Vec<u8>,
        content: String,
    },
    /// The leave message (D-090): a DM, so a restore check can read it. It
    /// is the last DM to a person who left.
    Left {
        user_id: String,
        event_id: String,
    },
    /// The reveal DM (MSW-224): one per participant, with their credits and
    /// where the album is. Its key is stable per person and event.
    RevealDm {
        user_id: String,
        event_id: String,
        content: String,
    },
    /// The persistent track card (MSW-235). The first send goes through the
    /// outbox, so a crash cannot lose it. Later changes edit the message that
    /// the worker records under [`track_card_meta_key`].
    TrackCard {
        user_id: String,
        event_id: String,
        content: String,
        buttons: Vec<Button>,
    },
    /// The one living status post (MSW-196). The worker creates the message
    /// when no message id is stored, and edits the stored message otherwise.
    StatusPost {
        event_id: String,
        channel_id: String,
        content: String,
    },
    /// The one message to a removed person (D-058, MSW-116). It is the only
    /// DM that a removed person can get. It is last, because the payload
    /// encodes the variant index.
    Removed {
        user_id: String,
        event_id: String,
    },
    /// The co-host invite (MSW-117): one DM with Accept and Decline button.
    CoHostInvite {
        user_id: String,
        event_id: String,
        expires_at: i64,
    },
    /// One co-host decision card (MSW-266). The worker reads the card row at
    /// send time, so a decision that closed first sends nothing.
    CoHostCard {
        user_id: String,
        event_id: String,
        decision_id: String,
    },
    /// The track card of one turn (M1). Each claim sends a new card, so the
    /// deadline of the newest track is always in view. Before the send, the
    /// worker edits the card of the older turn once to a closed text. The
    /// key holds the turn, so a retry or a host claim sends one card.
    TurnCard {
        user_id: String,
        event_id: String,
        assignment_id: String,
        content: String,
        buttons: Vec<Button>,
    },
    /// The starter pack in the announcement channel (D-125), so anyone can
    /// download it. The worker reads the bytes from the store at send time.
    ChannelPack {
        channel_id: String,
        filename: String,
        sha256: String,
        content: String,
    },
    /// The one answer to a restore ask or invite (R8 delivery, D-127). A
    /// decline goes to a person who stays `Left`, so the leaver block must
    /// let it through. The row is keyed by the restore request, so a second
    /// cycle sends a second answer.
    RestoreAnswer {
        user_id: String,
        event_id: String,
        content: String,
    },
    /// A no-more-extensions prompt (R12). It carries the assignment, so the
    /// worker rebuilds or cancels that turn only, never the person's latest
    /// turn. It is last, because the payload encodes the variant index.
    NoMoreExtensions {
        user_id: String,
        event_id: String,
        assignment_id: String,
        content: String,
        #[serde(default)]
        file_ask: bool,
    },
}

/// The Meta key that holds the message id of one person's track card.
pub(crate) fn track_card_meta_key(event_id: &str, user_id: &str) -> String {
    format!("participant.card.{event_id}.{user_id}")
}

/// The stored card value: `<assignment id>#<reference>`, where the reference
/// is a DM message id or `thread|message`. An older value has no turn.
pub(crate) fn card_meta_value(assignment_id: &str, reference: &str) -> String {
    format!("{assignment_id}#{reference}")
}

/// Split a stored card value into its turn and its message reference.
pub(crate) fn card_meta(value: &str) -> (Option<&str>, &str) {
    match value.split_once('#') {
        Some((assignment_id, reference)) => (Some(assignment_id), reference),
        None => (None, value),
    }
}

/// The card of the turn that a person holds now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackCardState {
    pub assignment_id: String,
    pub content: String,
    pub buttons: Vec<Button>,
}

/// The deadline line of a claimed turn (M1, item 10): the time in both forms
/// and the one way to send.
pub fn card_due_text(turn: crate::copy::TurnName, due_at: i64) -> String {
    format!(
        "{} is due <t:{due_at}:F> (<t:{due_at}:R>). Send the edited file in this chat.",
        turn.your_start()
    )
}

/// The text of a card whose turn is over: one short line, no buttons.
pub fn closed_card_text(conn: &Connection, assignment: &swap_db::AssignmentRecord) -> String {
    // A revoked or superseded turn no longer has a number, so the card does
    // not name one (R7 participant S10).
    if matches!(
        assignment.status,
        AssignmentStatus::Revoked | AssignmentStatus::Superseded
    ) {
        return "This track is no longer yours.".to_string();
    }
    let turn = crate::copy::turn_name(conn, assignment).your_start();
    match assignment.status {
        AssignmentStatus::Submitted => format!("{turn} is done."),
        _ => format!("{turn} is no longer yours."),
    }
}

/// The card of the latest turn of a person, read now. It names the track by
/// the turn, never by a code or a title (D-113).
pub fn track_card_state(
    conn: &Connection,
    event_id: &str,
    user_id: &str,
) -> Result<Option<TrackCardState>, DeliveryError> {
    let name = event_name(conn, event_id);
    let Some(assignment) = AssignmentRepo::latest_for_participant(conn, event_id, user_id)? else {
        return Ok(None);
    };
    let turn = crate::copy::turn_name(conn, &assignment);
    // A paused event judges the turn at the pause start, so the card must not
    // show a stored time that has already passed.
    let event_paused = EventRepo::get(conn, event_id)
        .ok()
        .flatten()
        .is_some_and(|event| event.state == swap_core::EventState::Paused);
    let (content, buttons) = match assignment.status {
        AssignmentStatus::Claimed | AssignmentStatus::Overdue => {
            let Some(due_at) = assignment.due_at else {
                return Ok(None);
            };
            let paused = ParticipantRepo::get(conn, event_id, user_id)?
                .is_some_and(|participant| participant.readiness == swap_core::Readiness::Paused);
            let can_extend = swap_db::DeadlineRepo::get(conn, &assignment.id)?
                .map(|deadline| deadline.extension_count < crate::engine::MAX_EXTENSIONS)
                .unwrap_or(true);
            let queue = is_queue(conn, event_id);
            let due_line = if event_paused {
                format!(
                    "{}. The swap is paused, so your deadline waits.",
                    turn.your_start()
                )
            } else {
                card_due_text(turn, due_at)
            };
            (
                if queue {
                    due_line
                } else {
                    format!("{due_line} {}", crate::copy::STEP_IN_HINT)
                },
                crate::preferences::track_card_buttons(
                    event_id,
                    &assignment.id,
                    &assignment.track_code,
                    due_at,
                    paused,
                    can_extend,
                    queue,
                ),
            )
        }
        AssignmentStatus::Submitted => {
            let paused = ParticipantRepo::get(conn, event_id, user_id)?
                .is_some_and(|participant| participant.readiness == swap_core::Readiness::Paused);
            let waiting = crate::engine::titles_waiting_in(conn, event_id, user_id)
                .map(|(codes, _)| codes.contains(&assignment.track_code))
                .unwrap_or(false);
            let queue = is_queue(conn, event_id);
            let hint = if queue { "" } else { crate::copy::STEP_IN_HINT };
            let content = if waiting {
                format!(
                    "{} is in. Press Name the track to name it. {hint}",
                    turn.your_start()
                )
                .trim_end()
                .to_string()
            } else {
                format!("{} is in. {hint}", turn.your_start())
                    .trim_end()
                    .to_string()
            };
            (
                content,
                crate::preferences::track_card_closed_buttons(
                    event_id,
                    &assignment.id,
                    paused,
                    queue,
                ),
            )
        }
        // A turn that ended after the claim retires its card. Without this
        // edit the card keeps the old due and its buttons answer "that offer
        // ended" forever.
        AssignmentStatus::SkippedAfterClaim
        | AssignmentStatus::Revoked
        | AssignmentStatus::Superseded => (closed_card_text(conn, &assignment), Vec::new()),
        _ => return Ok(None),
    };
    // D-123: the Step in label shows the person's opt-in.
    let mut buttons = buttons;
    crate::preferences::mark_step_in(
        &mut buttons,
        ParticipantRepo::step_in(conn, event_id, user_id)?,
    );
    Ok(Some(TrackCardState {
        assignment_id: assignment.id,
        content: crate::copy::name_event(&name, &content),
        buttons,
    }))
}

/// Queue the card of a person's latest turn. The key holds the turn, so the
/// claim, a refresh, and a host claim send it once.
pub(crate) fn enqueue_turn_card(
    conn: &Connection,
    event_id: &str,
    user_id: &str,
    now: i64,
) -> Result<bool, DeliveryError> {
    let Some(card) = track_card_state(conn, event_id, user_id)? else {
        return Ok(false);
    };
    enqueue_pending(
        conn,
        event_id,
        &PendingDelivery::TurnCard {
            user_id: user_id.to_string(),
            event_id: event_id.to_string(),
            assignment_id: card.assignment_id,
            content: card.content,
            buttons: card.buttons,
        },
        now,
    )
}

/// The text of the restore DM. It names no other participant.
pub const RESTORE_TEXT: &str = "The host asks you to return to the event. Press Confirm to take planned turns again. Press Decline to stay out. If you do nothing, you stay out of the event.";

/// The restore DM of a queue event (R4 participant S7): a queue plans no
/// turns, so Confirm brings offers back.
pub const RESTORE_TEXT_QUEUE: &str = "The host asks you to return to the event. Press Confirm to get offers again. Press Decline to stay out. If you do nothing, you stay out of the event.";

/// True for a queue event, whose cards show no step-in control.
fn is_queue(conn: &Connection, event_id: &str) -> bool {
    EventRepo::get(conn, event_id)
        .ok()
        .flatten()
        .and_then(|event| crate::engine::parse_settings(&event).ok())
        .is_some_and(|settings| settings.mode == crate::settings::Mode::Queue)
}

/// The restore DM text for the event's mode.
fn restore_text(conn: &Connection, event_id: &str, issued_at: i64) -> String {
    let queue = EventRepo::get(conn, event_id)
        .ok()
        .flatten()
        .and_then(|event| crate::engine::parse_settings(&event).ok())
        .is_some_and(|settings| settings.mode == crate::settings::Mode::Queue);
    let base = if queue {
        RESTORE_TEXT_QUEUE
    } else {
        RESTORE_TEXT
    };
    format!(
        "{base} This ask expires <t:{}:f>.",
        issued_at + crate::leave::RESTORE_REQUEST_SECS
    )
}

/// A host alert key with this prefix is a notice. A notice needs no open host
/// decision, so the worker always sends it.
pub(crate) const NOTICE_PREFIX: &str = "notice:";

impl PendingDelivery {
    pub fn from_effect(effect: &Effect) -> Self {
        match effect {
            Effect::Dm {
                user_id,
                content,
                file_ask,
            } => Self::Dm {
                user_id: user_id.clone(),
                content: content.clone(),
                file_ask: *file_ask,
            },
            Effect::Offer {
                user_id,
                event_id,
                assignment_id,
                track_code,
                due_at,
                claim_window_secs,
            } => Self::Offer {
                user_id: user_id.clone(),
                event_id: event_id.clone(),
                assignment_id: assignment_id.clone(),
                track_code: track_code.clone(),
                due_at: *due_at,
                claim_window_secs: *claim_window_secs,
            },
            Effect::TrackFile {
                user_id,
                track_code,
                filename,
                bytes,
                caption,
            } => Self::File {
                user_id: user_id.clone(),
                track_code: track_code.clone(),
                filename: filename.clone(),
                sha256: sha256_hex(bytes),
                caption: caption.clone(),
            },
            Effect::Channel {
                channel_id,
                content,
            } => Self::Channel {
                channel_id: channel_id.clone(),
                content: content.clone(),
            },
            Effect::ChannelFile {
                channel_id,
                filename,
                bytes,
                content,
            } => Self::ChannelFile {
                channel_id: channel_id.clone(),
                filename: filename.clone(),
                bytes: bytes.clone(),
                content: content.clone(),
            },
            Effect::HostAlert { key, content } => Self::HostAlert {
                key: key.clone(),
                content: content.clone(),
            },
            Effect::CoHostInvite {
                user_id,
                event_id,
                expires_at,
            } => Self::CoHostInvite {
                user_id: user_id.clone(),
                event_id: event_id.clone(),
                expires_at: *expires_at,
            },
            Effect::Prompt {
                user_id,
                event_id,
                content,
                action: None,
                file_ask,
            } => Self::Prompt {
                user_id: user_id.clone(),
                event_id: event_id.clone(),
                content: content.clone(),
                file_ask: *file_ask,
            },
            Effect::Prompt {
                user_id,
                event_id,
                content,
                action: Some(action),
                file_ask,
            } => Self::ActionPrompt {
                user_id: user_id.clone(),
                event_id: event_id.clone(),
                content: content.clone(),
                action: action.clone(),
                file_ask: *file_ask,
            },
            Effect::ClaimReminder {
                user_id,
                event_id,
                assignment_id,
                content,
                step,
            } => Self::ClaimReminder {
                user_id: user_id.clone(),
                event_id: event_id.clone(),
                assignment_id: assignment_id.clone(),
                content: content.clone(),
                step: *step,
            },
            Effect::NoMoreExtensions {
                user_id,
                event_id,
                assignment_id,
                content,
                file_ask,
            } => Self::NoMoreExtensions {
                user_id: user_id.clone(),
                event_id: event_id.clone(),
                assignment_id: assignment_id.clone(),
                content: content.clone(),
                file_ask: *file_ask,
            },
            Effect::RevealDm {
                user_id,
                event_id,
                content,
            } => Self::RevealDm {
                user_id: user_id.clone(),
                event_id: event_id.clone(),
                content: content.clone(),
            },
        }
    }

    pub fn recipient_id(&self) -> Option<&str> {
        match self {
            Self::Dm { user_id, .. }
            | Self::Offer { user_id, .. }
            | Self::File { user_id, .. }
            | Self::Pack { user_id, .. }
            | Self::Prompt { user_id, .. }
            | Self::ActionPrompt { user_id, .. }
            | Self::ButtonDm { user_id, .. }
            | Self::ClaimReminder { user_id, .. }
            | Self::NoMoreExtensions { user_id, .. }
            | Self::Restore { user_id, .. }
            | Self::RevealDm { user_id, .. }
            | Self::TrackCard { user_id, .. }
            | Self::Left { user_id, .. }
            | Self::Removed { user_id, .. }
            | Self::CoHostInvite { user_id, .. }
            | Self::TurnCard { user_id, .. }
            | Self::CoHostCard { user_id, .. }
            | Self::RestoreAnswer { user_id, .. } => Some(user_id),
            Self::Channel { .. }
            | Self::ChannelFile { .. }
            | Self::ChannelPack { .. }
            | Self::StatusPost { .. }
            | Self::HostAlert { .. } => None,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Self::Dm { .. } | Self::ButtonDm { .. } => "dm",
            Self::Offer { .. } => "offer",
            Self::File { .. } => "file",
            Self::Pack { .. } => "pack",
            Self::Channel { .. } => "channel",
            Self::HostAlert { .. } => "host_alert",
            Self::Prompt { .. } | Self::ActionPrompt { .. } | Self::NoMoreExtensions { .. } => {
                "prompt"
            }
            Self::Restore { .. } => "restore",
            Self::Left { .. } => "left",
            Self::Removed { .. } => "removed",
            Self::CoHostInvite { .. } => "cohost_invite",
            Self::CoHostCard { .. } => "cohost_card",
            Self::ClaimReminder { .. } => "claim_reminder",
            Self::ChannelFile { .. } => "channel_file",
            Self::ChannelPack { .. } => "channel_pack",
            Self::RevealDm { .. } => "reveal_dm",
            Self::TrackCard { .. } | Self::TurnCard { .. } => "track_card",
            Self::StatusPost { .. } => "status_post",
            Self::RestoreAnswer { .. } => "restore_answer",
        }
    }

    pub fn dedupe_key(&self, now: i64) -> String {
        match self {
            Self::Dm {
                user_id, content, ..
            }
            | Self::ButtonDm {
                user_id, content, ..
            } => {
                // MSW-253: the clock is not part of the key. A reconnect, a
                // retry, or a restore replays the same receipt, and the person
                // must get it once. The recipient and the text identify it.
                format!("dm:{user_id}:{}", sha256_hex(content.as_bytes()))
            }
            Self::Offer {
                event_id,
                assignment_id,
                ..
            } => format!("offer:{event_id}:{assignment_id}"),
            Self::File {
                user_id,
                track_code,
                sha256,
                ..
            } => format!("file:{track_code}:{user_id}:{sha256}"),
            // One starter pack per person and event, whatever the file hash
            // of a re-upload. The join and the seed round can both ask.
            Self::Pack { user_id, .. } => format!("pack:{user_id}"),
            Self::Channel {
                channel_id,
                content,
            } => format!(
                "channel:{channel_id}:{now}:{}",
                sha256_hex(content.as_bytes())
            ),
            Self::HostAlert { key, content } => {
                format!("host_alert:{key}:{now}:{}", sha256_hex(content.as_bytes()))
            }
            Self::Prompt {
                user_id, content, ..
            }
            | Self::ActionPrompt {
                user_id, content, ..
            } => format!("prompt:{user_id}:{now}:{}", sha256_hex(content.as_bytes())),
            Self::NoMoreExtensions {
                user_id,
                assignment_id,
                ..
            } => format!("no_more_extensions:{user_id}:{assignment_id}:{now}"),
            Self::ClaimReminder {
                event_id,
                assignment_id,
                step: 0,
                ..
            } => format!("claim_reminder:{event_id}:{assignment_id}"),
            Self::ClaimReminder {
                event_id,
                assignment_id,
                step,
                ..
            } => format!("claim_reminder:{event_id}:{assignment_id}:{step}"),
            Self::Restore {
                user_id,
                event_id,
                issued_at,
            } => format!("restore:{event_id}:{user_id}:{issued_at}"),
            Self::ChannelFile {
                channel_id,
                filename,
                bytes,
                ..
            } => format!("channel_file:{channel_id}:{filename}:{}", sha256_hex(bytes)),
            Self::ChannelPack {
                channel_id, sha256, ..
            } => format!("channel_pack:{channel_id}:{sha256}"),
            Self::Left { user_id, event_id } => format!("left:{event_id}:{user_id}:{now}"),
            Self::Removed { user_id, event_id } => {
                format!("removed:{event_id}:{user_id}:{now}")
            }
            // One invite DM per person and expiry. A re-invite after a revoke
            // carries a new expiry and is a new message.
            Self::CoHostInvite {
                user_id,
                event_id,
                expires_at,
            } => format!("cohost_invite:{event_id}:{user_id}:{expires_at}"),
            // One card per decision per co-host. The decision id is the key,
            // so a second open of the same decision sends nothing.
            Self::CoHostCard {
                user_id,
                event_id,
                decision_id,
            } => format!("cohost_card:{event_id}:{decision_id}:{user_id}"),
            Self::RevealDm {
                user_id, event_id, ..
            } => format!("reveal_dm:{event_id}:{user_id}"),
            // One durable first card per person and event. A later card edits
            // the message id in Meta, not a new row.
            Self::TrackCard {
                user_id, event_id, ..
            } => format!("track_card:{event_id}:{user_id}"),
            Self::TurnCard {
                user_id,
                event_id,
                assignment_id,
                content,
                ..
            } => format!(
                "turn_card:{event_id}:{user_id}:{assignment_id}:{}",
                sha256_hex(content.as_bytes())
            ),
            Self::StatusPost {
                event_id, content, ..
            } => format!(
                "status_post:{event_id}:{now}:{}",
                sha256_hex(content.as_bytes())
            ),
            // Callers use `enqueue_pending_once` with the restore request as
            // the intent. The fallback key still separates two cycles.
            Self::RestoreAnswer {
                user_id,
                event_id,
                content,
            } => format!(
                "restore_answer:{event_id}:{user_id}:{now}:{}",
                sha256_hex(content.as_bytes())
            ),
        }
    }

    pub(crate) fn encode(&self) -> Result<Vec<u8>, DeliveryError> {
        let mut bytes = vec![PAYLOAD_VERSION];
        bytes.extend(
            bincode::serde::encode_to_vec(self, bincode::config::standard())
                .map_err(|error| DeliveryError::Codec(error.to_string()))?,
        );
        Ok(bytes)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, DeliveryError> {
        let (version, body) = bytes
            .split_first()
            .ok_or_else(|| DeliveryError::Codec("empty payload".to_string()))?;
        if *version != PAYLOAD_VERSION {
            return Err(DeliveryError::Codec(format!(
                "unsupported payload version {version}"
            )));
        }
        let (value, _) = bincode::serde::decode_from_slice(body, bincode::config::standard())
            .map_err(|error| DeliveryError::Codec(error.to_string()))?;
        Ok(value)
    }
}

#[derive(Debug, Error)]
pub enum DeliveryError {
    #[error(transparent)]
    Db(#[from] DbError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("delivery payload is not valid: {0}")]
    Codec(String),
    #[error("delivery transport failed: {0}")]
    Transport(String),
    #[error("the status post could not be recorded: {0}")]
    StatusPost(String),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DeliveryReport {
    pub sent: usize,
    pub retried: usize,
    pub failed: usize,
    pub cancelled: usize,
}

pub(crate) fn enqueue_effect(
    conn: &Connection,
    event_id: &str,
    effect: &Effect,
    now: i64,
) -> Result<bool, DeliveryError> {
    let delivery = PendingDelivery::from_effect(effect);
    // D-127: an expired offer is a static text, and the same person can let
    // two offers expire. The expiry is the occurrence, so the second notice
    // is not deduped by the text.
    if matches!(
        effect,
        Effect::Dm { content, .. }
            if content == &crate::engine::expired_offer_text(false)
                || content == &crate::engine::expired_offer_text(true)
    ) {
        return enqueue_pending_once(
            conn,
            event_id,
            &delivery,
            &format!("expired-offer:{now}"),
            now,
        );
    }
    enqueue_pending(conn, event_id, &delivery, now)
}

/// Drop the unsent title asks of one event. The reveal ends every title, so
/// a queued "Name the track" button would be dead (R13). The row stays as a
/// cancelled record.
pub(crate) fn cancel_pending_title_asks(
    conn: &Connection,
    event_id: &str,
    now: i64,
) -> Result<usize, DeliveryError> {
    let mut cancelled = 0;
    for row in DeliveryRepo::pending_of_kind_for_event(conn, event_id, "prompt", 1_000)? {
        let Ok(PendingDelivery::ActionPrompt {
            action: PromptAction::Title { .. },
            ..
        }) = PendingDelivery::decode(&row.payload)
        else {
            continue;
        };
        if DeliveryRepo::cancel(conn, &row.id, now, "the event revealed")? {
            cancelled += 1;
        }
    }
    Ok(cancelled)
}

/// Drop the unsent copies of one file (MSW-127). A version that left the
/// chain must not reach anyone. The row stays as a cancelled record.
pub(crate) fn cancel_pending_file(
    conn: &Connection,
    track_code: &str,
    sha256: &str,
    now: i64,
) -> Result<usize, DeliveryError> {
    let mut cancelled = 0;
    for row in DeliveryRepo::pending_of_kind(conn, "file", 1_000)? {
        let Ok(delivery) = PendingDelivery::decode(&row.payload) else {
            continue;
        };
        if let PendingDelivery::File {
            track_code: code,
            sha256: sha,
            ..
        } = &delivery
            && code == track_code
            && sha == sha256
            && DeliveryRepo::cancel(conn, &row.id, now, "the file left the album")?
        {
            cancelled += 1;
        }
    }
    Ok(cancelled)
}

/// Queue the track card for a host claim, so a bot that is offline still
/// sends it when it starts. The card is read from the database, so it names
/// the turn and never a code (D-113); `_content` and `_buttons` are kept for
/// callers and not used.
pub fn proxy_track_card(
    conn: &Connection,
    event_id: &str,
    user_id: &str,
    _content: &str,
    _buttons: Vec<Button>,
    now: i64,
) -> Result<bool, DeliveryError> {
    enqueue_turn_card(conn, event_id, user_id, now)
}

/// Queue one DM that the host sent on a participant's behalf. The caller has
/// already written the audit entry.
pub fn proxy_dm(
    conn: &Connection,
    event_id: &str,
    user_id: &str,
    content: &str,
    now: i64,
) -> Result<bool, DeliveryError> {
    enqueue_pending(
        conn,
        event_id,
        &PendingDelivery::Dm {
            user_id: user_id.to_string(),
            content: content.to_string(),
            file_ask: false,
        },
        now,
    )
}

pub(crate) fn enqueue_pending(
    conn: &Connection,
    event_id: &str,
    delivery: &PendingDelivery,
    now: i64,
) -> Result<bool, DeliveryError> {
    if blocked_for_leaver(conn, event_id, delivery)? {
        // D-051: the bot sends no DM to a person who left. Only the restore
        // DM and the reveal DM (D-107) can reach a leaver.
        return Ok(false);
    }
    insert_pending(conn, event_id, delivery, &delivery.dedupe_key(now), now)
}

/// Queue one receipt under the key of the event that caused it, not its
/// text (R3 S3). Two fixes with the same text both get a receipt; a replay
/// of the same fix still gets one.
pub(crate) fn enqueue_pending_once(
    conn: &Connection,
    event_id: &str,
    delivery: &PendingDelivery,
    intent: &str,
    now: i64,
) -> Result<bool, DeliveryError> {
    if blocked_for_leaver(conn, event_id, delivery)? {
        return Ok(false);
    }
    let key = format!(
        "{}:{}:{intent}",
        delivery.kind(),
        delivery.recipient_id().unwrap_or_default()
    );
    insert_pending(conn, event_id, delivery, &key, now)
}

/// The row id that [`enqueue_pending`] or [`enqueue_pending_once`] uses. The
/// caller reads it to tell a pending row from a sent one.
pub(crate) fn pending_row_id(
    event_id: &str,
    delivery: &PendingDelivery,
    intent: Option<&str>,
    now: i64,
) -> String {
    match intent {
        Some(intent) => format!(
            "{event_id}:{}:{}:{intent}",
            delivery.kind(),
            delivery.recipient_id().unwrap_or_default()
        ),
        None => format!("{event_id}:{}", delivery.dedupe_key(now)),
    }
}

/// Queue a second occurrence of a static answer. The key keeps the time, so
/// a sent row does not swallow the next command (D-127).
pub(crate) fn enqueue_pending_occurrence(
    conn: &Connection,
    event_id: &str,
    delivery: &PendingDelivery,
    now: i64,
) -> Result<bool, DeliveryError> {
    if blocked_for_leaver(conn, event_id, delivery)? {
        return Ok(false);
    }
    let key = format!("{}:{}", delivery.dedupe_key(now), now);
    insert_pending(conn, event_id, delivery, &key, now)
}

/// Rebuild the deadline-bearing text of a held row at send time. A pause
/// moves the stored deadline after the row was written, so the frozen text
/// would name the old time (D-127). `None` means the row is stale: its turn
/// is gone or no longer open, so the caller cancels it instead of sending the
/// frozen text or token (R11).
fn with_current_deadline(
    conn: &Connection,
    delivery: &PendingDelivery,
    now: i64,
) -> Option<PendingDelivery> {
    match delivery {
        PendingDelivery::ClaimReminder {
            user_id,
            event_id,
            assignment_id,
            content,
            step,
        } => {
            let current = AssignmentRepo::get(conn, assignment_id)
                .ok()
                .flatten()
                .and_then(|assignment| assignment.claim_deadline_at)
                .map(|deadline| crate::engine::claim_reminder_text(*step, deadline))
                .unwrap_or_else(|| content.clone());
            Some(PendingDelivery::ClaimReminder {
                user_id: user_id.clone(),
                event_id: event_id.clone(),
                assignment_id: assignment_id.clone(),
                content: current,
                step: *step,
            })
        }
        PendingDelivery::ActionPrompt {
            user_id,
            event_id,
            content,
            action: PromptAction::Title { track_code },
            file_ask,
        } => {
            let rebuilt = (|| {
                let due = crate::engine::queue_title_deadline_in(conn, event_id).ok()??;
                let assignment = AssignmentRepo::get(conn, track_code).ok().flatten()?;
                let event = EventRepo::get(conn, event_id).ok().flatten()?;
                let clock = crate::engine::deadline_clock(conn, event_id, now).ok()?;
                let stopped = crate::engine::queue_stopped_in(conn, event_id).ok()?;
                let turn = crate::copy::turn_name(conn, &assignment);
                Some(if event.state == EventState::Paused {
                    crate::copy::queue_title_ask_paused(turn, stopped)
                } else {
                    crate::copy::queue_title_ask(turn, due, stopped, clock > due)
                })
            })()
            .unwrap_or_else(|| content.clone());
            Some(PendingDelivery::ActionPrompt {
                user_id: user_id.clone(),
                event_id: event_id.clone(),
                content: rebuilt,
                action: PromptAction::Title {
                    track_code: track_code.clone(),
                },
                file_ask: *file_ask,
            })
        }
        PendingDelivery::ActionPrompt {
            user_id,
            event_id,
            action:
                PromptAction::Extend {
                    assignment_id,
                    due_at: _,
                },
            file_ask,
            ..
        } => {
            // R10-1/R11: the resume moves the stored deadline, so a held edit
            // reminder rebuilds both its text and its Extend token from the
            // live assignment at send time. A turn that is gone or no longer
            // Claimed/Overdue is stale; never send the old text or token.
            let assignment = AssignmentRepo::get(conn, assignment_id).ok().flatten()?;
            if !matches!(
                assignment.status,
                AssignmentStatus::Claimed | AssignmentStatus::Overdue
            ) {
                return None;
            }
            let due = assignment.due_at?;
            let turn = crate::copy::turn_name(conn, &assignment);
            let mut content = if due > now {
                format!(
                    "{} is due <t:{due}:F> (<t:{due}:R>). Send your edited file here.",
                    turn.your_start()
                )
            } else {
                format!(
                    "The edit deadline for {} has passed. Send your file here to finish, or press Extend for more time.",
                    turn.your()
                )
            };
            // The pause holds the skip time too, so rebuild the one sentence
            // that names it (R3 S6).
            if let Ok(Some(skip)) = crate::engine::auto_skip_at_in(conn, event_id, due) {
                content.push_str(&format!(
                    " If no file arrives by <t:{skip}:F>, the bot skips this turn."
                ));
            }
            Some(PendingDelivery::ActionPrompt {
                user_id: user_id.clone(),
                event_id: event_id.clone(),
                content,
                action: PromptAction::Extend {
                    assignment_id: assignment_id.clone(),
                    due_at: due,
                },
                file_ask: *file_ask,
            })
        }
        PendingDelivery::NoMoreExtensions {
            user_id,
            event_id,
            assignment_id,
            content: _,
            file_ask,
        } => {
            // R12: rebuild or cancel that turn only. The row carries the
            // assignment id, so another turn of the same person cannot make
            // it look open.
            let assignment = AssignmentRepo::get(conn, assignment_id).ok().flatten()?;
            if !matches!(
                assignment.status,
                AssignmentStatus::Claimed | AssignmentStatus::Overdue
            ) {
                return None;
            }
            let due = assignment.due_at?;
            let turn = crate::copy::turn_name(conn, &assignment);
            let mut rebuilt = crate::copy::no_more_extensions(turn, due, now, now, false);
            if let Ok(Some(skip)) = crate::engine::auto_skip_at_in(conn, event_id, due) {
                rebuilt.push_str(&format!(
                    " If no file arrives by <t:{skip}:F>, the bot skips this turn."
                ));
            }
            Some(PendingDelivery::NoMoreExtensions {
                user_id: user_id.clone(),
                event_id: event_id.clone(),
                assignment_id: assignment_id.clone(),
                content: rebuilt,
                file_ask: *file_ask,
            })
        }
        PendingDelivery::Prompt { content, .. }
            if content.starts_with("No more extensions for") =>
        {
            // An older build stored this prompt without the assignment id. It
            // cannot be rebuilt for one turn, so never send its stale time.
            None
        }
        _ => Some(delivery.clone()),
    }
}

fn insert_pending(
    conn: &Connection,
    event_id: &str,
    delivery: &PendingDelivery,
    key: &str,
    now: i64,
) -> Result<bool, DeliveryError> {
    let payload = delivery.encode()?;
    let id = format!("{event_id}:{key}");
    Ok(DeliveryRepo::enqueue(
        conn,
        &id,
        event_id,
        delivery.recipient_id(),
        delivery.kind(),
        &payload,
        now,
    )?)
}

/// True when the delivery goes to a person who left or was removed and is not
/// the restore DM, the one removal DM, or the reveal DM (D-107).
fn blocked_for_leaver(
    conn: &Connection,
    event_id: &str,
    delivery: &PendingDelivery,
) -> Result<bool, DeliveryError> {
    if matches!(
        delivery,
        PendingDelivery::Restore { .. }
            | PendingDelivery::Left { .. }
            | PendingDelivery::Removed { .. }
            | PendingDelivery::RevealDm { .. }
            | PendingDelivery::RestoreAnswer { .. }
    ) {
        return Ok(false);
    }
    let Some(user_id) = delivery.recipient_id() else {
        return Ok(false);
    };
    Ok(
        ParticipantRepo::get(conn, event_id, user_id)?.is_some_and(|participant| {
            matches!(
                participant.membership,
                Membership::Left | Membership::Removed
            )
        }),
    )
}

/// The Leave button that goes on every DM with a file or a prompt (D-051).
pub(crate) fn leave_button(event_id: &str) -> Vec<Button> {
    CustomId::new(event_id, Action::Leave, None)
        .map(|custom_id| {
            vec![Button {
                custom_id: custom_id.to_string(),
                label: "Leave event".to_string(),
                style: ButtonStyle::Secondary,
            }]
        })
        .unwrap_or_default()
}

/// The classic offer DM (M2): the one time is the edit deadline too, so the
/// text says so. The cost of Skip stays behind the "What happens?" button.
pub fn offer_content(due_at: i64) -> String {
    format!(
        "A track for you. Claim it, edit it, and send it back by <t:{due_at}:F> (<t:{due_at}:R>)."
    )
}

/// The queue offer DM (M2): the claim window, then the edit time after the
/// claim.
pub fn offer_content_queue(claim_at: i64, edit_secs: i64) -> String {
    format!(
        "A track for you. Claim it by <t:{claim_at}:f>. After you claim, you have {} to send it back.",
        span(edit_secs)
    )
}

/// A length of time in words: "24 hours", "3 days".
pub fn span(secs: i64) -> String {
    let hours = (secs.max(3_600) + 1_799) / 3_600;
    if hours >= 48 && hours % 24 == 0 {
        format!("{} days", hours / 24)
    } else if hours == 1 {
        "1 hour".to_string()
    } else {
        format!("{hours} hours")
    }
}

/// The offer text of one stored offer, read at send time. A classic planned
/// offer has one deadline; a queue offer and a chain fill-in offer have a
/// claim window and an edit window after the claim.
pub(crate) fn offer_text(conn: &Connection, assignment_id: &str, due_at: i64) -> String {
    let Ok(Some(assignment)) = AssignmentRepo::get(conn, assignment_id) else {
        return offer_content(due_at);
    };
    let settings = EventRepo::get(conn, &assignment.event_id)
        .ok()
        .flatten()
        .and_then(|event| crate::engine::parse_settings(&event).ok())
        .unwrap_or_default();
    let claim_at = assignment
        .claim_deadline_at
        .or(assignment.due_at)
        .unwrap_or(due_at);
    if settings.mode == crate::settings::Mode::Queue {
        return offer_content_queue(claim_at, settings.round_window_secs);
    }
    let chained = swap_db::FillInChainRepo::active_for_assignment(conn, &assignment.id)
        .ok()
        .flatten()
        .is_some();
    if chained {
        return offer_content_queue(claim_at, settings.fill_in_window_secs);
    }
    offer_content(assignment.due_at.unwrap_or(due_at))
}

/// The derived maximum and the one place that changes it (D-077, MSW-251). The
/// join DM and the welcome for a person a host adds read the same sentence.
pub fn change_limit_line(maximum: u32, can_change: bool, button: bool) -> String {
    let tracks = if maximum == 1 { "track" } else { "tracks" };
    if can_change {
        // D-122: only rounds mode lets people pick, and there Round 1 closes.
        // The join DM carries the button; a receipt and the status name the
        // command, because they have no button.
        if button {
            format!(
                "You will edit up to {maximum} {tracks}. Press Change limit to change that until Round 1 closes."
            )
        } else {
            format!(
                "You will edit up to {maximum} {tracks}. Open /swap status in the event server to change that until Round 1 closes."
            )
        }
    } else {
        format!("You will edit up to {maximum} {tracks}. The host sets this number.")
    }
}

/// The welcome for a person a host adds mid-event (MSW-260). The swap is
/// already running, so the first DM is not an offer for a track that nobody
/// explained. They have no seed of their own, so nothing asks them for one.
/// `phase` names the open round or the state between rounds.
pub fn fill_in_welcome(
    event_name: &str,
    maximum: Option<u32>,
    phase: &str,
    pack: bool,
    open_schedule: bool,
    queue_follows: bool,
) -> String {
    let pack_line = if pack {
        " Your starter pack is in a separate message in this chat."
    } else {
        ""
    };
    let cap_line = match maximum {
        Some(_) if queue_follows => {
            "How many tracks you claim follows the tracks in the queue.".to_string()
        }
        Some(maximum) => crate::delivery::change_limit_line(maximum, false, false),
        None if queue_follows => {
            "How many tracks you claim follows the tracks in the queue.".to_string()
        }
        None => "The host can set a cap on the tracks you claim. Until then, it follows the tracks in the event.".to_string(),
    };
    crate::copy::name_event(
        event_name,
        &format!(
            "You're in. {phase}{pack_line} {}\n{}\n{}",
            crate::copy::fill_in_notice(),
            cap_line,
            crate::copy::join_rules(open_schedule)
        ),
    )
}

/// The private answer to the offer's "What happens?" button.
pub const OFFER_EXPLANATION: &str = "Claim it and the file arrives. Edit it, send it back. Skip hands the track back; it may come to you again later. If you do nothing, the offer ends and the track goes back to the queue; it can return to you only if no one else can take it.";

/// The caption of the track file after a claim (M1). It names the turn and
/// the deadline, so the newest message in view always holds the time. The
/// file carries the sealed track token on its Leave button (D-090, D-113).
pub fn track_file_caption(turn: crate::copy::TurnName, due_at: i64, paused: bool) -> String {
    if paused {
        // The resume moves the stored deadline, so the caption names no time.
        return format!(
            "{}. The swap is paused, so your deadline waits. Send the edited file in this chat. {}",
            turn.your_start(),
            crate::copy::LINK_TIP
        );
    }
    format!(
        "{}. Edit the file and send it back here by <t:{due_at}:F> (<t:{due_at}:R>). {}",
        turn.your_start(),
        crate::copy::LINK_TIP
    )
}

/// The receipt for a skip. Restore recovery reads the sealed token on its
/// button (D-090, D-113); old text forms stay in the parser.
pub fn skip_receipt(
    turn: crate::copy::TurnName,
    claimed: bool,
    next_offer: bool,
    stopped: bool,
) -> String {
    if stopped {
        return if claimed {
            format!(
                "You skipped {}. You will not get it again. The queue is stopped, so the track stays out and no more offers come.",
                turn.your()
            )
        } else {
            "You passed on this track. The queue is stopped, so it stays out and no more offers come."
                .to_string()
        };
    }
    // A skip before a claim writes no seen row, so the track can come back.
    // An offer never names the track, so its receipt does not either.
    let done = if claimed {
        format!("You skipped {}. You will not get it again.", turn.your())
    } else {
        "You passed on this track. It can come back to you later.".to_string()
    };
    if next_offer {
        format!("{done} Your next offer arrives here if there is one.")
    } else {
        done
    }
}

/// Queue a participant DM with the sealed token of one track on its Leave
/// button, so a restore check can read it back (D-090, D-113).
#[allow(clippy::too_many_arguments)]
pub(crate) fn enqueue_evidence_dm(
    conn: &Connection,
    event_id: &str,
    user_id: &str,
    content: &str,
    file_ask: bool,
    kind: crate::restore_recovery::Evidence,
    track_code: &str,
    extra: Vec<Button>,
    intent: Option<&str>,
    now: i64,
) -> Result<bool, DeliveryError> {
    let mut buttons = extra;
    buttons.extend(crate::restore_recovery::evidence_button(
        conn, event_id, user_id, kind, track_code,
    ));
    let delivery = PendingDelivery::ButtonDm {
        user_id: user_id.to_string(),
        content: content.to_string(),
        buttons,
        file_ask,
    };
    match intent {
        Some(intent) => enqueue_pending_once(conn, event_id, &delivery, intent, now),
        None => enqueue_pending(conn, event_id, &delivery, now),
    }
}

/// The "Add a note" button of a submission receipt (D-117). The token is the
/// turn, so the note belongs to that edit.
pub fn note_button(event_id: &str, assignment_id: &str) -> Vec<Button> {
    CustomId::new(event_id, Action::Note, Some(assignment_id.to_string()))
        .map(|custom_id| {
            vec![Button {
                custom_id: custom_id.to_string(),
                label: "Add a note".to_string(),
                style: ButtonStyle::Secondary,
            }]
        })
        .unwrap_or_default()
}

/// The one host deadline card (MSW-281). The host alert thread gets the same
/// numbered layout as a co-host DM, so the two surfaces cannot drift.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostCard {
    pub content: String,
    pub buttons: Vec<Button>,
}

/// The card line: the turn that passed its deadline, its round, and the person
/// editing it. `track` is the host name of the track, "Mira's track" (D-113, D-122).
pub fn host_turn_line(track: &str, person: &str, round_no: u32) -> String {
    format!("{track} passed its deadline in Round {round_no}. {person} can still send a file.")
}

/// The four host actions for one overdue turn. Reassign names the person and
/// the round, because those are the two values that the host must know.
pub fn host_turn_options(
    person: &str,
    track: &str,
    round_no: u32,
    can_extend: bool,
) -> Vec<(String, String)> {
    let mut options = vec![
        (
            "6 more hours".to_string(),
            "The deadline moves 6 hours later. One extension is used. The person editing it can still send a file."
                .to_string(),
        ),
        (
            "Mark missed".to_string(),
            format!(
                "The turn ends. {person} never gets {track} again, and the track goes on with no edit."
            ),
        ),
        (
            "Keep waiting".to_string(),
            "Nothing changes. The decision stays open.".to_string(),
        ),
        (
            "Reassign".to_string(),
            format!(
                "The turn of {person} ends and {track} waits for a new editor in Round {round_no}. Pick the person in the host app."
            ),
        ),
    ];
    if !can_extend {
        options.retain(|(label, _)| label != "6 more hours");
    }
    options
}

/// The short code of one host option. A button carries it, so a card that
/// changed after it was sent can never run another option.
fn host_option_code(label: &str) -> &'static str {
    match label {
        "6 more hours" => "e",
        "Mark missed" => "m",
        "Keep waiting" => "w",
        "Reassign" => "r",
        _ => "x",
    }
}

/// The card of one overdue turn, read at send time so it names the person
/// editing it.
pub fn host_turn_card(
    conn: &Connection,
    assignment: &swap_db::AssignmentRecord,
) -> Result<HostCard, DeliveryError> {
    let person = ParticipantRepo::get(conn, &assignment.event_id, &assignment.participant_id)?
        .map(|participant| participant.display_name)
        .unwrap_or_else(|| "A participant".to_string());
    let round_no = assignment.round + 2;
    let track = crate::copy::track_label(conn, &assignment.event_id, &assignment.track_code);
    let can_extend = swap_db::DeadlineRepo::get(conn, &assignment.id)?
        .map(|deadline| deadline.extension_count < crate::engine::MAX_EXTENSIONS)
        .unwrap_or(true);
    let options = host_turn_options(&person, &track, round_no, can_extend);
    let content = crate::cohost_card::card_text(
        "Host decision.",
        &host_turn_line(&track, &person, round_no),
        &options,
    );
    // The number is the display order, and the code is the action. The press
    // checks the code, so a hidden option never shifts what a number runs.
    let buttons = options
        .iter()
        .enumerate()
        .filter_map(|(index, (label, _))| {
            let token = format!(
                "{}-{}-{}",
                assignment.id,
                index + 1,
                host_option_code(label)
            );
            let custom_id =
                swap_discord::CustomId::new(&assignment.event_id, Action::HostDecide, Some(token))
                    .ok()?;
            Some(swap_discord::Button {
                custom_id: custom_id.to_string(),
                label: format!("{} · {label}", index + 1),
                style: if index == 0 {
                    swap_discord::ButtonStyle::Primary
                } else {
                    swap_discord::ButtonStyle::Secondary
                },
            })
        })
        .collect();
    Ok(HostCard { content, buttons })
}

/// The card for one host alert, or `None` when the alert is a plain line. Only
/// an overdue turn gets the four actions (MSW-281).
fn host_card_for(
    conn: &Connection,
    event_id: &str,
    key: &str,
) -> Result<Option<HostCard>, DeliveryError> {
    let Some(decision) = HostDecisionRepo::open_for_key(conn, event_id, key)? else {
        return Ok(None);
    };
    if decision.kind != "overdue" {
        return Ok(None);
    }
    let Some(assignment_id) = decision.assignment_id else {
        return Ok(None);
    };
    let Some(assignment) = AssignmentRepo::get(conn, &assignment_id)? else {
        return Ok(None);
    };
    Ok(Some(host_turn_card(conn, &assignment)?))
}

/// Run one press on a host deadline card. The host check is the press channel:
/// the card exists only in the bot's private alert thread (MSW-281, D-086).
pub fn press_host_card(
    db: &Db,
    event_id: &str,
    alert_channel: Option<&str>,
    channel_id: Option<&str>,
    token: &str,
    now: i64,
) -> Result<String, String> {
    let Some(alert_channel) = alert_channel else {
        return Err("The host decides this in the host app.".to_string());
    };
    let thread = MetaRepo::get(db.conn(), &format!("host_alert_thread:{alert_channel}"))
        .map_err(|error| error.to_string())?;
    if thread.as_deref() != channel_id {
        return Err("This button is not in the host alert thread.".to_string());
    }
    let mut parts = token.splitn(3, '-');
    let assignment_id = parts
        .next()
        .ok_or_else(|| "That button belongs to a card that no longer works.".to_string())?;
    let option: u8 = parts
        .next()
        .and_then(|option| option.parse().ok())
        .ok_or_else(|| "That button belongs to a card that no longer works.".to_string())?;
    let pressed_code = parts.next();
    let decision = HostDecisionRepo::open_for_assignment(db.conn(), assignment_id, "overdue")
        .map_err(|error| error.to_string())?;
    if decision.is_none_or(|decision| decision.event_id != event_id) {
        return Err("The host already decided this. Nothing changed.".to_string());
    }
    // The card may hide an option at the extension limit, so the pressed
    // number is read against the same list the card was built from.
    let assignment = AssignmentRepo::get(db.conn(), assignment_id)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "That button belongs to an older card.".to_string())?;
    let person = ParticipantRepo::get(db.conn(), event_id, &assignment.participant_id)
        .map_err(|error| error.to_string())?
        .map(|participant| participant.display_name)
        .unwrap_or_else(|| "A participant".to_string());
    let track = crate::copy::track_label(db.conn(), event_id, &assignment.track_code);
    let can_extend = swap_db::DeadlineRepo::get(db.conn(), assignment_id)
        .map_err(|error| error.to_string())?
        .map(|deadline| deadline.extension_count < crate::engine::MAX_EXTENSIONS)
        .unwrap_or(true);
    let options = host_turn_options(&person, &track, assignment.round + 2, can_extend);
    let current = options
        .get(option as usize - 1)
        .map(|(label, _)| host_option_code(label));
    let code = match pressed_code {
        // A coded button must still name the option at that number.
        Some(code) => {
            if current != Some(code) {
                return Err("That card is out of date. Use the newest one.".to_string());
            }
            code.to_string()
        }
        // An older card numbered the fixed list: 1 extend, 2 missed, 3 wait,
        // 4 reassign. With any other list the old number cannot be read, so
        // refuse rather than run a different action.
        None if options.len() != 4 => {
            return Err("That card is out of date. Use the newest one.".to_string());
        }
        None => match option {
            1 => "e".to_string(),
            2 => "m".to_string(),
            3 => "w".to_string(),
            4 => "r".to_string(),
            _ => return Err("That button belongs to an older card.".to_string()),
        },
    };
    let actor = crate::cohost::Actor::Host;
    let reason = "the host decided the deadline in the alert thread";
    let answer = match code.as_str() {
        "e" => {
            crate::engine::decide_deadline_as(db, assignment_id, "extend", 6, reason, now, &actor)
                .map(|_| "Done. The deadline moved.".to_string())
        }
        "m" => {
            crate::engine::decide_deadline_as(db, assignment_id, "missed", 0, reason, now, &actor)
                .map(|_| "Done. The turn is marked missed.".to_string())
        }
        "w" => crate::engine::decide_deadline_as(db, assignment_id, "wait", 0, reason, now, &actor)
            .map(|_| "Done. The decision stays open.".to_string()),
        "r" => crate::mid_event::reassign_turn(db, event_id, assignment_id, now)
            .map(|()| "Done. The track waits for a new editor.".to_string()),
        _ => return Err("That button belongs to an older card.".to_string()),
    };
    answer.map_err(|error| error.to_string())
}

/// The receipt for a submission. Restore recovery reads the sealed token on
/// its button (D-090, D-113); the text names the turn, never a code.
///
/// The receipt does not show the track's version number (R3 S4): the reader
/// learns only that their file, or their newer file, is in. A late file is
/// not the final version: the track still travels (MSW-283). A newer file
/// counts only while the track waits (D-121 amendment).
pub fn receipt_content(
    turn: crate::copy::TurnName,
    replacement: bool,
    due_at: Option<i64>,
    late: bool,
    paused: bool,
) -> String {
    let track = turn.your();
    let got = if replacement {
        format!("Got your newer file for {track}.")
    } else {
        format!("Got your file for {track}.")
    };
    if late {
        // D-123: the submission closes the overdue decision, so the file
        // counts and the track goes on.
        return format!("{got} It arrived late but counts.");
    }
    // D-126/R11: a submitted turn is not shifted on resume, so its edit
    // deadline is fixed. The paused receipt names that stored time, not a
    // time that the resume will move.
    if paused {
        return match due_at {
            Some(due) => format!("{got} The edit deadline is fixed at <t:{due}:f>."),
            None => got,
        };
    }
    match due_at {
        Some(due) => format!(
            "{got} You can send a newer file before <t:{due}:f> if the track has not gone on to the next person."
        ),
        None => got,
    }
}

/// The DM when the host adds a file for a participant (MSW-201). The host
/// name, any path, and the participant id stay out of the copy.
///
/// R4 participant S3: a newer participant file counts only before the
/// deadline and while the track waits, so a window is named only then. After
/// the deadline the host's file closes the turn and counts. A submitted turn
/// is not shifted on resume, so while the event is paused the copy names the
/// fixed stored deadline (D-126, R11).
pub fn host_added_file(
    turn: crate::copy::TurnName,
    due_at: Option<i64>,
    now: i64,
    paused: bool,
) -> String {
    let track = turn.your();
    let added = format!("The host added a file for {track} on your behalf.");
    if paused && due_at.is_some_and(|due| due > now) {
        return match due_at {
            Some(due) => format!(
                "{added} The edit deadline is fixed at <t:{due}:f>. You can send a newer file before then while the track waits."
            ),
            None => added,
        };
    }
    match due_at {
        Some(due) if due > now => format!(
            "{added} You can send a newer file before <t:{due}:f> if the track has not gone on to the next person."
        ),
        Some(_) => format!("{added} The deadline has passed, so this file counts."),
        None => added,
    }
}

/// The offer DM buttons: Claim this offer, Skip it, or Leave the event. The
/// claim button carries the assignment, so a late press cannot claim a newer
/// offer by mistake.
pub(crate) fn offer_buttons(event_id: &str, assignment_id: &str) -> Vec<Button> {
    let claim = CustomId::new(event_id, Action::Claim, Some(assignment_id.to_string()))
        .or_else(|_| CustomId::new(event_id, Action::Claim, None));
    // The Skip button names the same offer, so a late press on an old offer
    // answers "That offer ended" instead of burning a newer track.
    let skip = CustomId::new(event_id, Action::Skip, Some(assignment_id.to_string()))
        .or_else(|_| CustomId::new(event_id, Action::Skip, None));
    // The explanation is a private answer, and it names the same offer, so
    // an old offer answers "That offer ended" instead of explaining a live one.
    let help = CustomId::new(event_id, Action::OfferHelp, Some(assignment_id.to_string()))
        .or_else(|_| CustomId::new(event_id, Action::OfferHelp, None));
    let mut buttons = Vec::new();
    for (custom_id, label, style) in [
        (claim, "Claim", ButtonStyle::Primary),
        (skip, "Skip", ButtonStyle::Secondary),
        (help, "What happens?", ButtonStyle::Secondary),
    ] {
        if let Ok(custom_id) = custom_id {
            buttons.push(Button {
                custom_id: custom_id.to_string(),
                label: label.to_string(),
                style,
            });
        }
    }
    buttons.extend(leave_button(event_id));
    buttons
}

/// The one button on the leave receipt (D-107). It asks the host to restore
/// the person who pressed it, and it audits the ask.
pub(crate) fn restore_ask_button(event_id: &str) -> Vec<Button> {
    CustomId::new(event_id, Action::AskRestore, None)
        .map(|custom_id| {
            vec![Button {
                custom_id: custom_id.to_string(),
                label: "Ask the host to restore me".to_string(),
                style: ButtonStyle::Secondary,
            }]
        })
        .unwrap_or_default()
}

fn restore_buttons(event_id: &str) -> Vec<Button> {
    let mut buttons = Vec::new();
    for (action, label, style) in [
        (Action::ConfirmRestore, "Confirm", ButtonStyle::Primary),
        (Action::DeclineRestore, "Decline", ButtonStyle::Secondary),
    ] {
        if let Ok(custom_id) = CustomId::new(event_id, action, None) {
            buttons.push(Button {
                custom_id: custom_id.to_string(),
                label: label.to_string(),
                style,
            });
        }
    }
    buttons
}

/// Production dispatcher. The database sits behind a mutex, so the future is
/// Send and the lock is never held across a Discord call.
#[derive(Clone)]
pub struct DeliveryWorker {
    db: Arc<Mutex<Db>>,
    store: BlobStore,
    alert_channel: Option<String>,
    fallback_channel: Option<String>,
    /// The bot owner or team owner, added to the private host alert thread so
    /// a host without MANAGE_THREADS can read it.
    host_user: Option<String>,
}

/// What one send step did.
enum SendStep {
    /// The row is already recorded, for example a stale alert. The loop goes
    /// to the next row.
    Done,
    /// The send produced this result, and the caller records it.
    Send(Result<Option<MessageId>, DiscordError>),
}

/// The name of a private fallback thread for one person.
fn thread_label(event_name: &str, display_name: &str) -> String {
    if display_name.is_empty() {
        format!("{event_name} · private")
    } else {
        format!("{event_name} · {display_name}")
    }
}

/// True when Discord refuses a thread action because the thread is archived.
/// A fresh thread replaces an archived one (D-127).
fn thread_archived(error: &DiscordError) -> bool {
    matches!(error, DiscordError::Other(message)
        if message.contains("50083") || message.contains("archived"))
}

impl DeliveryWorker {
    pub fn new(db: Arc<Mutex<Db>>, store: BlobStore) -> Self {
        Self {
            db,
            store,
            alert_channel: None,
            fallback_channel: None,
            host_user: None,
        }
    }

    pub fn with_alert_channel(mut self, channel_id: impl Into<String>) -> Self {
        self.alert_channel = Some(channel_id.into());
        self
    }

    pub fn with_fallback_channel(mut self, channel_id: impl Into<String>) -> Self {
        self.fallback_channel = Some(channel_id.into());
        self
    }

    pub fn with_host_user(mut self, user_id: impl Into<String>) -> Self {
        let user_id = user_id.into();
        if !user_id.trim().is_empty() {
            self.host_user = Some(user_id);
        }
        self
    }

    /// The private-thread fallback for a closed DM. A new thread is stored on
    /// the row only after the member add and the first send both succeed
    /// (D-127). A transient failure therefore retries the member add and the
    /// notice, and never records a thread that the person cannot open.
    async fn fallback(
        &self,
        discord: &dyn DiscordPort,
        row: &DeliveryRecord,
        delivery: &PendingDelivery,
        error: &DiscordError,
        now: i64,
    ) -> Result<bool, DiscordError> {
        if !matches!(error, DiscordError::DmClosed) {
            return Ok(false);
        }
        let Some(channel) = &self.fallback_channel else {
            return Ok(false);
        };
        let after_reveal = {
            let db = db_guard(self);
            title_ask_after_reveal(db.conn(), &row.event_id, delivery)
                .map_err(|error| DiscordError::Other(error.to_string()))?
        };
        if after_reveal {
            let db = db_guard(self);
            DeliveryRepo::cancel(db.conn(), &row.id, now, "the event revealed")
                .map_err(|error| DiscordError::Other(error.to_string()))?;
            return Ok(false);
        }
        let delivery = {
            let db = db_guard(self);
            with_current_deadline(db.conn(), delivery, now)
        };
        let Some(delivery) = delivery else {
            let db = db_guard(self);
            DeliveryRepo::cancel(db.conn(), &row.id, now, "the turn is no longer open")
                .map_err(|error| DiscordError::Other(error.to_string()))?;
            return Ok(false);
        };
        let delivery = &delivery;
        let Some(user_id) = user_of(delivery) else {
            return Ok(false);
        };
        let (event_name, display_name, stored) = {
            let db = db_guard(self);
            let name = event_name(db.conn(), &row.event_id);
            let display = ParticipantRepo::get(db.conn(), &row.event_id, user_id)
                .ok()
                .flatten()
                .map(|participant| participant.display_name)
                .unwrap_or_default();
            let stored = FallbackThreadRepo::get(db.conn(), &row.event_id, user_id)
                .map_err(|error| DiscordError::Other(error.to_string()))?;
            let mut thread = stored.as_ref().map(|record| record.thread_id.clone());
            if thread.is_none() {
                // D-127: a legacy delivery row can still name the thread. The
                // migration backfills the table; this covers a row written
                // after it.
                thread = DeliveryRepo::fallback_thread_for(db.conn(), &row.event_id, user_id)
                    .ok()
                    .flatten();
                if let Some(thread_id) = &thread {
                    FallbackThreadRepo::insert(
                        db.conn(),
                        &row.event_id,
                        user_id,
                        thread_id,
                        row.created_at,
                    )
                    .map_err(|error| DiscordError::Other(error.to_string()))?;
                }
            }
            (name, display, thread)
        };
        let in_thread = stored.is_some();
        let (thread, created) = match stored {
            Some(thread) => {
                // D-127: a stored thread may come from an upgrade whose
                // member add failed, or it may be archived. Ensure the person
                // is in it before the first send; an archived thread is
                // replaced by a fresh one that is stored only after the add.
                let thread = DiscordChannelId::new(thread);
                match discord
                    .add_thread_member(&thread, &DiscordUserId::new(user_id.to_string()))
                    .await
                {
                    Ok(()) => (thread, false),
                    Err(error) if thread_archived(&error) => {
                        let thread = discord
                            .create_private_thread(
                                &DiscordChannelId::new(channel.clone()),
                                &thread_label(&event_name, &display_name),
                            )
                            .await?;
                        discord
                            .add_thread_member(&thread, &DiscordUserId::new(user_id.to_string()))
                            .await?;
                        (thread, true)
                    }
                    Err(error) => return Err(error),
                }
            }
            None => {
                // One thread per person, named so the host can tell them
                // apart. Every later fallback reuses this row.
                let thread = discord
                    .create_private_thread(
                        &DiscordChannelId::new(channel.clone()),
                        &thread_label(&event_name, &display_name),
                    )
                    .await?;
                // D-127: add the person before the first message. A thread
                // that the person cannot open must never become the stored
                // channel, so a transient failure stops here and the retry
                // creates a thread and adds the person again.
                discord
                    .add_thread_member(&thread, &DiscordUserId::new(user_id.to_string()))
                    .await?;
                (thread, true)
            }
        };
        // The first message explains the thread; later messages do not repeat
        // it. The notice rides on the payload so one message does the work.
        let bot = discord.current_user_id().await.ok();
        let file_line = crate::copy::thread_file_line(bot.as_ref().map(|bot| bot.0.as_str()));
        let notice = if created {
            format!(
                "Your direct messages are closed, so this private thread carries your swap messages. {file_line} The buttons on each message work here.\n\n"
            )
        } else {
            String::new()
        };
        // D-121, D-122: every thread message that asks for a file says how
        // to send one here. The sender marks a file ask explicitly; a file, a
        // pack caption, and a track card that still holds a due always ask
        // (R4 participant M2, R5 participant M4).
        let file_ask = match delivery {
            PendingDelivery::Dm { file_ask, .. }
            | PendingDelivery::Prompt { file_ask, .. }
            | PendingDelivery::NoMoreExtensions { file_ask, .. }
            | PendingDelivery::ActionPrompt { file_ask, .. }
            | PendingDelivery::ButtonDm { file_ask, .. } => *file_ask,
            PendingDelivery::File { .. } | PendingDelivery::Pack { .. } => true,
            PendingDelivery::TurnCard { assignment_id, .. } => {
                let db = db_guard(self);
                AssignmentRepo::get(db.conn(), assignment_id)
                    .ok()
                    .flatten()
                    .is_some_and(|assignment| {
                        matches!(
                            assignment.status,
                            AssignmentStatus::Claimed | AssignmentStatus::Overdue
                        )
                    })
            }
            // The legacy card carries a due in its text.
            PendingDelivery::TrackCard { content, .. } => content.contains(" is due <t:"),
            _ => false,
        };
        let named = |content: &str| {
            // In a thread, a link alone is not enough: the bot is not
            // mentioned, so it never sees the message.
            let content = if in_thread {
                content.replace(
                    crate::copy::LINK_TIP,
                    "A file too big to attach? Send the link alone in a message that mentions the bot.",
                )
            } else {
                content.to_string()
            };
            // The new-thread notice already carries the mention line, and a
            // caption may have added it already.
            let ask =
                if file_ask && !created && !content.contains("Send the file or the link alone") {
                    format!("\n{file_line}")
                } else {
                    String::new()
                };
            format!(
                "{notice}{}{ask}",
                crate::copy::name_event(&event_name, &content)
            )
        };
        let nonce = Some(delivery_nonce(&row.id));
        let mut buttons = Vec::new();
        let content = match delivery {
            PendingDelivery::Dm { content, .. } => named(content),
            PendingDelivery::Offer {
                event_id,
                assignment_id,
                due_at,
                ..
            } => {
                buttons = offer_buttons(event_id, assignment_id);
                let text = {
                    let db = db_guard(self);
                    offer_text(db.conn(), assignment_id, *due_at)
                };
                named(&text)
            }
            PendingDelivery::File {
                filename,
                sha256,
                caption,
                ..
            }
            | PendingDelivery::Pack {
                filename,
                sha256,
                caption,
                ..
            } => {
                let bytes = self
                    .store
                    .read(sha256)
                    .map_err(|error| DiscordError::Other(error.to_string()))?;
                // The claimed file keeps its sealed token in the thread too.
                let buttons = match delivery {
                    PendingDelivery::File { track_code, .. } => {
                        let db = db_guard(self);
                        crate::restore_recovery::evidence_button(
                            db.conn(),
                            &row.event_id,
                            user_id,
                            crate::restore_recovery::Evidence::Claimed,
                            track_code,
                        )
                    }
                    _ => leave_button(&row.event_id),
                };
                // A file ask in a thread names the mention even on a card
                // edit; the dedupe in `named` keeps it once.
                let caption = if in_thread
                    && !created
                    && !caption.contains("Send the file or the link alone")
                {
                    format!("{caption}\n{file_line}")
                } else {
                    caption.clone()
                };
                discord
                    .send_file_to_channel(
                        &thread,
                        OutboundFile {
                            nonce,
                            buttons,
                            filename: filename.clone(),
                            bytes,
                            caption: named(&caption),
                        },
                    )
                    .await?;
                if created {
                    self.remember_thread(row, user_id, &thread)?;
                }
                return Ok(true);
            }
            PendingDelivery::ClaimReminder {
                event_id,
                assignment_id,
                content,
                ..
            } => {
                // The reminder says "Press Claim or Skip"; those buttons must
                // be in this message, not only in the original offer.
                buttons = offer_buttons(event_id, assignment_id);
                named(content)
            }
            PendingDelivery::Prompt { content, .. }
            | PendingDelivery::NoMoreExtensions { content, .. }
            | PendingDelivery::RevealDm { content, .. }
            | PendingDelivery::RestoreAnswer { content, .. } => named(content),
            PendingDelivery::Left { event_id, .. } => {
                buttons = restore_ask_button(event_id);
                named(crate::restore_recovery::LEFT_TEXT)
            }
            PendingDelivery::Removed { .. } => named(crate::leave::REMOVED_TEXT),
            PendingDelivery::CoHostInvite {
                event_id,
                expires_at,
                ..
            } => {
                buttons = crate::cohost::invite_buttons(event_id);
                named(&crate::cohost::invite_text(*expires_at))
            }
            PendingDelivery::ButtonDm {
                content,
                buttons: stored,
                ..
            }
            | PendingDelivery::TrackCard {
                content,
                buttons: stored,
                ..
            }
            | PendingDelivery::TurnCard {
                content,
                buttons: stored,
                ..
            } => {
                buttons = stored.clone();
                named(content)
            }
            PendingDelivery::ActionPrompt {
                event_id,
                content,
                action,
                ..
            } => {
                buttons = prompt_buttons(event_id, Some(action));
                named(content)
            }
            PendingDelivery::Restore {
                event_id,
                issued_at,
                ..
            } => {
                buttons = restore_buttons(event_id);
                let text = {
                    let db = db_guard(self);
                    restore_text(db.conn(), event_id, *issued_at)
                };
                named(&text)
            }
            // R8 thread: a co-host with closed DMs gets the decision card in
            // the private thread. The buttons work in any channel.
            PendingDelivery::CoHostCard {
                user_id,
                event_id,
                decision_id,
            } => {
                let prepared = {
                    let db = db_guard(self);
                    cohost_card_message(db.conn(), event_id, decision_id, user_id, now)
                }
                .map_err(|error| DiscordError::Other(error.to_string()))?;
                let Some((content, stored)) = prepared else {
                    // The decision closed before its turn. The row clears.
                    return Ok(true);
                };
                buttons = stored;
                named(&content)
            }
            PendingDelivery::Channel { .. }
            | PendingDelivery::ChannelFile { .. }
            | PendingDelivery::ChannelPack { .. }
            | PendingDelivery::StatusPost { .. }
            | PendingDelivery::HostAlert { .. } => {
                return Ok(false);
            }
        };
        let message = discord
            .send_channel_message(
                &thread,
                OutboundMessage {
                    selects: Vec::new(),
                    content,
                    buttons,
                    nonce,
                },
            )
            .await?;
        if created {
            self.remember_thread(row, user_id, &thread)?;
        }
        if let PendingDelivery::TrackCard {
            user_id, event_id, ..
        } = delivery
        {
            let db = db_guard(self);
            // A card in a thread needs the channel to edit it later.
            MetaRepo::set(
                db.conn(),
                &track_card_meta_key(event_id, user_id),
                &format!("{}|{}", thread.0, message.0),
            )
            .map_err(|error| DiscordError::Other(error.to_string()))?;
        }
        if let PendingDelivery::TurnCard {
            user_id,
            event_id,
            assignment_id,
            ..
        } = delivery
        {
            let db = db_guard(self);
            MetaRepo::set(
                db.conn(),
                &track_card_meta_key(event_id, user_id),
                &card_meta_value(assignment_id, &format!("{}|{}", thread.0, message.0)),
            )
            .map_err(|error| DiscordError::Other(error.to_string()))?;
        }
        Ok(true)
    }

    /// Store a private thread that added the person and delivered the first
    /// message. A crash after this point reuses the thread.
    fn remember_thread(
        &self,
        row: &DeliveryRecord,
        user_id: &str,
        thread: &DiscordChannelId,
    ) -> Result<(), DiscordError> {
        let db = db_guard(self);
        FallbackThreadRepo::insert(db.conn(), &row.event_id, user_id, &thread.0, row.created_at)
            .map_err(|error| DiscordError::Other(error.to_string()))?;
        DeliveryRepo::set_fallback_thread(db.conn(), &row.id, &thread.0)
            .map_err(|error| DiscordError::Other(error.to_string()))?;
        Ok(())
    }

    pub async fn drain(
        &self,
        discord: &dyn DiscordPort,
        now: i64,
        limit: usize,
    ) -> Result<DeliveryReport, DeliveryError> {
        let rows = due_rows(db_guard(self).conn(), now, limit)?;
        let mut report = DeliveryReport::default();
        for row in rows {
            // Single-writer fence (writer::still_writer): a takeover stops this send.
            if !db_guard(self).still_writer() {
                break;
            }
            let Some(delivery) = self.decode_row(&row, now, &mut report)? else {
                continue;
            };
            let result = match self
                .send_row(discord, &row, &delivery, now, &mut report)
                .await?
            {
                SendStep::Done => continue,
                SendStep::Send(result) => result,
            };
            self.record_row(discord, &row, &delivery, result, now, &mut report)
                .await?;
        }
        Ok(report)
    }

    /// Decode one row's payload. A corrupt payload fails the row and returns
    /// `None`, so the caller skips it.
    fn decode_row(
        &self,
        row: &DeliveryRecord,
        now: i64,
        report: &mut DeliveryReport,
    ) -> Result<Option<PendingDelivery>, DeliveryError> {
        match PendingDelivery::decode(&row.payload) {
            Ok(delivery) => Ok(Some(delivery)),
            Err(error) => {
                if self.fail(db_guard(self).conn(), row, now, &error.to_string())? {
                    report.failed += 1;
                }
                Ok(None)
            }
        }
    }

    /// Send one delivery. `Done` means that the row is already recorded.
    async fn send_row(
        &self,
        discord: &dyn DiscordPort,
        row: &DeliveryRecord,
        delivery: &PendingDelivery,
        now: i64,
        report: &mut DeliveryReport,
    ) -> Result<SendStep, DeliveryError> {
        match delivery {
            PendingDelivery::HostAlert { key, content } => {
                let card = if key.starts_with(NOTICE_PREFIX) {
                    None
                } else {
                    let db = db_guard(self);
                    host_card_for(db.conn(), &row.event_id, key)?
                };
                let open = if key.starts_with(NOTICE_PREFIX) {
                    Some(())
                } else {
                    let db = db_guard(self);
                    HostDecisionRepo::open_for_key(db.conn(), &row.event_id, key)?.map(|_| ())
                };
                if open.is_none() {
                    let db = db_guard(self);
                    AuditRepo::insert(
                        db.conn(),
                        &row.event_id,
                        now,
                        "worker",
                        "host_alert.stale",
                        None,
                        &format!(
                            "{{\"key\":{}}}",
                            serde_json::to_string(key).unwrap_or_default()
                        ),
                    )?;
                    DeliveryRepo::mark_sent(db.conn(), &row.id, now)?;
                    report.sent += 1;
                    return Ok(SendStep::Done);
                }
                Ok(SendStep::Send(
                    self.send_host_alert(discord, content, card, Some(delivery_nonce(&row.id)))
                        .await
                        .map(|()| None),
                ))
            }
            PendingDelivery::StatusPost {
                event_id,
                channel_id,
                content,
            } => {
                let existing = {
                    let db = db_guard(self);
                    crate::status_post::message_id(db.conn(), event_id)?
                };
                let channel = DiscordChannelId::new(channel_id.clone());
                let sent = send_status_post(
                    discord,
                    &channel,
                    existing.clone().map(MessageId::new),
                    content,
                    &delivery_nonce(&row.id),
                )
                .await;
                Ok(SendStep::Send(match sent {
                    Ok((message_id, recreated)) => {
                        {
                            let db = db_guard(self);
                            if let Err(error) = crate::status_post::record_posted(
                                db.conn(),
                                event_id,
                                &message_id.0,
                                content,
                                recreated,
                                now,
                            ) {
                                eprintln!("status post record failed: {error}");
                            }
                        }
                        if let Err(error) = discord.pin_channel_message(&channel, &message_id).await
                        {
                            let db = db_guard(self);
                            let content =
                                crate::status_post::issue_notice("pin", &error.to_string());
                            if let Err(record) = crate::status_post::record_issue(
                                db.conn(),
                                event_id,
                                "pin",
                                "Status post pin failed",
                                &content,
                                now,
                            ) {
                                eprintln!("status post pin record failed: {record}");
                            }
                        }
                        Ok(Some(message_id))
                    }
                    Err(error) => Err(error),
                }))
            }
            PendingDelivery::CoHostCard {
                user_id,
                event_id,
                decision_id,
            } => {
                let prepared = {
                    let db = db_guard(self);
                    cohost_card_message(db.conn(), event_id, decision_id, user_id, now)
                };
                Ok(SendStep::Send(match prepared {
                    Ok(Some((content, buttons))) => discord
                        .send_dm(
                            &DiscordUserId::new(user_id.clone()),
                            OutboundMessage {
                                selects: Vec::new(),
                                nonce: Some(delivery_nonce(&row.id)),
                                content,
                                buttons,
                            },
                        )
                        .await
                        .map(Some),
                    Ok(None) => Ok(None),
                    Err(error) => Err(DiscordError::Other(error.to_string())),
                }))
            }
            _ => {
                let stopped = {
                    let db = db_guard(self);
                    if blocked_for_leaver(db.conn(), &row.event_id, delivery)? {
                        cancel_for_leaver(db.conn(), row, now)?;
                        report.cancelled += 1;
                        true
                    } else if reminder_for_closed_offer(db.conn(), delivery)? {
                        DeliveryRepo::cancel(
                            db.conn(),
                            &row.id,
                            now,
                            "the turn is no longer open",
                        )?;
                        report.cancelled += 1;
                        true
                    } else if title_ask_after_reveal(db.conn(), &row.event_id, delivery)? {
                        DeliveryRepo::cancel(db.conn(), &row.id, now, "the event revealed")?;
                        report.cancelled += 1;
                        true
                    } else {
                        false
                    }
                };
                if stopped {
                    return Ok(SendStep::Done);
                }
                if let PendingDelivery::TurnCard {
                    user_id,
                    event_id,
                    assignment_id,
                    ..
                } = delivery
                {
                    let previous = {
                        let db = db_guard(self);
                        previous_card(db.conn(), event_id, user_id, assignment_id)?
                    };
                    retire_card(discord, user_id, previous).await;
                }
                let (name, secret, offer) = {
                    let db = db_guard(self);
                    (
                        event_name(db.conn(), &row.event_id),
                        EventRepo::secret_hex(db.conn(), &row.event_id)?,
                        offer_of(db.conn(), delivery),
                    )
                };
                let delivery = {
                    let db = db_guard(self);
                    with_current_deadline(db.conn(), delivery, now)
                };
                let Some(delivery) = delivery else {
                    let db = db_guard(self);
                    DeliveryRepo::cancel(db.conn(), &row.id, now, "the turn is no longer open")?;
                    report.cancelled += 1;
                    return Ok(SendStep::Done);
                };
                Ok(SendStep::Send(
                    deliver(
                        &self.store,
                        discord,
                        &row.event_id,
                        &name,
                        secret.as_deref(),
                        offer.as_deref(),
                        &delivery,
                        &delivery_nonce(&row.id),
                    )
                    .await,
                ))
            }
        }
    }

    /// Record the outcome of one send: sent, failed, or retried.
    async fn record_row(
        &self,
        discord: &dyn DiscordPort,
        row: &DeliveryRecord,
        delivery: &PendingDelivery,
        result: Result<Option<MessageId>, DiscordError>,
        now: i64,
        report: &mut DeliveryReport,
    ) -> Result<(), DeliveryError> {
        match result {
            Ok(message_id) => {
                let db = db_guard(self);
                if let PendingDelivery::HostAlert { content, .. } = delivery
                    && self.alert_channel.is_none()
                {
                    // No alert channel: the alert still lands in the app,
                    // on mission control and in the audit log (MSW-270).
                    AuditRepo::insert(
                        db.conn(),
                        &row.event_id,
                        now,
                        "worker",
                        "Host alert without a channel",
                        Some(content),
                        "{\"reason\":\"no host alert channel\"}",
                    )?;
                }
                // Record the card's message id before the row is marked
                // sent. A crash between the two retries the row, and a
                // later refresh edits the recorded message.
                if let (
                    PendingDelivery::TrackCard {
                        user_id, event_id, ..
                    },
                    Some(message_id),
                ) = (delivery, &message_id)
                {
                    MetaRepo::set(
                        db.conn(),
                        &track_card_meta_key(event_id, user_id),
                        &message_id.0,
                    )?;
                }
                if let (
                    PendingDelivery::TurnCard {
                        user_id,
                        event_id,
                        assignment_id,
                        ..
                    },
                    Some(message_id),
                ) = (delivery, &message_id)
                {
                    MetaRepo::set(
                        db.conn(),
                        &track_card_meta_key(event_id, user_id),
                        &card_meta_value(assignment_id, &message_id.0),
                    )?;
                }
                if let Some(user_id) = user_of(delivery)
                    && let Some(message_id) = message_id
                {
                    // D-127: an outbound message never seeds the inbound
                    // cursor past an unread DM. The row is created with no
                    // seen id, so the startup and reconnect backfill read the
                    // whole DM history and find a seed that arrived while the
                    // app was off. Only an inbound read moves the seen mark.
                    DmCursorRepo::set_sent(db.conn(), user_id, "dm", &message_id.0, false, now)?;
                }
                DeliveryRepo::mark_sent(db.conn(), &row.id, now)?;
                report.sent += 1;
            }
            Err(error) if matches!(delivery, PendingDelivery::StatusPost { .. }) => {
                let db = db_guard(self);
                if row.attempts + 1 >= STATUS_POST_ATTEMPTS {
                    if let PendingDelivery::StatusPost { event_id, .. } = delivery {
                        let content =
                            crate::status_post::issue_notice("failed", &error.to_string());
                        if let Err(record) = crate::status_post::record_issue(
                            db.conn(),
                            event_id,
                            "failed",
                            "Status post failed",
                            &content,
                            now,
                        ) {
                            eprintln!("status post failure record failed: {record}");
                        }
                    }
                    DeliveryRepo::mark_failed(db.conn(), &row.id, now, &error.to_string())?;
                    report.failed += 1;
                } else {
                    DeliveryRepo::mark_retry(
                        db.conn(),
                        &row.id,
                        now,
                        &error.to_string(),
                        now + BACKOFF_BASE_SECS,
                    )?;
                    report.retried += 1;
                }
            }
            Err(error) if permanent(&error) => {
                let fallback = self.fallback(discord, row, delivery, &error, now).await;
                let db = db_guard(self);
                match fallback {
                    Ok(true) => {
                        let transaction =
                            Transaction::new_unchecked(db.conn(), TransactionBehavior::Immediate)
                                .map_err(DbError::from)?;
                        DeliveryRepo::mark_sent(&transaction, &row.id, now)?;
                        AuditRepo::insert(
                            &transaction,
                            &row.event_id,
                            now,
                            "worker",
                            "delivery.fallback",
                            None,
                            &format!("{{\"kind\":\"{}\"}}", row.kind),
                        )?;
                        transaction.commit().map_err(DbError::from)?;
                        report.sent += 1;
                    }
                    Ok(false) => {
                        let message =
                            format!("{error} The private-thread fallback is not available.");
                        if self.fail(db.conn(), row, now, &message)? {
                            report.failed += 1;
                        }
                    }
                    Err(fallback_error) => {
                        let message = format!(
                            "{error} The private-thread fallback failed: {fallback_error}."
                        );
                        if permanent(&fallback_error) {
                            if self.fail(db.conn(), row, now, &message)? {
                                report.failed += 1;
                            }
                        } else {
                            self.retry_or_fail(db.conn(), row, now, &message, report)?;
                        }
                    }
                }
            }
            Err(error) => {
                let db = db_guard(self);
                self.retry_or_fail(db.conn(), row, now, &error.to_string(), report)?;
            }
        }
        Ok(())
    }

    /// A transient error waits with backoff. After the retry window the row
    /// fails and queues a host alert.
    fn retry_or_fail(
        &self,
        conn: &Connection,
        row: &DeliveryRecord,
        now: i64,
        error: &str,
        report: &mut DeliveryReport,
    ) -> Result<(), DeliveryError> {
        if retries_spent(row, now) {
            if self.fail(conn, row, now, error)? {
                report.failed += 1;
            }
        } else {
            DeliveryRepo::mark_retry(conn, &row.id, now, error, next_attempt_at(row, now))?;
            report.retried += 1;
        }
        Ok(())
    }

    /// Mark the row failed. In the same transaction, queue a durable host
    /// alert, unless the row is itself a host alert.
    fn fail(
        &self,
        conn: &Connection,
        row: &DeliveryRecord,
        now: i64,
        error: &str,
    ) -> Result<bool, DeliveryError> {
        let transaction = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
            .map_err(DbError::from)?;
        if !DeliveryRepo::mark_failed(&transaction, &row.id, now, error)? {
            return Ok(false);
        }
        AuditRepo::insert(
            &transaction,
            &row.event_id,
            now,
            "worker",
            "delivery.failed",
            None,
            &format!(
                "{{\"kind\":\"{}\",\"error\":{}}}",
                row.kind,
                serde_json::to_string(error).unwrap_or_else(|_| "\"unknown\"".to_string())
            ),
        )?;
        if row.kind != "host_alert" {
            enqueue_pending(
                &transaction,
                &row.event_id,
                &PendingDelivery::HostAlert {
                    key: format!("{NOTICE_PREFIX}delivery.failed:{}", row.id),
                    content: format!("A delivery needs host attention: {}. {}", row.kind, error),
                },
                now,
            )?;
        }
        transaction.commit().map_err(DbError::from)?;
        Ok(true)
    }

    pub async fn notify_host(&self, discord: &dyn DiscordPort, content: &str) {
        let _ = self.send_host_alert(discord, content, None, None).await;
    }

    /// Send one line, or one decision card, to the private host alert thread.
    async fn send_host_alert(
        &self,
        discord: &dyn DiscordPort,
        content: &str,
        card: Option<HostCard>,
        nonce: Option<String>,
    ) -> Result<(), DiscordError> {
        let Some(channel) = &self.alert_channel else {
            return Ok(());
        };
        let meta_key = format!("host_alert_thread:{channel}");
        let existing = {
            let db = db_guard(self);
            MetaRepo::get(db.conn(), &meta_key)
                .map_err(|error| DiscordError::Other(error.to_string()))?
        };
        let mut reused = false;
        let thread = match existing {
            Some(thread) if !thread.is_empty() => {
                reused = true;
                DiscordChannelId::new(thread)
            }
            _ => {
                let thread = discord
                    .create_private_thread(
                        &DiscordChannelId::new(channel.clone()),
                        "Monsquaz Swap host alert",
                    )
                    .await?;
                if let Some(host) = &self.host_user {
                    // The creator is a member, but the host is not unless the
                    // app adds them. A host without MANAGE_THREADS otherwise
                    // cannot open the thread where the cards arrive.
                    discord
                        .add_thread_member(&thread, &DiscordUserId::new(host.clone()))
                        .await?;
                }
                let db = db_guard(self);
                MetaRepo::set(db.conn(), &meta_key, &thread.0)
                    .map_err(|error| DiscordError::Other(error.to_string()))?;
                thread
            }
        };
        let (content, buttons) = match card {
            Some(card) => (card.content, card.buttons),
            None => (content.to_string(), Vec::new()),
        };
        let result = discord
            .send_channel_message(
                &thread,
                OutboundMessage {
                    selects: Vec::new(),
                    nonce,
                    buttons,
                    content,
                },
            )
            .await;
        if result.is_err() && reused {
            let db = db_guard(self);
            MetaRepo::set(db.conn(), &meta_key, "")
                .map_err(|error| DiscordError::Other(error.to_string()))?;
        }
        result?;
        Ok(())
    }
}

/// Deliver pending rows once. A permanent failure is marked failed; a
/// transient failure stays pending for the next pass.
pub async fn dispatch_pending(
    db: &Db,
    store: &BlobStore,
    discord: &dyn DiscordPort,
    now: i64,
    limit: usize,
) -> Result<DeliveryReport, DeliveryError> {
    let rows = due_rows(db.conn(), now, limit)?;
    let mut report = DeliveryReport::default();
    for row in rows {
        let delivery = match PendingDelivery::decode(&row.payload) {
            Ok(delivery) => delivery,
            Err(error) => {
                DeliveryRepo::mark_failed(db.conn(), &row.id, now, &error.to_string())?;
                report.failed += 1;
                continue;
            }
        };
        if blocked_for_leaver(db.conn(), &row.event_id, &delivery)? {
            cancel_for_leaver(db.conn(), &row, now)?;
            report.cancelled += 1;
            continue;
        }
        if reminder_for_closed_offer(db.conn(), &delivery)? {
            DeliveryRepo::cancel(db.conn(), &row.id, now, "the offer is no longer open")?;
            report.cancelled += 1;
            continue;
        }
        let nonce = delivery_nonce(&row.id);
        if let PendingDelivery::StatusPost {
            event_id,
            channel_id,
            content,
        } = &delivery
        {
            let existing = crate::status_post::message_id(db.conn(), event_id)?;
            let channel = DiscordChannelId::new(channel_id.clone());
            let result = send_status_post(
                discord,
                &channel,
                existing.clone().map(MessageId::new),
                content,
                &nonce,
            )
            .await;
            match result {
                Ok((message_id, recreated)) => {
                    crate::status_post::record_posted(
                        db.conn(),
                        event_id,
                        &message_id.0,
                        content,
                        recreated,
                        now,
                    )
                    .map_err(|error| DeliveryError::StatusPost(error.to_string()))?;
                    if let Err(error) = discord.pin_channel_message(&channel, &message_id).await {
                        let notice = crate::status_post::issue_notice("pin", &error.to_string());
                        if let Err(record) = crate::status_post::record_issue(
                            db.conn(),
                            event_id,
                            "pin",
                            "Status post pin failed",
                            &notice,
                            now,
                        ) {
                            eprintln!("status post pin record failed: {record}");
                        }
                    }
                    DeliveryRepo::mark_sent(db.conn(), &row.id, now)?;
                    report.sent += 1;
                }
                Err(error) if row.attempts + 1 >= STATUS_POST_ATTEMPTS => {
                    let notice = crate::status_post::issue_notice("failed", &error.to_string());
                    if let Err(record) = crate::status_post::record_issue(
                        db.conn(),
                        event_id,
                        "failed",
                        "Status post failed",
                        &notice,
                        now,
                    ) {
                        eprintln!("status post failure record failed: {record}");
                    }
                    DeliveryRepo::mark_failed(db.conn(), &row.id, now, &error.to_string())?;
                    report.failed += 1;
                }
                Err(error) => {
                    DeliveryRepo::mark_retry(
                        db.conn(),
                        &row.id,
                        now,
                        &error.to_string(),
                        now + BACKOFF_BASE_SECS,
                    )?;
                    report.retried += 1;
                }
            }
            continue;
        }
        if let PendingDelivery::CoHostCard {
            user_id,
            event_id,
            decision_id,
        } = &delivery
        {
            let prepared = cohost_card_message(db.conn(), event_id, decision_id, user_id, now)?;
            let result = match prepared {
                Some((content, buttons)) => discord
                    .send_dm(
                        &DiscordUserId::new(user_id.clone()),
                        OutboundMessage {
                            selects: Vec::new(),
                            nonce: Some(nonce.clone()),
                            content,
                            buttons,
                        },
                    )
                    .await
                    .map(Some),
                None => Ok(None),
            };
            match result {
                Ok(_) => {
                    DeliveryRepo::mark_sent(db.conn(), &row.id, now)?;
                    report.sent += 1;
                }
                Err(error) if permanent(&error) => {
                    DeliveryRepo::mark_failed(db.conn(), &row.id, now, &error.to_string())?;
                    report.failed += 1;
                }
                Err(error) if retries_spent(&row, now) => {
                    DeliveryRepo::mark_failed(db.conn(), &row.id, now, &error.to_string())?;
                    report.failed += 1;
                }
                Err(error) => {
                    let next = next_attempt_at(&row, now);
                    DeliveryRepo::mark_retry(db.conn(), &row.id, now, &error.to_string(), next)?;
                    report.retried += 1;
                }
            }
            continue;
        }
        if let PendingDelivery::TurnCard {
            user_id,
            event_id,
            assignment_id,
            ..
        } = &delivery
        {
            let previous = previous_card(db.conn(), event_id, user_id, assignment_id)?;
            retire_card(discord, user_id, previous).await;
        }
        let event_name = event_name(db.conn(), &row.event_id);
        let secret = EventRepo::secret_hex(db.conn(), &row.event_id)?;
        let offer = offer_of(db.conn(), &delivery);
        match deliver(
            store,
            discord,
            &row.event_id,
            &event_name,
            secret.as_deref(),
            offer.as_deref(),
            &delivery,
            &nonce,
        )
        .await
        {
            Ok(_) => {
                DeliveryRepo::mark_sent(db.conn(), &row.id, now)?;
                report.sent += 1;
            }
            Err(error) if permanent(&error) => {
                DeliveryRepo::mark_failed(db.conn(), &row.id, now, &error.to_string())?;
                report.failed += 1;
            }
            Err(error) if retries_spent(&row, now) => {
                DeliveryRepo::mark_failed(db.conn(), &row.id, now, &error.to_string())?;
                report.failed += 1;
            }
            Err(error) => {
                let next = next_attempt_at(&row, now);
                DeliveryRepo::mark_retry(db.conn(), &row.id, now, &error.to_string(), next)?;
                report.retried += 1;
            }
        }
    }
    Ok(report)
}

/// Edit the stored status message, or create it once when there is none or
/// when Discord says that it is gone. Returns the message id and whether the
/// bot recreated the message.
async fn send_status_post(
    discord: &dyn DiscordPort,
    channel_id: &DiscordChannelId,
    message_id: Option<MessageId>,
    content: &str,
    nonce: &str,
) -> Result<(MessageId, bool), DiscordError> {
    let mut recreated = false;
    if let Some(message_id) = message_id {
        match discord
            .edit_channel_message(channel_id, &message_id, OutboundMessage::text(content))
            .await
        {
            Ok(()) => return Ok((message_id, false)),
            Err(DiscordError::UnknownMessage) => recreated = true,
            Err(error) => return Err(error),
        }
    }
    let message_id = discord
        .send_channel_message(
            channel_id,
            OutboundMessage {
                selects: Vec::new(),
                nonce: Some(nonce.to_string()),
                buttons: Vec::new(),
                content: content.to_string(),
            },
        )
        .await?;
    Ok((message_id, recreated))
}

/// The text and buttons of one co-host card, read now. `None` when the card
/// is gone or closed, so the worker sends nothing and the row still clears.
fn cohost_card_message(
    conn: &Connection,
    event_id: &str,
    decision_id: &str,
    user_id: &str,
    now: i64,
) -> Result<Option<(String, Vec<Button>)>, DeliveryError> {
    let Some(card) = swap_db::CoHostCardRepo::get(conn, event_id, decision_id, user_id)? else {
        return Ok(None);
    };
    if card.status != "open" {
        return Ok(None);
    }
    let decision: crate::cohost_card::CardDecision = serde_json::from_str(&card.payload_json)
        .map_err(|error| DeliveryError::Codec(error.to_string()))?;
    if !decision.is_open(conn, event_id)? {
        // The decision closed before its turn in the outbox. Close the card
        // record too, so the summary never lists it.
        swap_db::CoHostCardRepo::set_status(conn, event_id, decision_id, user_id, "closed", now)?;
        return Ok(None);
    }
    Ok(Some((
        decision.text(),
        crate::cohost_card::buttons(event_id, &card.card_id, &decision),
    )))
}

#[allow(clippy::too_many_arguments)]
async fn deliver(
    store: &BlobStore,
    discord: &dyn DiscordPort,
    event_id: &str,
    event_name: &str,
    secret: Option<&str>,
    offer: Option<&str>,
    delivery: &PendingDelivery,
    nonce: &str,
) -> Result<Option<MessageId>, DiscordError> {
    let nonce = Some(nonce.to_string());
    let named = |content: &str| crate::copy::name_event(event_name, content);
    match delivery {
        PendingDelivery::Dm {
            user_id, content, ..
        }
        | PendingDelivery::RevealDm {
            user_id, content, ..
        } => discord
            .send_dm(
                &DiscordUserId::new(user_id.clone()),
                OutboundMessage {
                    selects: Vec::new(),
                    nonce: nonce.clone(),
                    buttons: Vec::new(),
                    content: named(content),
                },
            )
            .await
            .map(Some),
        PendingDelivery::Offer {
            user_id,
            assignment_id,
            due_at,
            ..
        } => {
            let content = named(offer.unwrap_or(&offer_content(*due_at)));
            discord
                .send_dm(
                    &DiscordUserId::new(user_id.clone()),
                    OutboundMessage {
                        selects: Vec::new(),
                        nonce: nonce.clone(),
                        content,
                        buttons: offer_buttons(event_id, assignment_id),
                    },
                )
                .await
                .map(Some)
        }
        PendingDelivery::File {
            user_id,
            track_code,
            filename,
            sha256,
            caption,
        } => {
            let bytes = store
                .read(sha256)
                .map_err(|error| DiscordError::Other(error.to_string()))?;
            discord
                .send_file(
                    &DiscordUserId::new(user_id.clone()),
                    OutboundFile {
                        nonce: nonce.clone(),
                        buttons: crate::restore_recovery::evidence_button_with(
                            event_id,
                            secret,
                            user_id,
                            crate::restore_recovery::Evidence::Claimed,
                            track_code,
                        ),
                        filename: filename.clone(),
                        bytes,
                        caption: named(caption),
                    },
                )
                .await
                .map(Some)
        }
        PendingDelivery::Pack {
            user_id,
            filename,
            sha256,
            caption,
        } => {
            let bytes = store
                .read(sha256)
                .map_err(|error| DiscordError::Other(error.to_string()))?;
            discord
                .send_file(
                    &DiscordUserId::new(user_id.clone()),
                    OutboundFile {
                        nonce: nonce.clone(),
                        buttons: leave_button(event_id),
                        filename: filename.clone(),
                        bytes,
                        caption: named(caption),
                    },
                )
                .await
                .map(Some)
        }
        PendingDelivery::Channel {
            channel_id,
            content,
        } => discord
            .send_channel_message(
                &DiscordChannelId::new(channel_id.clone()),
                OutboundMessage {
                    selects: Vec::new(),
                    nonce: nonce.clone(),
                    buttons: Vec::new(),
                    content: content.clone(),
                },
            )
            .await
            .map(Some),
        PendingDelivery::ChannelFile {
            channel_id,
            filename,
            bytes,
            content,
        } => discord
            .send_file_to_channel(
                &DiscordChannelId::new(channel_id.clone()),
                OutboundFile {
                    nonce: nonce.clone(),
                    buttons: Vec::new(),
                    filename: filename.clone(),
                    bytes: bytes.clone(),
                    caption: content.clone(),
                },
            )
            .await
            .map(Some),
        PendingDelivery::ChannelPack {
            channel_id,
            filename,
            sha256,
            content,
        } => {
            let bytes = store
                .read(sha256)
                .map_err(|error| DiscordError::Other(error.to_string()))?;
            discord
                .send_file_to_channel(
                    &DiscordChannelId::new(channel_id.clone()),
                    OutboundFile {
                        nonce: nonce.clone(),
                        buttons: Vec::new(),
                        filename: filename.clone(),
                        bytes,
                        caption: content.clone(),
                    },
                )
                .await
                .map(Some)
        }
        PendingDelivery::Prompt {
            user_id,
            event_id,
            content,
            ..
        } => discord
            .send_dm(
                &DiscordUserId::new(user_id.clone()),
                OutboundMessage {
                    selects: Vec::new(),
                    nonce: nonce.clone(),
                    content: named(content),
                    buttons: leave_button(event_id),
                },
            )
            .await
            .map(Some),
        PendingDelivery::NoMoreExtensions {
            user_id,
            event_id,
            content,
            ..
        } => discord
            .send_dm(
                &DiscordUserId::new(user_id.clone()),
                OutboundMessage {
                    selects: Vec::new(),
                    nonce: nonce.clone(),
                    content: named(content),
                    buttons: leave_button(event_id),
                },
            )
            .await
            .map(Some),
        PendingDelivery::ClaimReminder {
            user_id,
            event_id,
            assignment_id,
            content,
            ..
        } => discord
            .send_dm(
                &DiscordUserId::new(user_id.clone()),
                OutboundMessage {
                    selects: Vec::new(),
                    nonce: nonce.clone(),
                    content: named(content),
                    buttons: offer_buttons(event_id, assignment_id),
                },
            )
            .await
            .map(Some),
        PendingDelivery::ActionPrompt {
            user_id,
            event_id,
            content,
            action,
            ..
        } => discord
            .send_dm(
                &DiscordUserId::new(user_id.clone()),
                OutboundMessage {
                    selects: Vec::new(),
                    nonce: nonce.clone(),
                    content: named(content),
                    buttons: prompt_buttons(event_id, Some(action)),
                },
            )
            .await
            .map(Some),
        PendingDelivery::Left { user_id, event_id } => discord
            .send_dm(
                &DiscordUserId::new(user_id.clone()),
                OutboundMessage {
                    selects: Vec::new(),
                    nonce: nonce.clone(),
                    content: named(crate::restore_recovery::LEFT_TEXT),
                    buttons: restore_ask_button(event_id),
                },
            )
            .await
            .map(Some),
        PendingDelivery::Removed { user_id, .. } => discord
            .send_dm(
                &DiscordUserId::new(user_id.clone()),
                OutboundMessage {
                    selects: Vec::new(),
                    nonce: nonce.clone(),
                    content: named(crate::leave::REMOVED_TEXT),
                    buttons: Vec::new(),
                },
            )
            .await
            .map(Some),
        PendingDelivery::CoHostInvite {
            user_id,
            event_id,
            expires_at,
        } => discord
            .send_dm(
                &DiscordUserId::new(user_id.clone()),
                OutboundMessage {
                    selects: Vec::new(),
                    nonce: nonce.clone(),
                    content: crate::cohost::invite_text(*expires_at),
                    buttons: crate::cohost::invite_buttons(event_id),
                },
            )
            .await
            .map(Some),
        PendingDelivery::ButtonDm {
            user_id,
            content,
            buttons,
            ..
        }
        | PendingDelivery::TrackCard {
            user_id,
            content,
            buttons,
            ..
        }
        | PendingDelivery::TurnCard {
            user_id,
            content,
            buttons,
            ..
        } => discord
            .send_dm(
                &DiscordUserId::new(user_id.clone()),
                OutboundMessage {
                    selects: Vec::new(),
                    nonce: nonce.clone(),
                    content: named(content),
                    buttons: buttons.clone(),
                },
            )
            .await
            .map(Some),
        PendingDelivery::Restore {
            user_id, event_id, ..
        } => discord
            .send_dm(
                &DiscordUserId::new(user_id.clone()),
                OutboundMessage {
                    selects: Vec::new(),
                    nonce: nonce.clone(),
                    content: named(offer.unwrap_or(RESTORE_TEXT)),
                    buttons: restore_buttons(event_id),
                },
            )
            .await
            .map(Some),
        PendingDelivery::RestoreAnswer {
            user_id, content, ..
        } => discord
            .send_dm(
                &DiscordUserId::new(user_id.clone()),
                OutboundMessage {
                    selects: Vec::new(),
                    nonce: nonce.clone(),
                    content: named(content),
                    buttons: Vec::new(),
                },
            )
            .await
            .map(Some),
        PendingDelivery::HostAlert { .. } => Err(DiscordError::Other(
            "host alerts must use the delivery worker".to_string(),
        )),
        PendingDelivery::CoHostCard { .. } => Err(DiscordError::Other(
            "co-host cards must use the delivery worker".to_string(),
        )),
        PendingDelivery::StatusPost { .. } => Err(DiscordError::Other(
            "the status post must use the delivery worker".to_string(),
        )),
    }
}

/// The offer text of an offer row, read at send time.
fn offer_of(conn: &Connection, delivery: &PendingDelivery) -> Option<String> {
    match delivery {
        PendingDelivery::Offer {
            assignment_id,
            due_at,
            ..
        } => Some(offer_text(conn, assignment_id, *due_at)),
        PendingDelivery::Restore {
            event_id,
            issued_at,
            ..
        } => Some(restore_text(conn, event_id, *issued_at)),
        _ => None,
    }
}

/// The card of an older turn that a new card replaces, with its closed text.
/// `None` when the stored card is this turn's or there is none.
fn previous_card(
    conn: &Connection,
    event_id: &str,
    user_id: &str,
    assignment_id: &str,
) -> Result<Option<(String, String)>, DeliveryError> {
    let Some(stored) = MetaRepo::get(conn, &track_card_meta_key(event_id, user_id))? else {
        return Ok(None);
    };
    let (previous, reference) = card_meta(&stored);
    if previous == Some(assignment_id) || reference.is_empty() {
        // A closed card for the turn that already owns the stored card edits
        // that card in place. A restore or a skip must not leave the old due
        // and its buttons live (R7 participant S11).
        return match (previous, reference.is_empty()) {
            (Some(previous), false) => {
                let Some(older) = AssignmentRepo::get(conn, previous)? else {
                    return Ok(None);
                };
                if matches!(
                    older.status,
                    AssignmentStatus::SkippedAfterClaim
                        | AssignmentStatus::Revoked
                        | AssignmentStatus::Superseded
                ) {
                    Ok(Some((
                        reference.to_string(),
                        crate::copy::name_event(
                            &event_name(conn, event_id),
                            &closed_card_text(conn, &older),
                        ),
                    )))
                } else {
                    Ok(None)
                }
            }
            _ => Ok(None),
        };
    }
    let older = match previous {
        Some(previous) => AssignmentRepo::get(conn, previous)?,
        None => None,
    };
    let content = match older {
        Some(older) => closed_card_text(conn, &older),
        None => "This track is done.".to_string(),
    };
    Ok(Some((
        reference.to_string(),
        crate::copy::name_event(&event_name(conn, event_id), &content),
    )))
}

/// Edit the older card once to its closed text, with no buttons. A failed
/// edit changes nothing: the new card still goes out.
async fn retire_card(discord: &dyn DiscordPort, user_id: &str, previous: Option<(String, String)>) {
    let Some((reference, content)) = previous else {
        return;
    };
    let message = OutboundMessage::text(content);
    let result = match reference.split_once('|') {
        Some((thread, message_id)) => {
            discord
                .edit_channel_message(
                    &DiscordChannelId::new(thread.to_string()),
                    &MessageId::new(message_id.to_string()),
                    message,
                )
                .await
        }
        None => {
            discord
                .edit_dm(
                    &DiscordUserId::new(user_id.to_string()),
                    &MessageId::new(reference.clone()),
                    message,
                )
                .await
        }
    };
    if let Err(error) = result {
        eprintln!("older track card edit failed: {error}");
    }
}

/// The event name for the first line of every participant message.
pub(crate) fn event_name(conn: &Connection, event_id: &str) -> String {
    EventRepo::get(conn, event_id)
        .ok()
        .flatten()
        .map(|event| event.name)
        .unwrap_or_default()
}

/// The rows the worker may send now (D-090). While a restore check waits,
/// none. After "Send to the others", every row except those to an unread
/// person: those rows wait, untouched.
fn due_rows(
    conn: &Connection,
    now: i64,
    limit: usize,
) -> Result<Vec<DeliveryRecord>, DeliveryError> {
    let Some(pending) = swap_db::restore_recovery::pending(conn)? else {
        return without_paused(conn, DeliveryRepo::due(conn, now, usize::MAX >> 1)?, limit);
    };
    if !pending.send_to_others {
        return Ok(Vec::new());
    }
    // Held rows stay due; read past them, so they cannot block the others.
    let rows = DeliveryRepo::due(conn, now, usize::MAX >> 1)?
        .into_iter()
        .filter(|row| {
            row.recipient_id
                .as_deref()
                .is_none_or(|user| !pending.holds(user))
        })
        .collect();
    without_paused(conn, rows, limit)
}

/// D-127: a pause freezes fill-in offers, queued offers, and reminders. The
/// rows stay pending and due; the first drain after the resume sends them.
fn without_paused(
    conn: &Connection,
    rows: Vec<DeliveryRecord>,
    limit: usize,
) -> Result<Vec<DeliveryRecord>, DeliveryError> {
    if limit == 0 {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for row in rows {
        if pause_holds(conn, &row)? {
            continue;
        }
        out.push(row);
        if out.len() >= limit {
            break;
        }
    }
    Ok(out)
}

/// True when a pause holds this row until the event resumes.
fn pause_holds(conn: &Connection, row: &DeliveryRecord) -> Result<bool, DeliveryError> {
    if row.kind == "prompt"
        && matches!(
            PendingDelivery::decode(&row.payload),
            Ok(PendingDelivery::ActionPrompt {
                action: PromptAction::Title { .. },
                ..
            })
        )
    {
        // A title ask is advisory and can be answered during the pause
        // (D-126). An offer, a reminder, and any other prompt wait.
        return Ok(false);
    }
    if !matches!(row.kind.as_str(), "offer" | "claim_reminder" | "prompt") {
        return Ok(false);
    }
    Ok(EventRepo::get(conn, &row.event_id)?.is_some_and(|event| event.state == EventState::Paused))
}

/// Cancel one row that a leave raced with. The audit keeps the reason.
fn cancel_for_leaver(
    conn: &Connection,
    row: &DeliveryRecord,
    now: i64,
) -> Result<(), DeliveryError> {
    let transaction =
        Transaction::new_unchecked(conn, TransactionBehavior::Immediate).map_err(DbError::from)?;
    if DeliveryRepo::cancel(&transaction, &row.id, now, "the recipient left the event")? {
        AuditRepo::insert(
            &transaction,
            &row.event_id,
            now,
            "worker",
            "Delivery cancelled",
            None,
            &serde_json::json!({ "kind": row.kind, "reason": "the recipient left the event" })
                .to_string(),
        )?;
    }
    transaction.commit().map_err(DbError::from)?;
    Ok(())
}

fn db_guard(worker: &DeliveryWorker) -> std::sync::MutexGuard<'_, Db> {
    worker
        .db
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn user_of(delivery: &PendingDelivery) -> Option<&str> {
    match delivery {
        PendingDelivery::Dm { user_id, .. }
        | PendingDelivery::Offer { user_id, .. }
        | PendingDelivery::File { user_id, .. }
        | PendingDelivery::Pack { user_id, .. }
        | PendingDelivery::Prompt { user_id, .. }
        | PendingDelivery::NoMoreExtensions { user_id, .. }
        | PendingDelivery::ActionPrompt { user_id, .. }
        | PendingDelivery::ButtonDm { user_id, .. }
        | PendingDelivery::ClaimReminder { user_id, .. }
        | PendingDelivery::Restore { user_id, .. }
        | PendingDelivery::RevealDm { user_id, .. }
        | PendingDelivery::TrackCard { user_id, .. }
        | PendingDelivery::TurnCard { user_id, .. }
        | PendingDelivery::Left { user_id, .. }
        | PendingDelivery::Removed { user_id, .. }
        | PendingDelivery::CoHostInvite { user_id, .. }
        | PendingDelivery::CoHostCard { user_id, .. }
        | PendingDelivery::RestoreAnswer { user_id, .. } => Some(user_id),
        PendingDelivery::Channel { .. }
        | PendingDelivery::ChannelFile { .. }
        | PendingDelivery::ChannelPack { .. }
        | PendingDelivery::StatusPost { .. }
        | PendingDelivery::HostAlert { .. } => None,
    }
}

/// True when a transient failure now ends the retries. `row.attempts`
/// excludes the attempt that failed now.
fn retries_spent(row: &DeliveryRecord, now: i64) -> bool {
    now - row.retry_since.unwrap_or(now) >= RETRY_WINDOW_SECS
        && row.attempts + 1 >= MIN_FAILED_ATTEMPTS
}

/// Capped exponential backoff. The jitter (0 to 20 percent) comes from the row
/// id, so rows spread out and a test can predict it.
fn next_attempt_at(row: &DeliveryRecord, now: i64) -> i64 {
    let delay = (BACKOFF_BASE_SECS << row.attempts.clamp(0, 10)).min(BACKOFF_CAP_SECS);
    let seed = sha256_hex(format!("{}:{}", row.id, row.attempts).as_bytes());
    let jitter = i64::from_str_radix(&seed[..8], 16).unwrap_or(0) % (delay / 5 + 1);
    now + delay + jitter
}

/// The Discord nonce of a row: at most 25 characters and the same on every
/// retry. Discord drops a repeat for a few minutes only; a restart after a
/// longer gap can still send a second copy.
fn delivery_nonce(row_id: &str) -> String {
    sha256_hex(row_id.as_bytes())[..25].to_string()
}

/// True for a claim reminder whose offer is no longer open (MSW-086).
/// True when a held reminder no longer has a turn that can take it. A claim
/// reminder needs an open offer; an edit reminder needs a claimed or overdue
/// turn (R11). A reminder for a submitted or gone turn is cancelled, never
/// sent with its frozen text or token.
fn reminder_for_closed_offer(
    conn: &Connection,
    delivery: &PendingDelivery,
) -> Result<bool, DeliveryError> {
    match delivery {
        PendingDelivery::ClaimReminder { assignment_id, .. } => {
            Ok(!AssignmentRepo::get(conn, assignment_id)?
                .is_some_and(|assignment| assignment.status == AssignmentStatus::Offered))
        }
        PendingDelivery::ActionPrompt {
            action: PromptAction::Extend { assignment_id, .. },
            ..
        } => Ok(
            !AssignmentRepo::get(conn, assignment_id)?.is_some_and(|assignment| {
                matches!(
                    assignment.status,
                    AssignmentStatus::Claimed | AssignmentStatus::Overdue
                )
            }),
        ),
        PendingDelivery::NoMoreExtensions { assignment_id, .. } => {
            Ok(
                !AssignmentRepo::get(conn, assignment_id)?.is_some_and(|assignment| {
                    matches!(
                        assignment.status,
                        AssignmentStatus::Claimed | AssignmentStatus::Overdue
                    )
                }),
            )
        }
        _ => Ok(false),
    }
}

/// True when a queued title ask belongs to an event that already revealed.
/// The title modal is closed then, so the button would be dead (R13).
fn title_ask_after_reveal(
    conn: &Connection,
    event_id: &str,
    delivery: &PendingDelivery,
) -> Result<bool, DeliveryError> {
    let PendingDelivery::ActionPrompt {
        action: PromptAction::Title { .. },
        ..
    } = delivery
    else {
        return Ok(false);
    };
    Ok(EventRepo::get(conn, event_id)?
        .is_some_and(|event| matches!(event.state, EventState::Reveal | EventState::Archived)))
}

fn permanent(error: &DiscordError) -> bool {
    matches!(
        error,
        DiscordError::DmClosed
            | DiscordError::NoMutualGuild
            | DiscordError::UnknownUser
            | DiscordError::UnknownMessage
            | DiscordError::MissingAccess
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use swap_core::EventState;
    use swap_db::{EventRecord, EventRepo};
    use swap_discord::FakeDiscord;
    use tempfile::tempdir;

    #[test]
    fn a_paused_claim_caption_names_no_time() {
        let caption = track_file_caption(crate::copy::TurnName::Turn(2), 1_000, true);
        assert!(!caption.contains("<t:"), "{caption}");
        assert!(caption.contains("deadline waits"), "{caption}");
        let live = track_file_caption(crate::copy::TurnName::Turn(2), 1_000, false);
        assert!(live.contains("<t:1000:F>"), "{live}");
    }

    fn database() -> Db {
        let db = Db::open_in_memory().unwrap();
        EventRepo::insert(
            db.conn(),
            &EventRecord {
                id: "evt-1".to_string(),
                name: "Test Swap".to_string(),
                state: EventState::Draft,
                seed: 42,
                settings_json: "{}".to_string(),
                created_at: 1,
                updated_at: 1,
            },
        )
        .unwrap();
        db
    }

    fn enqueue(db: &Db, delivery: &PendingDelivery, now: i64) {
        enqueue_pending(db.conn(), "evt-1", delivery, now).unwrap();
    }

    // scenario: Each expired offer sends its own notice
    #[test]
    fn a_second_expired_offer_is_not_deduped() {
        let db = database();
        let effect = Effect::Dm {
            user_id: "u1".to_string(),
            content: crate::engine::expired_offer_text(false),
            file_ask: false,
        };
        assert!(enqueue_effect(db.conn(), "evt-1", &effect, 10).unwrap());
        assert!(enqueue_effect(db.conn(), "evt-1", &effect, 40).unwrap());
        assert_eq!(DeliveryRepo::pending(db.conn(), 10).unwrap().len(), 2);
        // The same expiry replayed in the same second is one notice.
        assert!(!enqueue_effect(db.conn(), "evt-1", &effect, 40).unwrap());
    }

    #[test]
    fn a_failed_pack_can_be_enqueued_again() {
        use swap_db::DeliveryRepo;

        let db = database();
        let pack = PendingDelivery::Pack {
            user_id: "u1".to_string(),
            filename: "pack.zip".to_string(),
            sha256: "aa".to_string(),
            caption: "The pack is here.".to_string(),
        };
        assert!(enqueue_pending(db.conn(), "evt-1", &pack, 10).unwrap());
        // A second copy while the first waits is the same row.
        assert!(!enqueue_pending(db.conn(), "evt-1", &pack, 11).unwrap());
        let id = format!("evt-1:{}", pack.dedupe_key(10));
        DeliveryRepo::mark_failed(db.conn(), &id, 12, "the DM is closed").unwrap();
        // D-127: a failed pack is not a permanent hole. A later join or round
        // can send the pack again under the same key.
        assert!(enqueue_pending(db.conn(), "evt-1", &pack, 13).unwrap());
        let row = DeliveryRepo::get(db.conn(), &id).unwrap().unwrap();
        assert_eq!(row.status, "pending");
        assert_eq!(row.attempts, 0);
    }

    // scenario: A declined restore keeps the participant out
    #[test]
    fn a_restore_answer_reaches_a_person_who_left() {
        use swap_core::{Readiness, Role};
        use swap_db::ParticipantRecord;

        let db = database();
        ParticipantRepo::upsert(
            db.conn(),
            &ParticipantRecord {
                event_id: "evt-1".to_string(),
                user_id: "u1".to_string(),
                display_name: "Mira".to_string(),
                role: Role::Participant,
                membership: Membership::Left,
                readiness: Readiness::Ready,
                timezone: "UTC".to_string(),
                max_handoffs: 20,
                created_at: 1,
                updated_at: 1,
            },
        )
        .unwrap();
        // The leaver block still stops every ordinary DM.
        let ordinary = PendingDelivery::Dm {
            user_id: "u1".to_string(),
            content: "hello".to_string(),
            file_ask: false,
        };
        assert!(!enqueue_pending(db.conn(), "evt-1", &ordinary, 10).unwrap());
        // The one restore answer goes through.
        assert!(
            enqueue_pending(
                db.conn(),
                "evt-1",
                &PendingDelivery::RestoreAnswer {
                    user_id: "u1".to_string(),
                    event_id: "evt-1".to_string(),
                    content: "You stay out of the event. The bot sends you no DMs unless the host asks you again."
                        .to_string(),
                },
                10,
            )
            .unwrap()
        );
    }

    #[test]
    fn the_same_message_to_the_same_person_is_one_outbox_row() {
        // MSW-253: a reconnect or a retry replays the same receipt. The outbox
        // key drops the clock, so the person gets one DM, not two.
        let db = database();
        for now in [10, 40] {
            enqueue(
                &db,
                &PendingDelivery::Dm {
                    user_id: "u1".to_string(),
                    content: "Seed received for track S7F3A.".to_string(),
                    file_ask: false,
                },
                now,
            );
        }
        let rows = DeliveryRepo::pending(db.conn(), 10).unwrap();
        assert_eq!(rows.len(), 1, "one row for one message");
        // A different person, or different text, is still a new row.
        enqueue(
            &db,
            &PendingDelivery::Dm {
                user_id: "u2".to_string(),
                content: "Seed received for track S7F3A.".to_string(),
                file_ask: false,
            },
            50,
        );
        enqueue(
            &db,
            &PendingDelivery::Dm {
                user_id: "u1".to_string(),
                content: "Got your edit of track S7F3A.".to_string(),
                file_ask: false,
            },
            60,
        );
        assert_eq!(DeliveryRepo::pending(db.conn(), 10).unwrap().len(), 3);
    }

    #[test]
    fn the_offer_is_one_line_with_no_code_and_no_rule() {
        // M2: the classic time is the edit deadline, so the offer says so.
        let text = offer_content(1_764_412_800);
        assert_eq!(
            text,
            "A track for you. Claim it, edit it, and send it back by <t:1764412800:F> (<t:1764412800:R>)."
        );
        assert_eq!(text.lines().count(), 1, "{text}");
        assert!(!text.contains("S7F3A"), "{text}");
        assert!(!text.to_lowercase().contains("seen"), "{text}");
        // The queue names the claim window and the edit time after it.
        assert_eq!(
            offer_content_queue(1_764_412_800, 86_400),
            "A track for you. Claim it by <t:1764412800:f>. After you claim, you have 24 hours to send it back."
        );
        assert_eq!(span(3 * 86_400), "3 days");
        assert_eq!(span(3_600), "1 hour");
        assert_eq!(span(36 * 3_600), "36 hours");
    }

    #[test]
    fn the_offer_explanation_says_what_doing_nothing_costs() {
        assert!(
            OFFER_EXPLANATION
                .ends_with(
                    "If you do nothing, the offer ends and the track goes back to the queue; it can return to you only if no one else can take it."
                ),
            "{OFFER_EXPLANATION}"
        );
        // A pre-claim skip writes no seen row, so the track can return.
        assert!(!OFFER_EXPLANATION.contains("never get this track again"));
        assert!(!OFFER_EXPLANATION.contains("you lose nothing"));
        // The explanation is private and carries no deadline.
        assert!(!OFFER_EXPLANATION.contains("<t:"), "{OFFER_EXPLANATION}");
    }

    #[test]
    fn the_offer_has_one_decision_and_a_private_explanation() {
        let buttons = offer_buttons("evt-1", "a0123456789abcdef");
        let labels: Vec<&str> = buttons.iter().map(|button| button.label.as_str()).collect();
        assert_eq!(labels, ["Claim", "Skip", "What happens?", "Leave event"]);
        let help = buttons
            .iter()
            .find(|button| button.label == "What happens?")
            .unwrap();
        assert!(
            help.custom_id
                .contains(&Action::OfferHelp.as_str().to_string())
        );
    }

    // scenario: A late accepted file gets a receipt that says the track goes on
    #[test]
    fn a_late_receipt_says_the_file_counts() {
        // MSW-283: the track still travels, so the receipt must not say it is
        // the final version. D-123: the file counts.
        let text = receipt_content(
            crate::copy::TurnName::Round(3),
            false,
            Some(10),
            true,
            false,
        );
        assert_eq!(
            text,
            "Got your file for your Round 3 track. It arrived late but counts."
        );
        assert!(!text.contains("<t:"), "{text}");
        assert!(!text.contains("final"), "{text}");
    }

    // R3 S4: no version number; a replacement says "newer file".
    // scenario: A submitted turn cannot take a newer file after the track goes on
    #[test]
    fn an_on_time_receipt_names_the_file_and_one_future_deadline() {
        let text = receipt_content(
            crate::copy::TurnName::Round(4),
            false,
            Some(1_764_412_800),
            false,
            false,
        );
        assert_eq!(
            text,
            "Got your file for your Round 4 track. You can send a newer file before <t:1764412800:f> if the track has not gone on to the next person."
        );
        assert_eq!(text.matches("<t:").count(), 1);
        assert!(!text.contains("version"), "{text}");
        let newer = receipt_content(crate::copy::TurnName::Turn(1), true, None, false, false);
        assert_eq!(newer, "Got your newer file for your turn 1.");
    }

    /// One overdue turn in round 3, held by Mira.
    fn host_turn(db: &Db) -> swap_db::AssignmentRecord {
        swap_db::ParticipantRepo::upsert(
            db.conn(),
            &swap_db::ParticipantRecord {
                event_id: "evt-1".to_string(),
                user_id: "u-mira".to_string(),
                display_name: "Mira".to_string(),
                role: swap_core::Role::Participant,
                membership: swap_core::Membership::Active,
                readiness: swap_core::Readiness::Ready,
                timezone: "UTC".to_string(),
                max_handoffs: 20,
                created_at: 1,
                updated_at: 1,
            },
        )
        .unwrap();
        swap_db::ParticipantRepo::upsert(
            db.conn(),
            &swap_db::ParticipantRecord {
                event_id: "evt-1".to_string(),
                user_id: "u-seed".to_string(),
                display_name: "Seed owner".to_string(),
                role: swap_core::Role::Participant,
                membership: swap_core::Membership::Active,
                readiness: swap_core::Readiness::Ready,
                timezone: "UTC".to_string(),
                max_handoffs: 20,
                created_at: 1,
                updated_at: 1,
            },
        )
        .unwrap();
        swap_db::TrackRepo::insert(
            db.conn(),
            &swap_db::TrackRecord {
                event_id: "evt-1".to_string(),
                code: "S7F3A".to_string(),
                owner_id: "u-seed".to_string(),
                state: swap_core::TrackState::InCustody,
                created_at: 1,
            },
        )
        .unwrap();
        swap_db::AssignmentRepo::insert(
            db.conn(),
            &swap_db::AssignmentRecord {
                id: "a0123456789abcdef".to_string(),
                event_id: "evt-1".to_string(),
                track_code: "S7F3A".to_string(),
                participant_id: "u-mira".to_string(),
                round: 1,
                status: swap_core::AssignmentStatus::Overdue,
                offered_at: 1,
                claimed_at: Some(2),
                due_at: Some(10),
                submitted_at: None,
                created_at: 1,
                updated_at: 1,
                extension_secs: 0,
                claim_deadline_at: None,
                late_by_host: false,
            },
        )
        .unwrap();
        swap_db::AssignmentRepo::get(db.conn(), "a0123456789abcdef")
            .unwrap()
            .unwrap()
    }

    #[test]
    fn the_host_card_has_four_actions_and_reassign_names_the_person() {
        let db = database();
        let assignment = host_turn(&db);
        let card = host_turn_card(db.conn(), &assignment).unwrap();
        assert_eq!(card.buttons.len(), 4, "{}", card.content);
        let labels: Vec<&str> = card.buttons.iter().map(|b| b.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "1 · 6 more hours",
                "2 · Mark missed",
                "3 · Keep waiting",
                "4 · Reassign"
            ]
        );
        for button in &card.buttons {
            let id = swap_discord::CustomId::parse(&button.custom_id).unwrap();
            assert_eq!(id.action(), Action::HostDecide);
            assert_eq!(id.event_id(), "evt-1");
        }
        // The reassign action names the person and the round.
        let reassign = card
            .content
            .lines()
            .find(|line| line.contains("Reassign"))
            .unwrap();
        assert!(reassign.contains("Mira"), "{reassign}");
        assert!(reassign.contains("Round 3"), "{reassign}");
        // D-113: the card names the track by its seed owner, never the code.
        assert!(!card.content.contains("S7F3A"), "{}", card.content);
        assert!(
            card.content
                .contains(&crate::copy::track_label(db.conn(), "evt-1", "S7F3A")),
            "{}",
            card.content
        );
        assert!(
            card.content.starts_with("Host decision. "),
            "{}",
            card.content
        );
    }

    #[test]
    fn every_host_card_option_uses_the_cohost_layout() {
        // One layout for both surfaces (MSW-281), so they cannot drift.
        let db = database();
        let assignment = host_turn(&db);
        let card = host_turn_card(db.conn(), &assignment).unwrap();
        let expected = crate::cohost_card::card_text(
            "Host decision.",
            &host_turn_line(
                &crate::copy::track_label(db.conn(), "evt-1", "S7F3A"),
                "Mira",
                3,
            ),
            &host_turn_options(
                "Mira",
                &crate::copy::track_label(db.conn(), "evt-1", "S7F3A"),
                3,
                true,
            ),
        );
        assert_eq!(card.content, expected);
    }

    #[test]
    fn a_skip_receipt_says_what_happens_next() {
        assert_eq!(
            skip_receipt(crate::copy::TurnName::Round(2), true, true, false),
            "You skipped your Round 2 track. You will not get it again. Your next offer arrives here if there is one."
        );
        assert_eq!(
            skip_receipt(crate::copy::TurnName::Turn(3), true, false, false),
            "You skipped your turn 3. You will not get it again."
        );
        assert_eq!(
            skip_receipt(crate::copy::TurnName::Round(2), false, false, false),
            "You passed on this track. It can come back to you later."
        );
    }

    #[test]
    fn a_starter_pack_is_one_message_per_person_and_event() {
        let first = PendingDelivery::Pack {
            user_id: "u1".to_string(),
            filename: "pack.zip".to_string(),
            sha256: "a".repeat(64),
            caption: "Starter pack pack.zip.".to_string(),
        };
        // A re-upload has other bytes and another hash.
        let second = PendingDelivery::Pack {
            user_id: "u1".to_string(),
            filename: "pack.zip".to_string(),
            sha256: "b".repeat(64),
            caption: "Starter pack pack.zip.".to_string(),
        };
        assert_eq!(first.dedupe_key(10), second.dedupe_key(20));
        assert_eq!(first.dedupe_key(10), "pack:u1");
    }

    #[tokio::test]
    async fn a_pending_dm_is_sent_once() {
        let db = database();
        let directory = tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let discord = FakeDiscord::new();
        let delivery = PendingDelivery::Dm {
            user_id: "u1".to_string(),
            content: "hello".to_string(),
            file_ask: false,
        };
        enqueue(&db, &delivery, 10);
        enqueue(&db, &delivery, 10);

        let report = dispatch_pending(&db, &store, &discord, 20, 10)
            .await
            .unwrap();
        assert_eq!(report.sent, 1);
        assert_eq!(discord.sent_dms().len(), 1);
        assert_eq!(DeliveryRepo::count_pending(db.conn()).unwrap(), 0);

        // A retry or a reconnect replays the same message. The person gets it
        // once, however much later the replay arrives (MSW-253).
        enqueue(&db, &delivery, 30);
        let report = dispatch_pending(&db, &store, &discord, 40, 10)
            .await
            .unwrap();
        assert_eq!(report.sent, 0);
        assert_eq!(discord.sent_dms().len(), 1);
    }

    #[tokio::test]
    async fn the_worker_is_send_and_runs_on_a_spawned_task() {
        let db = Arc::new(Mutex::new(database()));
        let directory = tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        {
            let db = db.lock().unwrap();
            enqueue_pending(
                db.conn(),
                "evt-1",
                &PendingDelivery::Dm {
                    user_id: "u1".to_string(),
                    content: "hello".to_string(),
                    file_ask: false,
                },
                10,
            )
            .unwrap();
        }
        let discord = Arc::new(FakeDiscord::new());
        let worker = DeliveryWorker::new(db.clone(), store.clone());
        let task_discord = discord.clone();
        let handle =
            tokio::spawn(async move { worker.drain(task_discord.as_ref(), 20, 10).await.unwrap() });
        let report = handle.await.unwrap();
        assert_eq!(report.sent, 1);
        assert_eq!(discord.sent_dms().len(), 1);
    }

    #[tokio::test]
    async fn a_file_is_loaded_from_the_blob_store() {
        let db = database();
        let directory = tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let blob = store.store(b"module bytes").unwrap();
        let discord = FakeDiscord::new();
        enqueue(
            &db,
            &PendingDelivery::File {
                user_id: "u1".to_string(),
                track_code: "SAAAA".to_string(),
                filename: "SAAAA.it".to_string(),
                sha256: blob.sha256.clone(),
                caption: "Track SAAAA".to_string(),
            },
            10,
        );

        let report = dispatch_pending(&db, &store, &discord, 20, 10)
            .await
            .unwrap();
        assert_eq!(report.sent, 1);
        assert_eq!(discord.sent_files().len(), 1);
        assert_eq!(discord.sent_files()[0].file.bytes, b"module bytes");
    }

    #[tokio::test]
    async fn a_closed_dm_fails_but_a_transport_error_retries() {
        let db = database();
        let directory = tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let discord = FakeDiscord::new();
        enqueue(
            &db,
            &PendingDelivery::Dm {
                user_id: "u1".to_string(),
                content: "hello".to_string(),
                file_ask: false,
            },
            10,
        );
        discord.fail_next_dm(DiscordError::DmClosed);
        let report = dispatch_pending(&db, &store, &discord, 20, 10)
            .await
            .unwrap();
        assert_eq!(report.failed, 1);
        let row = DeliveryRepo::get(db.conn(), &delivery_key("u1", "hello", 10))
            .unwrap()
            .unwrap();
        assert_eq!(row.status, "failed");

        enqueue(
            &db,
            &PendingDelivery::Dm {
                user_id: "u2".to_string(),
                content: "hello".to_string(),
                file_ask: false,
            },
            30,
        );
        discord.fail_next_dm(DiscordError::Transport("offline".to_string()));
        let report = dispatch_pending(&db, &store, &discord, 40, 10)
            .await
            .unwrap();
        assert_eq!(report.retried, 1);
        let row = DeliveryRepo::get(db.conn(), &delivery_key("u2", "hello", 30))
            .unwrap()
            .unwrap();
        assert_eq!(row.status, "pending");
        assert_eq!(row.attempts, 1);
    }

    fn delivery_key(user_id: &str, content: &str, now: i64) -> String {
        format!(
            "evt-1:{}",
            PendingDelivery::Dm {
                user_id: user_id.to_string(),
                content: content.to_string(),
                file_ask: false,
            }
            .dedupe_key(now)
        )
    }

    #[test]
    fn an_effect_becomes_a_pending_delivery() {
        let effect = Effect::Offer {
            user_id: "u1".to_string(),
            event_id: "evt-1".to_string(),
            assignment_id: "a1".to_string(),
            track_code: "SAAAA".to_string(),
            due_at: 2_000,
            claim_window_secs: 86_400,
        };
        let pending = PendingDelivery::from_effect(&effect);
        assert_eq!(pending.kind(), "offer");
        assert_eq!(pending.dedupe_key(10), "offer:evt-1:a1");
        assert_eq!(sha256_hex(b"x").len(), 64);
    }
}

#[cfg(test)]
mod worker_alerts {
    use super::*;
    use swap_core::EventState;
    use swap_db::{EventRecord, EventRepo};
    use swap_discord::FakeDiscord;
    use tempfile::tempdir;

    pub(super) fn database() -> Db {
        let db = Db::open_in_memory().unwrap();
        EventRepo::insert(
            db.conn(),
            &EventRecord {
                id: "evt-1".to_string(),
                name: "Test Swap".to_string(),
                state: EventState::Active,
                seed: 42,
                settings_json: "{}".to_string(),
                created_at: 1,
                updated_at: 1,
            },
        )
        .unwrap();
        db
    }

    /// One overdue turn in round 3, held by Mira.
    pub(super) fn host_turn(db: &Db) -> swap_db::AssignmentRecord {
        swap_db::ParticipantRepo::upsert(
            db.conn(),
            &swap_db::ParticipantRecord {
                event_id: "evt-1".to_string(),
                user_id: "u-mira".to_string(),
                display_name: "Mira".to_string(),
                role: swap_core::Role::Participant,
                membership: swap_core::Membership::Active,
                readiness: swap_core::Readiness::Ready,
                timezone: "UTC".to_string(),
                max_handoffs: 20,
                created_at: 1,
                updated_at: 1,
            },
        )
        .unwrap();
        swap_db::ParticipantRepo::upsert(
            db.conn(),
            &swap_db::ParticipantRecord {
                event_id: "evt-1".to_string(),
                user_id: "u-seed".to_string(),
                display_name: "Seed owner".to_string(),
                role: swap_core::Role::Participant,
                membership: swap_core::Membership::Active,
                readiness: swap_core::Readiness::Ready,
                timezone: "UTC".to_string(),
                max_handoffs: 20,
                created_at: 1,
                updated_at: 1,
            },
        )
        .unwrap();
        swap_db::TrackRepo::insert(
            db.conn(),
            &swap_db::TrackRecord {
                event_id: "evt-1".to_string(),
                code: "S7F3A".to_string(),
                owner_id: "u-seed".to_string(),
                state: swap_core::TrackState::InCustody,
                created_at: 1,
            },
        )
        .unwrap();
        swap_db::AssignmentRepo::insert(
            db.conn(),
            &swap_db::AssignmentRecord {
                id: "a0123456789abcdef".to_string(),
                event_id: "evt-1".to_string(),
                track_code: "S7F3A".to_string(),
                participant_id: "u-mira".to_string(),
                round: 1,
                status: swap_core::AssignmentStatus::Overdue,
                offered_at: 1,
                claimed_at: Some(2),
                due_at: Some(10),
                submitted_at: None,
                created_at: 1,
                updated_at: 1,
                extension_secs: 0,
                claim_deadline_at: None,
                late_by_host: false,
            },
        )
        .unwrap();
        swap_db::AssignmentRepo::get(db.conn(), "a0123456789abcdef")
            .unwrap()
            .unwrap()
    }

    #[tokio::test]
    async fn a_host_alert_is_delivered_to_the_private_alert_thread() {
        let directory = tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let db = database();
        HostDecisionRepo::insert(
            db.conn(),
            &swap_db::HostDecisionRecord {
                id: "decision-1".to_string(),
                event_id: "evt-1".to_string(),
                assignment_id: None,
                kind: "deadline".to_string(),
                status: "open".to_string(),
                requested_hours: None,
                created_at: 1,
                decided_at: None,
                reason: None,
            },
        )
        .unwrap();
        enqueue_pending(
            db.conn(),
            "evt-1",
            &PendingDelivery::HostAlert {
                key: "decision-1".to_string(),
                content: "A track deadline needs a host decision.".to_string(),
            },
            10,
        )
        .unwrap();
        let db = Arc::new(Mutex::new(db));
        let discord = FakeDiscord::new();
        let worker = DeliveryWorker::new(db.clone(), store).with_alert_channel("alerts");
        let report = worker.drain(&discord, 20, 10).await.unwrap();
        assert_eq!(report.sent, 1);
        assert_eq!(discord.created_threads().len(), 1);
        assert_eq!(discord.channel_messages().len(), 1);
        assert!(
            discord.channel_messages()[0]
                .message
                .content
                .contains("host decision")
        );
        assert_eq!(
            DeliveryRepo::count_pending(db.lock().unwrap().conn()).unwrap(),
            0
        );
    }

    #[tokio::test]
    async fn a_deadline_host_alert_is_a_four_action_card() {
        let directory = tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let db = database();
        let assignment = host_turn(&db);
        HostDecisionRepo::insert(
            db.conn(),
            &swap_db::HostDecisionRecord {
                id: "a0123456789abcdef:overdue:10".to_string(),
                event_id: "evt-1".to_string(),
                assignment_id: Some(assignment.id.clone()),
                kind: "overdue".to_string(),
                status: "open".to_string(),
                requested_hours: None,
                created_at: 10,
                decided_at: None,
                reason: None,
            },
        )
        .unwrap();
        enqueue_pending(
            db.conn(),
            "evt-1",
            &PendingDelivery::HostAlert {
                key: assignment.id.clone(),
                content: "A track deadline needs a host decision.".to_string(),
            },
            10,
        )
        .unwrap();
        let db = Arc::new(Mutex::new(db));
        let discord = FakeDiscord::new();
        let worker = DeliveryWorker::new(db, store).with_alert_channel("alerts");
        worker.drain(&discord, 20, 10).await.unwrap();
        let sent = &discord.channel_messages()[0].message;
        assert_eq!(sent.buttons.len(), 4, "{}", sent.content);
        assert!(sent.content.contains("Reassign"), "{}", sent.content);
        assert!(sent.content.contains("Mira"), "{}", sent.content);
    }

    #[tokio::test]
    async fn a_stale_host_alert_is_dropped() {
        let directory = tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let db = database();
        enqueue_pending(
            db.conn(),
            "evt-1",
            &PendingDelivery::HostAlert {
                key: "assignment-1".to_string(),
                content: "A track deadline needs a host decision.".to_string(),
            },
            10,
        )
        .unwrap();
        let db = Arc::new(Mutex::new(db));
        let discord = FakeDiscord::new();
        let worker = DeliveryWorker::new(db.clone(), store).with_alert_channel("alerts");
        let report = worker.drain(&discord, 20, 10).await.unwrap();
        assert_eq!(report.sent, 1);
        assert!(discord.created_threads().is_empty());
        assert_eq!(
            DeliveryRepo::count_pending(db.lock().unwrap().conn()).unwrap(),
            0
        );
    }

    #[tokio::test]
    async fn a_transient_host_alert_error_retries() {
        let directory = tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let db = database();
        HostDecisionRepo::insert(
            db.conn(),
            &swap_db::HostDecisionRecord {
                id: "decision-1".to_string(),
                event_id: "evt-1".to_string(),
                assignment_id: None,
                kind: "deadline".to_string(),
                status: "open".to_string(),
                requested_hours: None,
                created_at: 1,
                decided_at: None,
                reason: None,
            },
        )
        .unwrap();
        enqueue_pending(
            db.conn(),
            "evt-1",
            &PendingDelivery::HostAlert {
                key: "decision-1".to_string(),
                content: "A track deadline needs a host decision.".to_string(),
            },
            10,
        )
        .unwrap();
        let db = Arc::new(Mutex::new(db));
        let discord = FakeDiscord::new();
        discord.fail_next_thread(DiscordError::Transport("timeout".to_string()));
        let worker = DeliveryWorker::new(db.clone(), store).with_alert_channel("alerts");
        let first = worker.drain(&discord, 20, 10).await.unwrap();
        assert_eq!(first.retried, 1);
        assert_eq!(
            DeliveryRepo::count_pending(db.lock().unwrap().conn()).unwrap(),
            1
        );
        let pending = DeliveryRepo::pending(db.lock().unwrap().conn(), 10).unwrap();
        let second = worker
            .drain(&discord, pending[0].next_attempt_at, 10)
            .await
            .unwrap();
        assert_eq!(second.sent, 1);
        assert_eq!(discord.channel_messages().len(), 1);
    }

    #[tokio::test]
    async fn host_alerts_reuse_one_private_thread() {
        let directory = tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let db = database();
        for id in ["decision-1", "decision-2"] {
            HostDecisionRepo::insert(
                db.conn(),
                &swap_db::HostDecisionRecord {
                    id: id.to_string(),
                    event_id: "evt-1".to_string(),
                    assignment_id: None,
                    kind: "deadline".to_string(),
                    status: "open".to_string(),
                    requested_hours: None,
                    created_at: 1,
                    decided_at: None,
                    reason: None,
                },
            )
            .unwrap();
            enqueue_pending(
                db.conn(),
                "evt-1",
                &PendingDelivery::HostAlert {
                    key: id.to_string(),
                    content: format!("Decision {id} needs the host."),
                },
                10,
            )
            .unwrap();
        }
        let db = Arc::new(Mutex::new(db));
        let discord = FakeDiscord::new();
        let worker = DeliveryWorker::new(db, store).with_alert_channel("alerts");
        let report = worker.drain(&discord, 20, 10).await.unwrap();
        assert_eq!(report.sent, 2);
        assert_eq!(discord.created_threads().len(), 1);
        assert_eq!(discord.channel_messages().len(), 2);
    }

    #[tokio::test]
    async fn a_retried_row_moves_behind_untouched_rows() {
        let directory = tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let db = database();
        let first = PendingDelivery::Dm {
            user_id: "u1".to_string(),
            content: "first".to_string(),
            file_ask: false,
        };
        let second = PendingDelivery::Dm {
            user_id: "u2".to_string(),
            content: "second".to_string(),
            file_ask: false,
        };
        enqueue_pending(db.conn(), "evt-1", &first, 10).unwrap();
        enqueue_pending(db.conn(), "evt-1", &second, 15).unwrap();
        let first_key = format!("evt-1:{}", first.dedupe_key(10));
        DeliveryRepo::mark_retry(db.conn(), &first_key, 20, "offline", 20).unwrap();
        let db = Arc::new(Mutex::new(db));
        let discord = FakeDiscord::new();
        let worker = DeliveryWorker::new(db.clone(), store);
        let report = worker.drain(&discord, 21, 10).await.unwrap();
        assert_eq!(report.sent, 2);
        assert_eq!(discord.sent_dms()[0].message.content, "Test Swap: second");
        assert_eq!(discord.sent_dms()[1].message.content, "Test Swap: first");
    }

    #[tokio::test]
    async fn the_retry_window_marks_failed_and_alerts_without_identifiers() {
        let directory = tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let db = database();
        enqueue_pending(
            db.conn(),
            "evt-1",
            &PendingDelivery::Dm {
                user_id: "u-secret".to_string(),
                content: "Track SAAAA belongs to u-secret".to_string(),
                file_ask: false,
            },
            10,
        )
        .unwrap();
        let db = Arc::new(Mutex::new(db));
        let discord = FakeDiscord::new();
        let worker = DeliveryWorker::new(db.clone(), store).with_alert_channel("alerts");
        let key = format!(
            "evt-1:{}",
            PendingDelivery::Dm {
                user_id: "u-secret".to_string(),
                content: "Track SAAAA belongs to u-secret".to_string(),
                file_ask: false,
            }
            .dedupe_key(10)
        );
        let mut now = 20;
        for _ in 0..MIN_FAILED_ATTEMPTS - 1 {
            discord.fail_next_dm(DiscordError::Transport("offline".to_string()));
            let _ = worker.drain(&discord, now, 10).await.unwrap();
            now = DeliveryRepo::get(db.lock().unwrap().conn(), &key)
                .unwrap()
                .unwrap()
                .next_attempt_at;
        }
        let row = DeliveryRepo::get(db.lock().unwrap().conn(), &key)
            .unwrap()
            .unwrap();
        assert_eq!(row.status, "pending");
        assert_eq!(row.retry_since, Some(20));
        assert!(now < 20 + RETRY_WINDOW_SECS);
        // One more failure after the retry window fails the row.
        discord.fail_next_dm(DiscordError::Transport("offline".to_string()));
        let report = worker
            .drain(&discord, 20 + RETRY_WINDOW_SECS, 10)
            .await
            .unwrap();
        assert_eq!(report.failed, 1);
        let row = DeliveryRepo::get(db.lock().unwrap().conn(), &key)
            .unwrap()
            .unwrap();
        assert_eq!(row.status, "failed");
        // The queued host alert goes out on the next drain.
        let _ = worker
            .drain(&discord, 20 + RETRY_WINDOW_SECS + 1, 10)
            .await
            .unwrap();
        assert_eq!(discord.created_threads().len(), 1);
        let alert = &discord.channel_messages()[0].message.content;
        assert!(alert.contains("needs host attention"));
        assert!(!alert.contains("u-secret"));
        assert!(!alert.contains("SAAAA"));
    }

    #[tokio::test]
    async fn a_failed_fallback_marks_failed_and_alerts_the_host() {
        let directory = tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let db = database();
        enqueue_pending(
            db.conn(),
            "evt-1",
            &PendingDelivery::Dm {
                user_id: "u1".to_string(),
                content: "hello".to_string(),
                file_ask: false,
            },
            10,
        )
        .unwrap();
        let db = Arc::new(Mutex::new(db));
        let discord = FakeDiscord::new();
        discord.fail_next_dm(DiscordError::DmClosed);
        discord.fail_next_thread(DiscordError::MissingAccess);
        let worker = DeliveryWorker::new(db.clone(), store)
            .with_alert_channel("alerts")
            .with_fallback_channel("announcements");
        let report = worker.drain(&discord, 20, 10).await.unwrap();
        assert_eq!(report.failed, 1);
        let pending = DeliveryRepo::pending(db.lock().unwrap().conn(), 10).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].kind, "host_alert");
        let key = format!(
            "evt-1:{}",
            PendingDelivery::Dm {
                user_id: "u1".to_string(),
                content: "hello".to_string(),
                file_ask: false,
            }
            .dedupe_key(10)
        );
        let row = DeliveryRepo::get(db.lock().unwrap().conn(), &key)
            .unwrap()
            .unwrap();
        assert_eq!(row.status, "failed");
    }

    #[tokio::test]
    async fn a_closed_dm_uses_a_private_thread_when_configured() {
        let directory = tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let db = Db::open_in_memory().unwrap();
        EventRepo::insert(
            db.conn(),
            &EventRecord {
                id: "evt-1".to_string(),
                name: "Test Swap".to_string(),
                state: EventState::Active,
                seed: 42,
                settings_json: "{}".to_string(),
                created_at: 1,
                updated_at: 1,
            },
        )
        .unwrap();
        let db = Arc::new(Mutex::new(db));
        {
            let db = db.lock().unwrap();
            enqueue_pending(
                db.conn(),
                "evt-1",
                &PendingDelivery::Dm {
                    user_id: "u1".to_string(),
                    content: "hello".to_string(),
                    file_ask: false,
                },
                10,
            )
            .unwrap();
        }
        let discord = FakeDiscord::new();
        discord.fail_next_dm(DiscordError::DmClosed);
        let worker = DeliveryWorker::new(db.clone(), store).with_fallback_channel("announcements");
        let report = worker.drain(&discord, 20, 10).await.unwrap();
        assert_eq!(report.sent, 1);
        assert_eq!(report.failed, 0);
        assert_eq!(discord.created_threads().len(), 1);
        assert_eq!(discord.thread_members().len(), 1);
        assert_eq!(discord.channel_messages().len(), 1);
    }

    #[tokio::test]
    async fn one_private_thread_carries_every_delivery_for_a_person() {
        let first = dm("u1", "hello");
        let (db, store, _directory) = worker_with(&first);
        {
            let db = db.lock().unwrap();
            enqueue_pending(db.conn(), "evt-1", &dm("u1", "again"), 11).unwrap();
        }
        let discord = FakeDiscord::new();
        discord.close_dms(DiscordUserId::new("u1"));
        let worker = DeliveryWorker::new(db.clone(), store).with_fallback_channel("announcements");
        let report = worker.drain(&discord, 20, 10).await.unwrap();
        assert_eq!(report.sent, 2);
        assert_eq!(discord.created_threads().len(), 1);
        let messages = discord.channel_messages();
        assert_eq!(messages.len(), 2, "{messages:?}");
        assert!(
            messages[0]
                .message
                .content
                .contains("direct messages are closed")
        );
        assert!(
            !messages[1]
                .message
                .content
                .contains("direct messages are closed")
        );
        let db = db.lock().unwrap();
        assert!(FallbackThreadRepo::exists(db.conn(), "evt-1", "u1").unwrap());
    }

    // scenario: The private thread tells the person to mention the bot with a file
    #[tokio::test]
    async fn the_thread_notice_and_file_asks_say_to_mention_the_bot() {
        let first = dm("u1", "hello");
        let (db, store, _directory) = worker_with(&first);
        let ask = |content: &str| PendingDelivery::Dm {
            user_id: "u1".to_string(),
            content: content.to_string(),
            file_ask: true,
        };
        // R4 participant M2: the sender's flag decides, not the words. A
        // "do not send" text gets no line; a file ask without a keyword does.
        let cases = [
            (ask("Send your edited file here before <t:1:f>."), true),
            (dm("u1", "Thanks."), false),
            (
                dm(
                    "u1",
                    "The time for your Round 2 track ran out, so the bot skipped it. You do not need to send a file.",
                ),
                false,
            ),
            (dm("u1", crate::copy::fill_in_notice()), false),
            (
                ask("No more extensions for your turn 2. Send what you have before <t:1:f>."),
                true,
            ),
        ];
        {
            let db = db.lock().unwrap();
            for (index, (delivery, _)) in cases.iter().enumerate() {
                enqueue_pending(db.conn(), "evt-1", delivery, 11 + index as i64).unwrap();
            }
        }
        let discord = FakeDiscord::new();
        discord.set_bot_id("99");
        discord.close_dms(DiscordUserId::new("u1"));
        let worker = DeliveryWorker::new(db.clone(), store).with_fallback_channel("announcements");
        worker.drain(&discord, 20, 10).await.unwrap();
        let messages = discord.channel_messages();
        let line = "Send the file or the link alone in a message that mentions <@99>.";
        assert!(messages[0].message.content.contains(line), "the notice");
        assert!(!messages[0].message.content.contains("Links work only"));
        for (message, (_, expected)) in messages[1..].iter().zip(cases.iter()) {
            assert_eq!(
                message.message.content.contains(line),
                *expected,
                "{}",
                message.message.content
            );
        }
    }

    // R5 participant M4: a track card that still holds a due is a file ask.
    // scenario: A track card in the private thread mentions the bot
    #[tokio::test]
    async fn a_thread_track_card_carries_the_mention_line() {
        let directory = tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let db = database();
        let assignment = host_turn(&db);
        let delivery = PendingDelivery::TurnCard {
            user_id: "u-mira".to_string(),
            event_id: "evt-1".to_string(),
            assignment_id: assignment.id.clone(),
            content: "Test Swap: Your Round 3 track is due <t:10:F> (<t:10:R>). Send the edited file in this chat.".to_string(),
            buttons: Vec::new(),
        };
        enqueue_pending(db.conn(), "evt-1", &delivery, 10).unwrap();
        let db = Arc::new(Mutex::new(db));
        let discord = FakeDiscord::new();
        discord.set_bot_id("99");
        discord.close_dms(DiscordUserId::new("u-mira"));
        let worker = DeliveryWorker::new(db, store).with_fallback_channel("announcements");
        worker.drain(&discord, 20, 10).await.unwrap();
        let messages = discord.channel_messages();
        let line = "Send the file or the link alone in a message that mentions <@99>.";
        assert!(
            messages[0].message.content.contains(line),
            "{}",
            messages[0].message.content
        );
    }

    // R4 participant S7: a queue has no planned turns, so the restore DM
    // must not promise them.
    // scenario: The restore DM follows the event mode
    #[tokio::test]
    async fn the_restore_dm_follows_the_event_mode() {
        let restore = PendingDelivery::Restore {
            user_id: "u1".to_string(),
            event_id: "evt-1".to_string(),
            issued_at: 5,
        };
        let (db, store, _directory) = worker_with(&restore);
        db.lock()
            .unwrap()
            .conn()
            .execute(
                "UPDATE events SET settings_json = ?1 WHERE id = 'evt-1'",
                [serde_json::json!({ "mode": "queue" }).to_string()],
            )
            .unwrap();
        let discord = FakeDiscord::new();
        DeliveryWorker::new(db, store)
            .drain(&discord, 20, 10)
            .await
            .unwrap();
        let text = &discord.sent_dms()[0].message.content;
        assert!(!text.contains("planned turns"), "{text}");
        assert!(
            text.contains("Press Confirm to get offers again."),
            "{text}"
        );
    }

    // scenario: A blocked reveal DM uses a private thread
    #[tokio::test]
    async fn a_closed_reveal_dm_uses_the_private_thread() {
        let directory = tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let db = Arc::new(Mutex::new(database()));
        let content = "Test Swap is live — the reveal is here.";
        {
            let db = db.lock().unwrap();
            enqueue_pending(
                db.conn(),
                "evt-1",
                &PendingDelivery::RevealDm {
                    user_id: "u1".to_string(),
                    event_id: "evt-1".to_string(),
                    content: content.to_string(),
                },
                10,
            )
            .unwrap();
        }
        let discord = FakeDiscord::new();
        discord.fail_next_dm(DiscordError::DmClosed);
        let worker = DeliveryWorker::new(db.clone(), store).with_fallback_channel("announcements");
        let report = worker.drain(&discord, 20, 10).await.unwrap();
        assert_eq!(report.sent, 1);
        assert_eq!(report.failed, 0);
        assert_eq!(discord.created_threads().len(), 1);
        assert_eq!(discord.thread_members().len(), 1);
        assert_eq!(discord.channel_messages().len(), 1);
        assert!(
            discord.channel_messages()[0]
                .message
                .content
                .ends_with(content),
            "{}",
            discord.channel_messages()[0].message.content
        );
    }

    #[test]
    fn a_reveal_dm_keeps_one_key_for_every_publish_time() {
        let delivery = PendingDelivery::RevealDm {
            user_id: "u1".to_string(),
            event_id: "evt-1".to_string(),
            content: "The reveal is here.".to_string(),
        };
        assert_eq!(delivery.dedupe_key(10), "reveal_dm:evt-1:u1");
        assert_eq!(delivery.dedupe_key(10), delivery.dedupe_key(9_999));
    }

    #[tokio::test]
    async fn a_closed_dm_queues_a_host_alert() {
        let directory = tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let db = Db::open_in_memory().unwrap();
        EventRepo::insert(
            db.conn(),
            &EventRecord {
                id: "evt-1".to_string(),
                name: "Test Swap".to_string(),
                state: EventState::Active,
                seed: 42,
                settings_json: "{}".to_string(),
                created_at: 1,
                updated_at: 1,
            },
        )
        .unwrap();
        let db = Arc::new(Mutex::new(db));
        {
            let db = db.lock().unwrap();
            enqueue_pending(
                db.conn(),
                "evt-1",
                &PendingDelivery::Dm {
                    user_id: "u1".to_string(),
                    content: "hello".to_string(),
                    file_ask: false,
                },
                10,
            )
            .unwrap();
        }
        let discord = FakeDiscord::new();
        discord.fail_next_dm(DiscordError::DmClosed);
        let worker = DeliveryWorker::new(db.clone(), store).with_alert_channel("alerts");
        let report = worker.drain(&discord, 20, 10).await.unwrap();
        assert_eq!(report.failed, 1);
        assert_eq!(report.sent, 0);
        // The alert is a durable row; the next drain sends it.
        assert!(discord.channel_messages().is_empty());
        let report = worker.drain(&discord, 21, 10).await.unwrap();
        assert_eq!(report.sent, 1);
        assert_eq!(discord.created_threads().len(), 1);
        assert_eq!(discord.channel_messages().len(), 1);
        assert!(
            discord.channel_messages()[0]
                .message
                .content
                .contains("needs host attention")
        );
        assert_eq!(
            DeliveryRepo::count_pending(db.lock().unwrap().conn()).unwrap(),
            0
        );
    }

    fn dm(user_id: &str, content: &str) -> PendingDelivery {
        PendingDelivery::Dm {
            user_id: user_id.to_string(),
            content: content.to_string(),
            file_ask: false,
        }
    }

    fn row(db: &Arc<Mutex<Db>>, delivery: &PendingDelivery, now: i64) -> DeliveryRecord {
        let key = format!("evt-1:{}", delivery.dedupe_key(now));
        DeliveryRepo::get(db.lock().unwrap().conn(), &key)
            .unwrap()
            .unwrap()
    }

    fn worker_with(delivery: &PendingDelivery) -> (Arc<Mutex<Db>>, BlobStore, tempfile::TempDir) {
        let directory = tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let db = database();
        enqueue_pending(db.conn(), "evt-1", delivery, 10).unwrap();
        (Arc::new(Mutex::new(db)), store, directory)
    }

    #[tokio::test]
    async fn a_pause_holds_offers_and_reminders_until_the_resume() {
        let (db, store, _directory) = {
            let directory = tempdir().unwrap();
            let store = BlobStore::new(directory.path().join("blobs"));
            (Arc::new(Mutex::new(database())), store, directory)
        };
        {
            let db = db.lock().unwrap();
            EventRepo::set_state(db.conn(), "evt-1", EventState::Paused, 5).unwrap();
            enqueue_pending(db.conn(), "evt-1", &dm("u1", "a plain line"), 10).unwrap();
            enqueue_pending(
                db.conn(),
                "evt-1",
                &PendingDelivery::Prompt {
                    user_id: "u1".to_string(),
                    event_id: "evt-1".to_string(),
                    content: "A reminder.".to_string(),
                    file_ask: false,
                },
                10,
            )
            .unwrap();
            enqueue_pending(
                db.conn(),
                "evt-1",
                &PendingDelivery::Offer {
                    user_id: "u1".to_string(),
                    event_id: "evt-1".to_string(),
                    assignment_id: "a1".to_string(),
                    track_code: "SAAAA".to_string(),
                    due_at: 2_000,
                    claim_window_secs: 86_400,
                },
                10,
            )
            .unwrap();
            enqueue_pending(
                db.conn(),
                "evt-1",
                &PendingDelivery::ActionPrompt {
                    user_id: "u1".to_string(),
                    event_id: "evt-1".to_string(),
                    content: "A title ask.".to_string(),
                    action: PromptAction::Title {
                        track_code: "a1".to_string(),
                    },
                    file_ask: false,
                },
                10,
            )
            .unwrap();
        }
        let discord = FakeDiscord::new();
        let worker = DeliveryWorker::new(db.clone(), store);
        let report = worker.drain(&discord, 20, 10).await.unwrap();
        assert_eq!(
            report.sent, 2,
            "the plain line and the title ask go out during the pause"
        );
        {
            let db = db.lock().unwrap();
            let pending = DeliveryRepo::pending(db.conn(), 10).unwrap();
            let kinds: Vec<&str> = pending.iter().map(|row| row.kind.as_str()).collect();
            assert_eq!(kinds.len(), 2, "{kinds:?}");
            assert!(kinds.contains(&"offer"), "{kinds:?}");
            assert!(kinds.contains(&"prompt"), "{kinds:?}");
            EventRepo::set_state(db.conn(), "evt-1", EventState::Active, 30).unwrap();
        }
        let report = worker.drain(&discord, 40, 10).await.unwrap();
        assert_eq!(report.sent, 2, "the resume sends the held rows");
        assert_eq!(
            DeliveryRepo::count_pending(db.lock().unwrap().conn()).unwrap(),
            0
        );
    }

    #[tokio::test]
    async fn a_held_claim_reminder_names_the_current_deadline() {
        use swap_core::{AssignmentStatus, Membership, Readiness, Role};
        use swap_db::{AssignmentRecord, ParticipantRecord};

        let delivery = PendingDelivery::ClaimReminder {
            user_id: "u1".to_string(),
            event_id: "evt-1".to_string(),
            assignment_id: "a1".to_string(),
            content: "Your offer is still unclaimed. The claim window ends at <t:1000:f>."
                .to_string(),
            step: 0,
        };
        let (db, store, _directory) = worker_with(&delivery);
        {
            let db = db.lock().unwrap();
            EventRepo::set_state(db.conn(), "evt-1", EventState::Active, 5).unwrap();
            ParticipantRepo::upsert(
                db.conn(),
                &ParticipantRecord {
                    event_id: "evt-1".to_string(),
                    user_id: "u1".to_string(),
                    display_name: "Mira".to_string(),
                    role: Role::Participant,
                    membership: Membership::Active,
                    readiness: Readiness::Ready,
                    timezone: "UTC".to_string(),
                    max_handoffs: 20,
                    created_at: 1,
                    updated_at: 1,
                },
            )
            .unwrap();
            swap_db::TrackRepo::insert(
                db.conn(),
                &swap_db::TrackRecord {
                    event_id: "evt-1".to_string(),
                    code: "SAAAA".to_string(),
                    owner_id: "owner".to_string(),
                    state: swap_core::TrackState::Offered,
                    created_at: 1,
                },
            )
            .unwrap();
            AssignmentRepo::insert(
                db.conn(),
                &AssignmentRecord {
                    id: "a1".to_string(),
                    event_id: "evt-1".to_string(),
                    track_code: "SAAAA".to_string(),
                    participant_id: "u1".to_string(),
                    round: 2,
                    status: AssignmentStatus::Offered,
                    offered_at: 10,
                    claimed_at: None,
                    due_at: None,
                    submitted_at: None,
                    created_at: 10,
                    updated_at: 10,
                    extension_secs: 0,
                    claim_deadline_at: Some(5000),
                    late_by_host: false,
                },
            )
            .unwrap();
        }
        let discord = FakeDiscord::new();
        DeliveryWorker::new(db, store)
            .drain(&discord, 20, 10)
            .await
            .unwrap();
        let sent = &discord.sent_dms()[0].message.content;
        assert!(sent.contains("<t:5000:f>"), "{sent}");
        assert!(!sent.contains("<t:1000:f>"), "{sent}");
    }

    #[tokio::test]
    async fn a_held_title_ask_names_the_current_deadline() {
        use swap_core::{AssignmentStatus, Membership, Readiness, Role};
        use swap_db::{AssignmentRecord, ParticipantRecord};

        let delivery = PendingDelivery::ActionPrompt {
            user_id: "u1".to_string(),
            event_id: "evt-1".to_string(),
            content: "Press Name the track before <t:1000:f>.".to_string(),
            action: PromptAction::Title {
                track_code: "a1".to_string(),
            },
            file_ask: false,
        };
        let (db, store, _directory) = worker_with(&delivery);
        {
            let db = db.lock().unwrap();
            EventRepo::set_state(db.conn(), "evt-1", EventState::Active, 5).unwrap();
            MetaRepo::set(db.conn(), "queue_titles:evt-1", "5000").unwrap();
            ParticipantRepo::upsert(
                db.conn(),
                &ParticipantRecord {
                    event_id: "evt-1".to_string(),
                    user_id: "u1".to_string(),
                    display_name: "Mira".to_string(),
                    role: Role::Participant,
                    membership: Membership::Active,
                    readiness: Readiness::Ready,
                    timezone: "UTC".to_string(),
                    max_handoffs: 20,
                    created_at: 1,
                    updated_at: 1,
                },
            )
            .unwrap();
            swap_db::TrackRepo::insert(
                db.conn(),
                &swap_db::TrackRecord {
                    event_id: "evt-1".to_string(),
                    code: "SAAAA".to_string(),
                    owner_id: "owner".to_string(),
                    state: swap_core::TrackState::Submitted,
                    created_at: 1,
                },
            )
            .unwrap();
            AssignmentRepo::insert(
                db.conn(),
                &AssignmentRecord {
                    id: "a1".to_string(),
                    event_id: "evt-1".to_string(),
                    track_code: "SAAAA".to_string(),
                    participant_id: "u1".to_string(),
                    round: 2,
                    status: AssignmentStatus::Submitted,
                    offered_at: 10,
                    claimed_at: Some(10),
                    due_at: Some(4000),
                    submitted_at: Some(4000),
                    created_at: 10,
                    updated_at: 10,
                    extension_secs: 0,
                    claim_deadline_at: None,
                    late_by_host: false,
                },
            )
            .unwrap();
        }
        let discord = FakeDiscord::new();
        DeliveryWorker::new(db, store)
            .drain(&discord, 20, 10)
            .await
            .unwrap();
        let sent = &discord.sent_dms()[0].message.content;
        assert!(sent.contains("<t:5000:f>"), "{sent}");
        assert!(!sent.contains("<t:1000:f>"), "{sent}");
    }

    // scenario: A held edit reminder names the deadline after the resume
    #[tokio::test]
    async fn a_held_edit_reminder_names_the_current_deadline() {
        let delivery = PendingDelivery::ActionPrompt {
            user_id: "u-mira".to_string(),
            event_id: "evt-1".to_string(),
            content: "Mira's track is due <t:1000:F>. Send your edited file here.".to_string(),
            action: PromptAction::Extend {
                assignment_id: "a0123456789abcdef".to_string(),
                due_at: 1000,
            },
            file_ask: true,
        };
        let (db, store, _directory) = worker_with(&delivery);
        {
            let db = db.lock().unwrap();
            host_turn(&db);
            assert!(
                AssignmentRepo::set_due(db.conn(), "a0123456789abcdef", 5000, 0, 20).unwrap(),
                "the resumed turn has a new deadline"
            );
            EventRepo::set_state(db.conn(), "evt-1", EventState::Paused, 20).unwrap();
        }
        let discord = FakeDiscord::new();
        let worker = DeliveryWorker::new(db.clone(), store);
        let report = worker.drain(&discord, 30, 10).await.unwrap();
        assert_eq!(report.sent, 0, "the pause holds the edit reminder");
        {
            let db = db.lock().unwrap();
            EventRepo::set_state(db.conn(), "evt-1", EventState::Active, 40).unwrap();
        }
        let report = worker.drain(&discord, 50, 10).await.unwrap();
        assert_eq!(report.sent, 1, "the resume sends the held row");
        let sent = &discord.sent_dms()[0].message;
        assert!(sent.content.contains("<t:5000:F>"), "{}", sent.content);
        assert!(!sent.content.contains("<t:1000:F>"), "{}", sent.content);
        assert!(
            sent.buttons
                .iter()
                .any(|button| button.custom_id.contains("a0123456789abcdef-5000")),
            "the Extend token names the current deadline: {:?}",
            sent.buttons
        );
        assert!(
            !sent
                .buttons
                .iter()
                .any(|button| button.custom_id.contains("a0123456789abcdef-1000")),
            "the old Extend token is gone: {:?}",
            sent.buttons
        );
    }

    // scenario: A held edit reminder is cancelled when the turn is submitted
    #[tokio::test]
    async fn a_held_edit_reminder_is_cancelled_after_a_submit_during_a_pause() {
        let delivery = PendingDelivery::ActionPrompt {
            user_id: "u-mira".to_string(),
            event_id: "evt-1".to_string(),
            content: "Mira's track is due <t:1000:F>. Send your edited file here.".to_string(),
            action: PromptAction::Extend {
                assignment_id: "a0123456789abcdef".to_string(),
                due_at: 1000,
            },
            file_ask: true,
        };
        let (db, store, _directory) = worker_with(&delivery);
        {
            let db = db.lock().unwrap();
            host_turn(&db);
            EventRepo::set_state(db.conn(), "evt-1", EventState::Paused, 20).unwrap();
        }
        let discord = FakeDiscord::new();
        let worker = DeliveryWorker::new(db.clone(), store);
        let report = worker.drain(&discord, 30, 10).await.unwrap();
        assert_eq!(report.sent, 0, "the pause holds the edit reminder");
        {
            let db = db.lock().unwrap();
            // The person submits during the pause. The held reminder is now
            // for a turn that is no longer open.
            assert!(AssignmentRepo::submit(db.conn(), "a0123456789abcdef", 35, 35, false).unwrap());
            EventRepo::set_state(db.conn(), "evt-1", EventState::Active, 40).unwrap();
        }
        let report = worker.drain(&discord, 50, 10).await.unwrap();
        assert_eq!(report.sent, 0, "the stale reminder is not sent");
        assert_eq!(report.cancelled, 1, "the stale reminder is cancelled");
        assert!(discord.sent_dms().is_empty());
        assert_eq!(
            DeliveryRepo::count_pending(db.lock().unwrap().conn()).unwrap(),
            0
        );
    }

    // scenario: A held no-more-extensions prompt names the new deadline
    #[tokio::test]
    async fn a_held_no_more_extensions_prompt_names_the_new_deadline() {
        let delivery = PendingDelivery::NoMoreExtensions {
            user_id: "u-mira".to_string(),
            event_id: "evt-1".to_string(),
            assignment_id: "a0123456789abcdef".to_string(),
            content: "No more extensions for Mira's track. Send what you have before <t:1000:f>."
                .to_string(),
            file_ask: false,
        };
        let (db, store, _directory) = worker_with(&delivery);
        {
            let db = db.lock().unwrap();
            host_turn(&db);
            db.conn()
                .execute(
                    "UPDATE events SET settings_json = ?1 WHERE id = 'evt-1'",
                    [r#"{"auto_skip_grace_hours":2}"#],
                )
                .unwrap();
            assert!(AssignmentRepo::set_due(db.conn(), "a0123456789abcdef", 5_000, 0, 20).unwrap());
            EventRepo::set_state(db.conn(), "evt-1", EventState::Paused, 20).unwrap();
        }
        let discord = FakeDiscord::new();
        let worker = DeliveryWorker::new(db.clone(), store);
        let report = worker.drain(&discord, 30, 10).await.unwrap();
        assert_eq!(report.sent, 0, "the pause holds the prompt");
        {
            let db = db.lock().unwrap();
            EventRepo::set_state(db.conn(), "evt-1", EventState::Active, 40).unwrap();
        }
        let report = worker.drain(&discord, 50, 10).await.unwrap();
        assert_eq!(report.sent, 1);
        let sent = &discord.sent_dms()[0].message.content;
        assert!(sent.contains("<t:5000:f>"), "{sent}");
        assert!(!sent.contains("<t:1000:f>"), "{sent}");
        assert!(
            sent.contains("<t:12200:F>"),
            "the skip time follows the stored deadline: {sent}"
        );
    }

    // scenario: A held no-more-extensions prompt stays with its own turn
    #[tokio::test]
    async fn a_held_no_more_extensions_prompt_does_not_use_another_turn() {
        let delivery = PendingDelivery::NoMoreExtensions {
            user_id: "u-mira".to_string(),
            event_id: "evt-1".to_string(),
            assignment_id: "a0123456789abcdef".to_string(),
            content: "No more extensions for Mira's track. Send what you have before <t:1000:f>."
                .to_string(),
            file_ask: false,
        };
        let (db, store, _directory) = worker_with(&delivery);
        {
            let db = db.lock().unwrap();
            host_turn(&db);
            // A newer claimed turn for the same person exists before the
            // held prompt is sent. It must not make the prompt for turn A
            // look open.
            swap_db::ParticipantRepo::upsert(
                db.conn(),
                &swap_db::ParticipantRecord {
                    event_id: "evt-1".to_string(),
                    user_id: "u-seed-2".to_string(),
                    display_name: "Seed owner 2".to_string(),
                    role: swap_core::Role::Participant,
                    membership: swap_core::Membership::Active,
                    readiness: swap_core::Readiness::Ready,
                    timezone: "UTC".to_string(),
                    max_handoffs: 20,
                    created_at: 2,
                    updated_at: 2,
                },
            )
            .unwrap();
            swap_db::TrackRepo::insert(
                db.conn(),
                &swap_db::TrackRecord {
                    event_id: "evt-1".to_string(),
                    code: "S7F3B".to_string(),
                    owner_id: "u-seed-2".to_string(),
                    state: swap_core::TrackState::InCustody,
                    created_at: 2,
                },
            )
            .unwrap();
            EventRepo::set_state(db.conn(), "evt-1", EventState::Paused, 30).unwrap();
        }
        let discord = FakeDiscord::new();
        let worker = DeliveryWorker::new(db.clone(), store);
        let report = worker.drain(&discord, 40, 10).await.unwrap();
        assert_eq!(report.sent, 0, "the pause holds the prompt");
        {
            let db = db.lock().unwrap();
            // Turn A is submitted during the pause. Then a newer turn B is
            // claimed for the same person before the drain.
            assert!(AssignmentRepo::submit(db.conn(), "a0123456789abcdef", 45, 45, false).unwrap());
            swap_db::AssignmentRepo::insert(
                db.conn(),
                &swap_db::AssignmentRecord {
                    id: "a-turn-b".to_string(),
                    event_id: "evt-1".to_string(),
                    track_code: "S7F3B".to_string(),
                    participant_id: "u-mira".to_string(),
                    round: 2,
                    status: AssignmentStatus::Claimed,
                    offered_at: 2,
                    claimed_at: Some(2),
                    due_at: Some(2_000),
                    submitted_at: None,
                    created_at: 20,
                    updated_at: 20,
                    extension_secs: 0,
                    claim_deadline_at: Some(2_000),
                    late_by_host: false,
                },
            )
            .unwrap();
            EventRepo::set_state(db.conn(), "evt-1", EventState::Active, 50).unwrap();
        }
        let report = worker.drain(&discord, 60, 10).await.unwrap();
        assert_eq!(report.sent, 0, "the prompt for turn A is stale");
        assert_eq!(report.cancelled, 1);
        assert!(discord.sent_dms().is_empty());
    }

    // scenario: A queued title ask is dropped after the reveal
    #[tokio::test]
    async fn a_queued_title_ask_is_dropped_after_the_reveal() {
        let delivery = PendingDelivery::ActionPrompt {
            user_id: "u1".to_string(),
            event_id: "evt-1".to_string(),
            content: "Press Name the track before the reveal.".to_string(),
            action: PromptAction::Title {
                track_code: "a1".to_string(),
            },
            file_ask: false,
        };
        let (db, store, _directory) = worker_with(&delivery);
        {
            let db = db.lock().unwrap();
            EventRepo::set_state(db.conn(), "evt-1", EventState::Reveal, 20).unwrap();
        }
        let discord = FakeDiscord::new();
        let report = DeliveryWorker::new(db.clone(), store)
            .drain(&discord, 30, 10)
            .await
            .unwrap();
        assert_eq!(report.sent, 0, "the revealed event sends no title ask");
        assert_eq!(report.cancelled, 1);
        assert!(discord.sent_dms().is_empty());
    }

    #[tokio::test]
    async fn a_thread_retry_adds_the_member_and_repeats_the_notice() {
        use swap_db::FallbackThreadRepo;

        let first = dm("u1", "hello");
        let (db, store, _directory) = worker_with(&first);
        let discord = FakeDiscord::new();
        discord.close_dms(DiscordUserId::new("u1"));
        // The thread is created and the member is added, then the first send
        // fails. D-127: the thread must not be stored and the retry must add
        // the person and carry the notice again.
        discord.fail_next_channel_message(DiscordError::Transport("offline".to_string()));
        let worker = DeliveryWorker::new(db.clone(), store).with_fallback_channel("announcements");
        let report = worker.drain(&discord, 20, 10).await.unwrap();
        assert_eq!(report.retried, 1);
        {
            let db = db.lock().unwrap();
            assert!(!FallbackThreadRepo::exists(db.conn(), "evt-1", "u1").unwrap());
        }
        let report = worker.drain(&discord, 20 + 3_600, 10).await.unwrap();
        assert_eq!(report.sent, 1);
        assert_eq!(discord.created_threads().len(), 2);
        assert_eq!(discord.thread_members().len(), 2);
        let messages = discord.channel_messages();
        assert_eq!(messages.len(), 1);
        assert!(
            messages[0]
                .message
                .content
                .contains("direct messages are closed"),
            "{}",
            messages[0].message.content
        );
        let db = db.lock().unwrap();
        assert!(FallbackThreadRepo::exists(db.conn(), "evt-1", "u1").unwrap());
    }

    #[tokio::test]
    async fn the_first_dm_leaves_the_inbound_cursor_unseeded() {
        use swap_db::DmCursorRepo;

        let delivery = dm("u1", "hello");
        let (db, store, _directory) = worker_with(&delivery);
        let discord = FakeDiscord::new();
        let worker = DeliveryWorker::new(db.clone(), store);
        worker.drain(&discord, 20, 10).await.unwrap();
        let db = db.lock().unwrap();
        let cursor = DmCursorRepo::get(db.conn(), "u1").unwrap().unwrap();
        assert!(
            cursor.last_seen_message_id.is_none(),
            "the first outbound DM must not skip an unread seed"
        );
        assert!(cursor.last_sent_message_id.is_some());
    }

    // scenario: A crash before a send does not lose the effect
    #[tokio::test]
    async fn a_transport_outage_longer_than_ten_minutes_does_not_fail_rows() {
        let delivery = dm("u1", "hello");
        let (db, store, _directory) = worker_with(&delivery);
        let discord = FakeDiscord::new();
        let worker = DeliveryWorker::new(db.clone(), store);
        let mut now = 20;
        while now <= 20 + 11 * 60 {
            discord.fail_next_dm(DiscordError::Transport("offline".to_string()));
            let report = worker.drain(&discord, now, 10).await.unwrap();
            assert_eq!(report.failed, 0);
            now += 30;
        }
        assert_eq!(row(&db, &delivery, 10).status, "pending");
        // The first drain can use up the last queued failure.
        let _ = worker.drain(&discord, now + 3_600, 10).await.unwrap();
        let _ = worker.drain(&discord, now + 7_200, 10).await.unwrap();
        assert_eq!(row(&db, &delivery, 10).status, "sent");
        assert_eq!(discord.sent_dms().len(), 1);
    }

    // scenario: A stored fallback thread adds the member before its first use
    #[tokio::test]
    async fn an_archived_stored_thread_is_replaced_after_the_member_add() {
        use swap_db::FallbackThreadRepo;

        let delivery = dm("u1", "hello");
        let (db, store, _directory) = worker_with(&delivery);
        {
            let db = db.lock().unwrap();
            FallbackThreadRepo::insert(db.conn(), "evt-1", "u1", "thread-old", 10).unwrap();
        }
        let discord = FakeDiscord::new();
        discord.close_dms(DiscordUserId::new("u1"));
        discord.fail_next_member(DiscordError::Other("Discord API error 50083".to_string()));
        let worker = DeliveryWorker::new(db.clone(), store).with_fallback_channel("announcements");
        let report = worker.drain(&discord, 20, 10).await.unwrap();
        assert_eq!(report.sent, 1);
        assert_eq!(discord.created_threads().len(), 1, "a fresh thread");
        assert_eq!(discord.thread_members().len(), 1, "the member is added");
        assert_eq!(discord.channel_messages().len(), 1);
        let stored = FallbackThreadRepo::get(db.lock().unwrap().conn(), "evt-1", "u1")
            .unwrap()
            .unwrap();
        assert_ne!(stored.thread_id, "thread-old", "the fresh thread is stored");
        assert_eq!(
            stored.thread_id,
            discord.created_threads()[0].channel_id.0,
            "the stored thread is the one that got the member"
        );
    }

    #[tokio::test]
    async fn backoff_spaces_retries() {
        let delivery = dm("u1", "hello");
        let (db, store, _directory) = worker_with(&delivery);
        let discord = FakeDiscord::new();
        let worker = DeliveryWorker::new(db.clone(), store);
        let mut now = 20;
        let mut delays = Vec::new();
        for _ in 0..10 {
            discord.fail_next_dm(DiscordError::Transport("offline".to_string()));
            assert_eq!(worker.drain(&discord, now, 10).await.unwrap().retried, 1);
            let next = row(&db, &delivery, 10).next_attempt_at;
            delays.push(next - now);
            // A drain before the due time does not try the row.
            assert_eq!(
                worker.drain(&discord, next - 1, 10).await.unwrap(),
                DeliveryReport::default()
            );
            now = next;
        }
        assert!(delays[0] >= BACKOFF_BASE_SECS);
        assert!(delays[1] > delays[0]);
        assert!(delays[2] > delays[1]);
        assert!(
            delays
                .iter()
                .all(|delay| *delay <= BACKOFF_CAP_SECS * 6 / 5)
        );
        assert!(delays[9] >= BACKOFF_CAP_SECS);
        assert!(discord.sent_dms().is_empty());
    }

    // scenario: A crash before a send does not lose the effect
    #[tokio::test]
    async fn a_retry_reuses_the_nonce() {
        let delivery = dm("u1", "hello");
        let (db, store, _directory) = worker_with(&delivery);
        let discord = FakeDiscord::new();
        let worker = DeliveryWorker::new(db.clone(), store);
        discord.lose_next_response();
        assert_eq!(worker.drain(&discord, 20, 10).await.unwrap().retried, 1);
        let next = row(&db, &delivery, 10).next_attempt_at;
        assert_eq!(worker.drain(&discord, next, 10).await.unwrap().sent, 1);
        let sent = discord.sent_dms();
        assert_eq!(sent.len(), 1);
        let nonce = sent[0].message.nonce.clone().unwrap();
        assert!(nonce.len() <= 25);
        assert_eq!(row(&db, &delivery, 10).status, "sent");
    }

    // scenario: A crash before a send does not lose the effect
    // scenario: A crash after a send does not duplicate the message
    #[tokio::test]
    async fn an_accepted_send_without_mark_sent_is_not_redelivered() {
        let blob_dir = tempdir().unwrap();
        let store = BlobStore::new(blob_dir.path().join("blobs"));
        let blob = store.store(b"module bytes").unwrap();
        let delivery = PendingDelivery::File {
            user_id: "u1".to_string(),
            track_code: "SAAAA".to_string(),
            filename: "SAAAA.it".to_string(),
            sha256: blob.sha256,
            caption: "Track SAAAA".to_string(),
        };
        let db = database();
        enqueue_pending(db.conn(), "evt-1", &delivery, 10).unwrap();
        let db = Arc::new(Mutex::new(db));
        let discord = FakeDiscord::new();
        // Discord stores the file, but the worker never records the send.
        discord.lose_next_response();
        let first = DeliveryWorker::new(db.clone(), store.clone());
        let _ = first.drain(&discord, 20, 10).await.unwrap();
        drop(first);
        assert_eq!(discord.sent_files().len(), 1);
        let stopped = row(&db, &delivery, 10);
        assert_eq!(stopped.status, "pending");
        // A new worker after a restart a short time later sends again.
        assert!(stopped.next_attempt_at - 20 <= BACKOFF_BASE_SECS * 6 / 5);
        let second = DeliveryWorker::new(db.clone(), store);
        let report = second
            .drain(&discord, stopped.next_attempt_at, 10)
            .await
            .unwrap();
        assert_eq!(report.sent, 1);
        assert_eq!(discord.sent_files().len(), 1);
        assert_eq!(row(&db, &delivery, 10).status, "sent");
    }

    #[tokio::test]
    async fn fallback_reuses_the_thread_after_a_crash() {
        let delivery = dm("u1", "hello");
        let (db, store, _directory) = worker_with(&delivery);
        let discord = FakeDiscord::new();
        discord.close_dms(DiscordUserId::new("u1"));
        let worker =
            DeliveryWorker::new(db.clone(), store.clone()).with_fallback_channel("announcements");
        let report = worker.drain(&discord, 20, 10).await.unwrap();
        assert_eq!(report.sent, 1);
        assert_eq!(discord.created_threads().len(), 1);
        assert_eq!(discord.channel_messages().len(), 1);
        // The thread was stored after the successful first send, so a new
        // worker after a crash reuses it.
        {
            let db = db.lock().unwrap();
            enqueue_pending(db.conn(), "evt-1", &dm("u1", "again"), 21).unwrap();
        }
        let second = DeliveryWorker::new(db.clone(), store).with_fallback_channel("announcements");
        let report = second.drain(&discord, 30, 10).await.unwrap();
        assert_eq!(report.sent, 1);
        assert_eq!(discord.created_threads().len(), 1);
        assert_eq!(discord.channel_messages().len(), 2);
        assert_eq!(
            discord.thread_members().len(),
            2,
            "a stored thread ensures the member before each use"
        );
    }

    // scenario: A claim cancels the claim reminder
    #[tokio::test]
    async fn drain_skips_a_reminder_for_a_closed_offer() {
        let delivery = PendingDelivery::ClaimReminder {
            user_id: "u1".to_string(),
            event_id: "evt-1".to_string(),
            assignment_id: "a-claimed".to_string(),
            content: "Your offer ends soon.".to_string(),
            step: 0,
        };
        let (db, store, _directory) = worker_with(&delivery);
        let discord = FakeDiscord::new();
        let worker = DeliveryWorker::new(db.clone(), store);
        let report = worker.drain(&discord, 20, 10).await.unwrap();
        assert_eq!(report.cancelled, 1);
        assert!(discord.sent_dms().is_empty());
        assert_eq!(row(&db, &delivery, 10).status, "cancelled");
    }

    #[tokio::test]
    async fn a_failure_alert_is_durable() {
        let delivery = dm("u1", "hello");
        let (db, store, _directory) = worker_with(&delivery);
        let discord = FakeDiscord::new();
        let worker = DeliveryWorker::new(db.clone(), store).with_alert_channel("alerts");
        discord.fail_next_dm(DiscordError::DmClosed);
        discord.fail_next_thread(DiscordError::Transport("timeout".to_string()));
        let report = worker.drain(&discord, 20, 10).await.unwrap();
        assert_eq!(report.failed, 1);
        assert_eq!(row(&db, &delivery, 10).status, "failed");
        let alerts = DeliveryRepo::pending(db.lock().unwrap().conn(), 10).unwrap();
        assert_eq!(alerts.len(), 1);
        assert_eq!(alerts[0].kind, "host_alert");
        // The alert thread is down: the alert row stays and retries.
        assert_eq!(worker.drain(&discord, 21, 10).await.unwrap().retried, 1);
        assert!(discord.channel_messages().is_empty());
        let _ = worker
            .drain(&discord, 21 + BACKOFF_CAP_SECS * 2, 10)
            .await
            .unwrap();
        assert_eq!(discord.channel_messages().len(), 1);
        assert!(
            discord.channel_messages()[0]
                .message
                .content
                .contains("needs host attention")
        );
        assert_eq!(
            DeliveryRepo::count_pending(db.lock().unwrap().conn()).unwrap(),
            0
        );
    }

    #[tokio::test]
    async fn a_long_shutdown_does_not_fail_a_row_on_its_next_attempt() {
        let delivery = dm("u1", "hello");
        let (db, store, _directory) = worker_with(&delivery);
        let discord = FakeDiscord::new();
        let worker = DeliveryWorker::new(db.clone(), store);
        discord.fail_next_dm(DiscordError::Transport("offline".to_string()));
        assert_eq!(worker.drain(&discord, 20, 10).await.unwrap().retried, 1);
        let row_before = row(&db, &delivery, 10);
        assert_eq!((row_before.retry_since, row_before.attempts), (Some(20), 1));
        // The app was shut down for 30 hours. The network is not up yet.
        discord.fail_next_dm(DiscordError::Transport("offline".to_string()));
        let report = worker.drain(&discord, 20 + 30 * 3_600, 10).await.unwrap();
        assert_eq!(report.failed, 0);
        assert_eq!(row(&db, &delivery, 10).status, "pending");
    }
}

#[cfg(test)]
mod closed_card_edit_tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    use swap_discord::FakeDiscord;
    use tempfile::tempdir;

    // R7 participant S11: a restore closes the old card in place.
    // scenario: A closed card edits the stored card of the same turn
    #[tokio::test]
    async fn a_closed_card_edits_the_stored_card_of_the_same_turn() {
        let directory = tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let db = super::worker_alerts::database();
        let assignment = super::worker_alerts::host_turn(&db);
        AssignmentRepo::update_status(
            db.conn(),
            &assignment.id,
            swap_core::AssignmentStatus::Revoked,
            20,
        )
        .unwrap();
        MetaRepo::set(
            db.conn(),
            &track_card_meta_key("evt-1", "u-mira"),
            &card_meta_value(&assignment.id, "100"),
        )
        .unwrap();
        assert!(
            enqueue_turn_card(db.conn(), "evt-1", "u-mira", 20).unwrap(),
            "the closed card is queued"
        );
        let db = Arc::new(Mutex::new(db));
        let discord = FakeDiscord::new();
        DeliveryWorker::new(db, store)
            .drain(&discord, 30, 10)
            .await
            .unwrap();
        let edits = discord.edits();
        assert_eq!(edits.len(), 1, "the old card is edited once");
        assert_eq!(edits[0].message_id.0, "100");
        assert!(
            edits[0].message.content.contains("is no longer yours."),
            "{}",
            edits[0].message.content
        );
        assert!(edits[0].message.buttons.is_empty(), "no live buttons");
    }
}
