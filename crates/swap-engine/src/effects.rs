use serde::{Deserialize, Serialize};
use swap_discord::{
    DiscordChannelId, DiscordError, DiscordPort, DiscordUserId, MessageId, OutboundFile,
    OutboundMessage,
};

/// A side effect that the transport must deliver. The engine commits the state
/// change first, then the caller dispatches these effects. A crash between the
/// commit and the send must not duplicate the send; the dispatcher is
/// idempotent at the transport boundary in a later slice.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// A DM. `file_ask` is true only when the text asks the person to send a
    /// file; the private-thread copy then adds the @mention line (D-122).
    Dm {
        user_id: String,
        content: String,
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
    TrackFile {
        user_id: String,
        track_code: String,
        filename: String,
        bytes: Vec<u8>,
        caption: String,
    },
    Channel {
        channel_id: String,
        content: String,
    },
    /// A file in a public channel.
    ChannelFile {
        channel_id: String,
        filename: String,
        bytes: Vec<u8>,
        content: String,
    },
    HostAlert {
        key: String,
        content: String,
    },
    /// A reminder or a deadline prompt to a participant. The DM carries a
    /// Leave button (D-051) and the buttons of its action (D-086).
    Prompt {
        user_id: String,
        event_id: String,
        content: String,
        action: Option<PromptAction>,
        file_ask: bool,
    },
    /// The reveal DM: one per participant, with their credits and where the
    /// album is (MSW-224). The outbox key is stable per person and event, so
    /// a second publish or a restart never sends it twice.
    RevealDm {
        user_id: String,
        event_id: String,
        content: String,
    },
    /// The co-host invite (MSW-117). One DM with Accept and Decline. The
    /// invite expires in seven days, so the DM carries the time.
    CoHostInvite {
        user_id: String,
        event_id: String,
        expires_at: i64,
    },
    /// A claim reminder for an offer (MSW-086). The delivery worker drops it
    /// when the offer is no longer open. `step` is the reminder step: 0 for
    /// the one queue reminder, 50, 80 or 95 for the rounds-mode ladder.
    ClaimReminder {
        user_id: String,
        event_id: String,
        assignment_id: String,
        content: String,
        step: u8,
    },
    /// A no-more-extensions prompt that names its turn (R12), so the worker
    /// can rebuild or cancel that turn only.
    NoMoreExtensions {
        user_id: String,
        event_id: String,
        assignment_id: String,
        content: String,
        file_ask: bool,
    },
}

/// The buttons that a prompt carries besides Leave (D-086).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PromptAction {
    /// 1, 6, and 12 more hours for one turn and its current deadline.
    Extend { assignment_id: String, due_at: i64 },
    /// One "Name the track" button that opens the title modal. The field
    /// holds the title token: the person's turn (D-113). An older payload
    /// holds a track code, which the title button still reads.
    Title { track_code: String },
}

impl PromptAction {
    pub(crate) fn buttons(&self, event_id: &str) -> Vec<swap_discord::Button> {
        match self {
            Self::Extend {
                assignment_id,
                due_at,
            } => crate::preferences::extend_ask_buttons(event_id, assignment_id, *due_at),
            Self::Title { track_code } => crate::preferences::title_buttons(
                event_id,
                &[(track_code.clone(), crate::copy::TurnName::Round(0))],
            ),
        }
    }
}

/// The buttons of a prompt: its action, then Leave.
pub(crate) fn prompt_buttons(
    event_id: &str,
    action: Option<&PromptAction>,
) -> Vec<swap_discord::Button> {
    let mut buttons = action
        .map(|action| action.buttons(event_id))
        .unwrap_or_default();
    buttons.extend(crate::delivery::leave_button(event_id));
    buttons
}

