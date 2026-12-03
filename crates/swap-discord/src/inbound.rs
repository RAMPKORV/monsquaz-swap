use std::collections::BTreeMap;
use std::fmt;

use crate::command::SlashCommand;
use crate::{CustomId, DiscordChannelId, DiscordGuildId, DiscordUserId, MessageId};

#[derive(Clone, PartialEq, Eq)]
pub struct DmAttachment {
    pub id: String,
    pub filename: String,
    pub size: u64,
    pub url: String,
}

impl DmAttachment {
    /// A direct link that a participant sent instead of an attachment
    /// (D-120). The size is unknown until the download; the fetcher caps it.
    pub fn link(url: &str) -> Self {
        Self {
            id: crate::link::LINK_ATTACHMENT_ID.to_string(),
            filename: crate::link::link_filename(url),
            size: 0,
            url: url.to_string(),
        }
    }

    /// True for a participant link, false for a Discord attachment.
    pub fn is_link(&self) -> bool {
        self.id == crate::link::LINK_ATTACHMENT_ID
    }
}

/// The short-lived interaction context needed to acknowledge an interaction.
/// The token is redacted in Debug output. `attachment_size_limit` is the
/// upload limit that the interaction payload named, when it named one.
#[derive(Clone, PartialEq, Eq)]
pub struct InteractionRef {
    pub id: String,
    token: String,
    attachment_size_limit: Option<u64>,
    /// The channel of the press. A host card checks it against the private
    /// host alert thread, which is the host check (MSW-281, D-086).
    channel_id: Option<String>,
}

impl InteractionRef {
    pub fn new(id: impl Into<String>, token: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            token: token.into(),
            attachment_size_limit: None,
            channel_id: None,
        }
    }

    pub fn with_channel_id(mut self, channel_id: impl Into<String>) -> Self {
        self.channel_id = Some(channel_id.into());
        self
    }

    /// The channel of the press, when the adapter knows it.
    pub fn channel_id(&self) -> Option<&str> {
        self.channel_id.as_deref()
    }

    pub fn with_attachment_size_limit(mut self, limit: u64) -> Self {
        self.attachment_size_limit = Some(limit);
        self
    }

    /// The raw token is available to the HTTP adapter only.
    pub fn token(&self) -> &str {
        &self.token
    }

    /// The upload limit that the interaction payload named.
    pub fn attachment_size_limit(&self) -> Option<u64> {
        self.attachment_size_limit
    }
}

impl fmt::Debug for InteractionRef {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("InteractionRef")
            .field("id", &self.id)
            .field("token", &"[redacted]")
            .finish()
    }
}

/// Normalized inbound event. The Twilight adapter produces this; the app
/// router consumes it. No Discord payload types cross this boundary.
#[derive(Clone, PartialEq, Eq)]
pub enum InboundEvent {
    SlashCommand {
        interaction: InteractionRef,
        user_id: DiscordUserId,
        guild_id: Option<DiscordGuildId>,
        /// The Discord display name of the author, or the user name.
        author_name: Option<String>,
        command: SlashCommand,
        options: BTreeMap<String, String>,
    },
    Button {
        interaction: InteractionRef,
        user_id: DiscordUserId,
        guild_id: Option<DiscordGuildId>,
        custom_id: CustomId,
    },
    /// A string select picked one or more values. The values arrive in the
    /// order that Discord lists them, the same as a button press otherwise.
    SelectMenu {
        interaction: InteractionRef,
        user_id: DiscordUserId,
        guild_id: Option<DiscordGuildId>,
        custom_id: CustomId,
        values: Vec<String>,
    },
    ModalSubmit {
        interaction: InteractionRef,
        user_id: DiscordUserId,
        guild_id: Option<DiscordGuildId>,
        custom_id: CustomId,
        fields: BTreeMap<String, String>,
    },
    DmAttachment {
        user_id: DiscordUserId,
        channel_id: DiscordChannelId,
        message_id: MessageId,
        author_name: Option<String>,
        /// The Discord user name of the author. `author_name` is the display
        /// name when the person has one, so the two can differ. The scrub
        /// guards both (D-108).
        author_handle: Option<String>,
        attachment: DmAttachment,
    },
    /// A file in the participant's private fallback thread. The engine maps
    /// the thread to the person and accepts the file only there.
    ThreadAttachment {
        user_id: DiscordUserId,
        channel_id: DiscordChannelId,
        message_id: MessageId,
        author_name: Option<String>,
        author_handle: Option<String>,
        attachment: DmAttachment,
    },
    /// A guild message with no visible file. Without the Message Content
    /// intent, Discord shows the bot a guild message's files only when the
    /// message mentions the bot (D-121). The engine answers once in a private
    /// fallback thread and ignores any other channel.
    ThreadMessage {
        user_id: DiscordUserId,
        channel_id: DiscordChannelId,
        message_id: MessageId,
    },
    /// A DM with text and no file and no single link (D-122). The engine
    /// sends one hint per person per day. The text itself is not kept.
    DmText {
        user_id: DiscordUserId,
        channel_id: DiscordChannelId,
        message_id: MessageId,
    },
    MemberJoin {
        user_id: DiscordUserId,
        guild_id: DiscordGuildId,
    },
}

impl fmt::Debug for DmAttachment {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DmAttachment")
            .field("id", &self.id)
            .field("size", &self.size)
            .field("filename", &"[redacted]")
            .field("url", &"[redacted]")
            .finish()
    }
}