/// Deliver every effect. Failures are returned per effect so the caller can
/// retry, alert the host, or use the private-thread fallback.
pub async fn dispatch(
    discord: &dyn DiscordPort,
    effects: &[Effect],
) -> Vec<Result<MessageId, DiscordError>> {
    let mut results = Vec::with_capacity(effects.len());
    for effect in effects {
        let result = match effect {
            Effect::Dm {
                user_id, content, ..
            } => {
                discord
                    .send_dm(
                        &DiscordUserId::new(user_id.clone()),
                        OutboundMessage {
                            selects: Vec::new(),
                            nonce: None,
                            buttons: Vec::new(),
                            content: content.clone(),
                        },
                    )
                    .await
            }
            Effect::Prompt {
                user_id,
                event_id,
                content,
                action,
                ..
            } => {
                discord
                    .send_dm(
                        &DiscordUserId::new(user_id.clone()),
                        OutboundMessage {
                            selects: Vec::new(),
                            nonce: None,
                            content: content.clone(),
                            buttons: prompt_buttons(event_id, action.as_ref()),
                        },
                    )
                    .await
            }
            Effect::NoMoreExtensions {
                user_id,
                event_id,
                content,
                ..
            } => {
                discord
                    .send_dm(
                        &DiscordUserId::new(user_id.clone()),
                        OutboundMessage {
                            selects: Vec::new(),
                            nonce: None,
                            content: content.clone(),
                            buttons: prompt_buttons(event_id, None),
                        },
                    )
                    .await
            }
            Effect::CoHostInvite {
                user_id,
                event_id,
                expires_at,
            } => {
                discord
                    .send_dm(
                        &DiscordUserId::new(user_id.clone()),
                        OutboundMessage {
                            selects: Vec::new(),
                            nonce: None,
                            content: crate::cohost::invite_text(*expires_at),
                            buttons: crate::cohost::invite_buttons(event_id),
                        },
                    )
                    .await
            }
            Effect::ClaimReminder {
                user_id,
                event_id,
                content,
                ..
            } => {
                discord
                    .send_dm(
                        &DiscordUserId::new(user_id.clone()),
                        OutboundMessage {
                            selects: Vec::new(),
                            nonce: None,
                            content: content.clone(),
                            buttons: crate::delivery::leave_button(event_id),
                        },
                    )
                    .await
            }
            Effect::RevealDm {
                user_id, content, ..
            } => {
                discord
                    .send_dm(
                        &DiscordUserId::new(user_id.clone()),
                        OutboundMessage {
                            selects: Vec::new(),
                            nonce: None,
                            content: content.clone(),
                            buttons: Vec::new(),
                        },
                    )
                    .await
            }
            Effect::Offer {
                user_id,
                event_id,
                assignment_id,
                due_at,
                ..
            } => {
                let content = crate::delivery::offer_content(*due_at);
                discord
                    .send_dm(
                        &DiscordUserId::new(user_id.clone()),
                        OutboundMessage {
                            selects: Vec::new(),
                            nonce: None,
                            content,
                            buttons: crate::delivery::offer_buttons(event_id, assignment_id),
                        },
                    )
                    .await
            }
            Effect::TrackFile {
                user_id,
                filename,
                bytes,
                caption,
                ..
            } => {
                discord
                    .send_file(
                        &DiscordUserId::new(user_id.clone()),
                        OutboundFile {
                            nonce: None,
                            buttons: Vec::new(),
                            filename: filename.clone(),
                            bytes: bytes.clone(),
                            caption: caption.clone(),
                        },
                    )
                    .await
            }
            Effect::Channel {
                channel_id,
                content,
            } => {
                discord
                    .send_channel_message(
                        &DiscordChannelId::new(channel_id.clone()),
                        OutboundMessage {
                            selects: Vec::new(),
                            nonce: None,
                            buttons: Vec::new(),
                            content: content.clone(),
                        },
                    )
                    .await
            }
            Effect::ChannelFile {
                channel_id,
                filename,
                bytes,
                content,
            } => {
                discord
                    .send_file_to_channel(
                        &DiscordChannelId::new(channel_id.clone()),
                        OutboundFile {
                            nonce: None,
                            buttons: Vec::new(),
                            filename: filename.clone(),
                            bytes: bytes.clone(),
                            caption: content.clone(),
                        },
                    )
                    .await
            }
            Effect::HostAlert { .. } => Err(DiscordError::Other(
                "host alerts must use the delivery worker".to_string(),
            )),
        };
        results.push(result);
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;
    use swap_discord::FakeDiscord;

    #[tokio::test]
    async fn every_effect_reaches_the_port() {
        let discord = FakeDiscord::new();
        let results = dispatch(
            &discord,
            &[
                Effect::Dm {
                    user_id: "u1".to_string(),
                    content: "hello".to_string(),
                    file_ask: false,
                },
                Effect::Offer {
                    user_id: "u1".to_string(),
                    event_id: "evt".to_string(),
                    assignment_id: "a1".to_string(),
                    track_code: "SAAAA".to_string(),
                    due_at: 2_000,
                    claim_window_secs: 86_400,
                },
                Effect::TrackFile {
                    user_id: "u1".to_string(),
                    track_code: "SAAAA".to_string(),
                    filename: "SAAAA.it".to_string(),
                    bytes: vec![1, 2, 3],
                    caption: "Track SAAAA".to_string(),
                },
                Effect::Channel {
                    channel_id: "c1".to_string(),
                    content: "Round 1 is open".to_string(),
                },
            ],
        )
        .await;
        assert_eq!(results.len(), 4);
        assert!(results.iter().all(Result::is_ok));
        assert_eq!(discord.sent_dms().len(), 2);
        assert_eq!(discord.sent_files().len(), 1);
        assert_eq!(discord.channel_messages().len(), 1);
        assert_eq!(discord.sent_files()[0].file.filename, "SAAAA.it");
        // The offer carries the same buttons as the production outbox path.
        let labels: Vec<String> = discord.sent_dms()[1]
            .message
            .buttons
            .iter()
            .map(|button| button.label.clone())
            .collect();
        assert_eq!(labels, ["Claim", "Skip", "What happens?", "Leave event"]);
    }
}