impl fmt::Debug for InboundEvent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SlashCommand {
                interaction,
                user_id,
                guild_id,
                author_name,
                command,
                options,
            } => formatter
                .debug_struct("SlashCommand")
                .field("interaction", interaction)
                .field("user_id", user_id)
                .field("guild_id", guild_id)
                .field("author_name", &author_name.as_ref().map(|_| "[redacted]"))
                .field("command", command)
                .field("option_count", &options.len())
                .finish(),
            Self::Button {
                interaction,
                user_id,
                guild_id,
                custom_id,
            } => formatter
                .debug_struct("Button")
                .field("interaction", interaction)
                .field("user_id", user_id)
                .field("guild_id", guild_id)
                .field("event_id", &custom_id.event_id())
                .field("action", &custom_id.action())
                .finish(),
            Self::SelectMenu {
                interaction,
                user_id,
                guild_id,
                custom_id,
                values,
            } => formatter
                .debug_struct("SelectMenu")
                .field("interaction", interaction)
                .field("user_id", user_id)
                .field("guild_id", guild_id)
                .field("event_id", &custom_id.event_id())
                .field("action", &custom_id.action())
                .field("value_count", &values.len())
                .finish(),
            Self::ModalSubmit {
                interaction,
                user_id,
                guild_id,
                custom_id,
                fields,
            } => formatter
                .debug_struct("ModalSubmit")
                .field("interaction", interaction)
                .field("user_id", user_id)
                .field("guild_id", guild_id)
                .field("event_id", &custom_id.event_id())
                .field("action", &custom_id.action())
                .field("field_count", &fields.len())
                .finish(),
            Self::DmAttachment {
                user_id,
                channel_id,
                message_id,
                author_name,
                author_handle,
                attachment,
            }
            | Self::ThreadAttachment {
                user_id,
                channel_id,
                message_id,
                author_name,
                author_handle,
                attachment,
            } => formatter
                .debug_struct("DmAttachment")
                .field("user_id", user_id)
                .field("channel_id", channel_id)
                .field("message_id", message_id)
                .field("author_name", author_name)
                .field("author_handle", author_handle)
                .field("attachment", attachment)
                .finish(),
            Self::ThreadMessage {
                user_id,
                channel_id,
                message_id,
            } => formatter
                .debug_struct("ThreadMessage")
                .field("user_id", user_id)
                .field("channel_id", channel_id)
                .field("message_id", message_id)
                .finish(),
            Self::DmText {
                user_id,
                channel_id,
                message_id,
            } => formatter
                .debug_struct("DmText")
                .field("user_id", user_id)
                .field("channel_id", channel_id)
                .field("message_id", message_id)
                .finish(),
            Self::MemberJoin { user_id, guild_id } => formatter
                .debug_struct("MemberJoin")
                .field("user_id", user_id)
                .field("guild_id", guild_id)
                .finish(),
        }
    }
}

impl InboundEvent {
    pub fn user_id(&self) -> &DiscordUserId {
        match self {
            Self::SlashCommand { user_id, .. }
            | Self::Button { user_id, .. }
            | Self::SelectMenu { user_id, .. }
            | Self::ModalSubmit { user_id, .. }
            | Self::DmAttachment { user_id, .. }
            | Self::ThreadAttachment { user_id, .. }
            | Self::ThreadMessage { user_id, .. }
            | Self::DmText { user_id, .. }
            | Self::MemberJoin { user_id, .. } => user_id,
        }
    }

    pub fn guild_id(&self) -> Option<&DiscordGuildId> {
        match self {
            Self::SlashCommand { guild_id, .. }
            | Self::Button { guild_id, .. }
            | Self::SelectMenu { guild_id, .. }
            | Self::ModalSubmit { guild_id, .. } => guild_id.as_ref(),
            Self::MemberJoin { guild_id, .. } => Some(guild_id),
            Self::DmAttachment { .. }
            | Self::ThreadAttachment { .. }
            | Self::ThreadMessage { .. }
            | Self::DmText { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Action;

    #[test]
    fn interaction_debug_output_redacts_the_token() {
        let interaction = InteractionRef::new("i1", "secret-token");
        let debug = format!("{interaction:?}");
        assert!(debug.contains("[redacted]"));
        assert!(!debug.contains("secret-token"));
    }

    #[test]
    fn event_debug_output_redacts_user_content() {
        let mut options = BTreeMap::new();
        options.insert("title".to_string(), "secret title".to_string());
        let event = InboundEvent::SlashCommand {
            interaction: InteractionRef::new("i1", "super-secret"),
            user_id: DiscordUserId::new("u1"),
            guild_id: None,
            author_name: None,
            command: SlashCommand::Title,
            options,
        };
        let debug = format!("{event:?}");
        assert!(debug.contains("[redacted]"));
        assert!(!debug.contains("secret title"));
        assert!(!debug.contains("super-secret"));

        let attachment = DmAttachment {
            id: "a1".to_string(),
            filename: "secret.it".to_string(),
            size: 12,
            url: "https://cdn.example/secret".to_string(),
        };
        let debug = format!("{attachment:?}");
        assert!(debug.contains("[redacted]"));
        assert!(!debug.contains("secret.it"));
        assert!(!debug.contains("cdn.example"));
    }

    #[test]
    fn the_actor_is_available_for_every_event() {
        let user = DiscordUserId::new("u1");
        let event = InboundEvent::Button {
            interaction: InteractionRef::new("i1", "token"),
            user_id: user.clone(),
            guild_id: Some(DiscordGuildId::new("g1")),
            custom_id: CustomId::new("evt-1", Action::Claim, None).unwrap(),
        };
        assert_eq!(event.user_id(), &user);
        assert_eq!(event.guild_id(), Some(&DiscordGuildId::new("g1")));
    }
}
