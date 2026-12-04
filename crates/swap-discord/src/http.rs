//! Live Discord REST adapter for `DiscordPort`.
//!
//! The adapter holds the token in the HTTP client only. Every method resolves
//! the direct-message channel first, because Discord identifies a DM by the
//! channel, not by the recipient.

use async_trait::async_trait;
use twilight_http::api_error::ApiError;
use twilight_http::client::Client;
use twilight_http::error::ErrorType;
use twilight_model::channel::ChannelType;
use twilight_model::channel::message::AllowedMentions;
use twilight_model::channel::message::Message;
use twilight_model::channel::message::MessageType;
use twilight_model::http::attachment::Attachment as DiscordAttachment;
use twilight_model::id::Id;
use twilight_model::id::marker::{ChannelMarker, MessageMarker, UserMarker};

use twilight_model::channel::message::MessageFlags;
use twilight_model::channel::message::component::{
    ActionRow, Button as DiscordButton, ButtonStyle as DiscordButtonStyle, Component, Label,
    SelectMenu as DiscordSelectMenu, SelectMenuOption as DiscordSelectOption,
    SelectMenuType as DiscordSelectMenuType, TextInput, TextInputStyle,
};
use twilight_model::http::interaction::{
    InteractionResponse, InteractionResponseData, InteractionResponseType,
};
use twilight_model::id::marker::ApplicationMarker;

use crate::inbound::{DmAttachment, InteractionRef};
use crate::port::{
    AttachmentError, AttachmentFetcher, Button, ButtonStyle, ChannelMessage, DiscordError,
    DiscordPort, InboundDm, InteractionReply, ModalRequest, OutboundFile, OutboundMessage,
    OwnHistory, SelectMenu, ThreadHistory,
};

/// A safety stop for one history read: 500 pages of 100 messages. A read
/// that stops here reports `complete: false`, and the restore check waits.
const OWN_HISTORY_PAGES: usize = 500;
/// How long one Discord HTTP request may take.
const REQUEST_TIMEOUT_SECS: u64 = 30;
use crate::setup::validate_bot_token_shape;
use crate::{DiscordChannelId, DiscordUserId, MessageId};

/// Discord REST adapter for participant delivery and DM recovery.
pub struct HttpDiscordPort {
    http: Client,
    /// The upload limit that this server reports (D-106).
    upload_limit: u64,
}

impl HttpDiscordPort {
    pub fn new(token: &str) -> Result<Self, DiscordError> {
        validate_bot_token_shape(token).map_err(|error| DiscordError::Other(error.to_string()))?;
        Ok(Self {
            http: Client::new(token.trim().to_string()),
            upload_limit: crate::UPLOAD_LIMIT_BYTES,
        })
    }

    /// Report a server upload limit other than the standard 10 MiB, as on a
    /// boosted server (D-106).
    pub fn with_upload_limit(mut self, limit: u64) -> Self {
        self.upload_limit = limit;
        self
    }

    /// Build a port that sends requests through a local Discord API mock.
    /// The host is `host:port`; the connection uses HTTP. This is a test hook
    /// and is not part of the production API.
    #[cfg(feature = "test-proxy")]
    pub fn with_proxy(token: &str, host: impl Into<String>) -> Result<Self, DiscordError> {
        validate_bot_token_shape(token).map_err(|error| DiscordError::Other(error.to_string()))?;
        let http = Client::builder()
            .token(token.trim().to_string())
            .proxy(host.into(), true)
            .ratelimiter(None)
            .build();
        Ok(Self {
            http,
            upload_limit: crate::UPLOAD_LIMIT_BYTES,
        })
    }

    async fn open_dm(&self, user_id: &DiscordUserId) -> Result<Id<ChannelMarker>, DiscordError> {
        let user = parse_id::<UserMarker>(&user_id.0)?;
        let channel = self
            .http
            .create_private_channel(user)
            .await
            .map_err(map_http_error)?
            .model()
            .await
            .map_err(map_body_error)?;
        Ok(channel.id)
    }

    async fn send_message(
        &self,
        channel: Id<ChannelMarker>,
        message: &OutboundMessage,
    ) -> Result<MessageId, DiscordError> {
        let allowed = AllowedMentions::default();
        let components = components(&message.buttons, &message.selects);
        let payload = match &message.nonce {
            Some(nonce) => nonce_payload(&message.content, &components, nonce, None)?,
            None => Vec::new(),
        };
        let mut request = self
            .http
            .create_message(channel)
            .content(&message.content)
            .allowed_mentions(Some(&allowed));
        if !components.is_empty() {
            request = request.components(&components);
        }
        if !payload.is_empty() {
            request = request.payload_json(&payload);
        }
        let sent = request
            .await
            .map_err(map_http_error)?
            .model()
            .await
            .map_err(map_body_error)?;
        Ok(MessageId::new(sent.id.get().to_string()))
    }

    async fn send_attachment(
        &self,
        channel: Id<ChannelMarker>,
        file: OutboundFile,
    ) -> Result<MessageId, DiscordError> {
        let filename = safe_filename(&file.filename);
        let attachment = DiscordAttachment {
            file: file.bytes,
            filename: filename.to_string(),
            id: 0,
            description: None,
            duration_secs: None,
            is_spoiler: None,
            title: None,
            waveform: None,
        };
        let components = components(&file.buttons, &[]);
        let payload = match &file.nonce {
            Some(nonce) => nonce_payload(&file.caption, &components, nonce, Some(filename))?,
            None => Vec::new(),
        };
        let mut message = self.http.create_message(channel);
        if !file.caption.trim().is_empty() {
            message = message.content(&file.caption);
        }
        if !components.is_empty() {
            message = message.components(&components);
        }
        if !payload.is_empty() {
            message = message.payload_json(&payload);
        }
        let sent = message
            .attachments(std::slice::from_ref(&attachment))
            .await
            .map_err(map_http_error)?
            .model()
            .await
            .map_err(map_body_error)?;
        Ok(MessageId::new(sent.id.get().to_string()))
    }

    async fn bot_user_id(&self) -> Result<Id<UserMarker>, DiscordError> {
        Ok(self
            .http
            .current_user()
            .await
            .map_err(map_http_error)?
            .model()
            .await
            .map_err(map_body_error)?
            .id)
    }

    /// The bot's own messages in one channel, oldest first, back to `since`.
    /// It pages newest first until a message is older than `since` or the
    /// channel has no older message.
    async fn own_history(
        &self,
        channel: Id<ChannelMarker>,
        me: Id<UserMarker>,
        since: i64,
    ) -> Result<OwnHistory, DiscordError> {
        let mut before = None;
        let mut own = Vec::new();
        let mut complete = false;
        for _ in 0..OWN_HISTORY_PAGES {
            let response = match before {
                Some(message_id) => {
                    self.http
                        .channel_messages(channel)
                        .before(message_id)
                        .limit(100)
                        .await
                }
                None => self.http.channel_messages(channel).limit(100).await,
            }
            .map_err(map_http_error)?;
            let page = response.models().await.map_err(map_body_error)?;
            let full_page = page.len() == 100;
            before = page.iter().map(|message| message.id).min();
            let reached = page
                .iter()
                .any(|message| message.timestamp.as_secs() < since);
            own.extend(page.into_iter().filter(|message| message.author.id == me));
            if reached || !full_page || before.is_none() {
                complete = true;
                break;
            }
        }
        own.sort_by_key(|message| message.id.get());
        Ok(OwnHistory {
            messages: own
                .into_iter()
                .map(|message| ChannelMessage {
                    message_id: MessageId::new(message.id.get().to_string()),
                    custom_ids: component_custom_ids(&message.components),
                    content: message.content,
                })
                .collect(),
            complete,
        })
    }

    fn map_message(message: Message) -> InboundDm {
        InboundDm {
            message_id: MessageId::new(message.id.get().to_string()),
            author_id: Some(DiscordUserId::new(message.author.id.get().to_string())),
            content: message.content,
            attachments: message
                .attachments
                .into_iter()
                .map(|attachment| DmAttachment {
                    id: attachment.id.get().to_string(),
                    filename: attachment.filename,
                    size: attachment.size,
                    url: attachment.url,
                })
                .collect(),
        }
    }
}

#[async_trait]
impl DiscordPort for HttpDiscordPort {
    async fn send_dm(
        &self,
        user_id: &DiscordUserId,
        message: OutboundMessage,
    ) -> Result<MessageId, DiscordError> {
        let channel = self.open_dm(user_id).await?;
        self.send_message(channel, &message).await
    }

    async fn send_file(
        &self,
        user_id: &DiscordUserId,
        file: OutboundFile,
    ) -> Result<MessageId, DiscordError> {
        let channel = self.open_dm(user_id).await?;
        self.send_attachment(channel, file).await
    }

    fn upload_limit(&self) -> u64 {
        self.upload_limit
    }

    async fn edit_dm(
        &self,
        user_id: &DiscordUserId,
        message_id: &MessageId,
        message: OutboundMessage,
    ) -> Result<(), DiscordError> {
        let channel = self.open_dm(user_id).await?;
        let message_id = parse_id::<MessageMarker>(&message_id.0)?;
        let components = components(&message.buttons, &message.selects);
        self.http
            .update_message(channel, message_id)
            .content(Some(&message.content))
            .components(Some(&components))
            .await
            .map_err(map_http_error)?;
        Ok(())
    }

    async fn edit_channel_message(
        &self,
        channel_id: &DiscordChannelId,
        message_id: &MessageId,
        message: OutboundMessage,
    ) -> Result<(), DiscordError> {
        let channel = parse_id::<ChannelMarker>(&channel_id.0)?;
        let message_id = parse_id::<MessageMarker>(&message_id.0)?;
        let components = components(&message.buttons, &message.selects);
        self.http
            .update_message(channel, message_id)
            .content(Some(&message.content))
            .components(Some(&components))
            .await
            .map_err(map_http_error)?;
        Ok(())
    }

    async fn send_channel_message(
        &self,
        channel_id: &DiscordChannelId,
        message: OutboundMessage,
    ) -> Result<MessageId, DiscordError> {
        let channel = parse_id::<ChannelMarker>(&channel_id.0)?;
        self.send_message(channel, &message).await
    }

    async fn create_private_thread(
        &self,
        channel_id: &DiscordChannelId,
        name: &str,
    ) -> Result<DiscordChannelId, DiscordError> {
        let channel = parse_id::<ChannelMarker>(&channel_id.0)?;
        let thread = self
            .http
            .create_thread(channel, name, ChannelType::PrivateThread)
            .await
            .map_err(map_http_error)?
            .model()
            .await
            .map_err(map_body_error)?;
        Ok(DiscordChannelId::new(thread.id.get().to_string()))
    }

    async fn add_thread_member(
        &self,
        thread_id: &DiscordChannelId,
        user_id: &DiscordUserId,
    ) -> Result<(), DiscordError> {
        let thread = parse_id::<ChannelMarker>(&thread_id.0)?;
        let user = parse_id::<UserMarker>(&user_id.0)?;
        self.http
            .add_thread_member(thread, user)
            .await
            .map_err(map_http_error)?;
        Ok(())
    }

    async fn send_file_to_channel(
        &self,
        channel_id: &DiscordChannelId,
        file: OutboundFile,
    ) -> Result<MessageId, DiscordError> {
        let channel = parse_id::<ChannelMarker>(&channel_id.0)?;
        self.send_attachment(channel, file).await
    }

    async fn fetch_dm_after(
        &self,
        user_id: &DiscordUserId,
        after: Option<&MessageId>,
    ) -> Result<Vec<InboundDm>, DiscordError> {
        let channel = self.open_dm(user_id).await?;
        let mut cursor = match after {
            Some(message_id) => Some(parse_id::<MessageMarker>(&message_id.0)?),
            None => None,
        };
        let mut messages = Vec::new();
        // Recover at most 1000 messages after the cursor. The caller records a
        // cursor on every successful delivery, so a normal outage is smaller.
        for _ in 0..10 {
            let response = match cursor {
                Some(message_id) => {
                    self.http
                        .channel_messages(channel)
                        .after(message_id)
                        .limit(100)
                        .await
                }
                None => self.http.channel_messages(channel).limit(100).await,
            }
            .map_err(map_http_error)?;
            let page = response.models().await.map_err(map_body_error)?;
            let full_page = page.len() == 100;
            let next = page.iter().map(|message| message.id).max();
            messages.extend(page);
            if !full_page {
                break;
            }
            match next {
                Some(message_id) if Some(message_id) != cursor => cursor = Some(message_id),
                _ => break,
            }
        }
        messages.sort_by_key(|message| message.id.get());
        Ok(messages
            .into_iter()
            .filter(|message| {
                !message.author.bot
                    && matches!(message.kind, MessageType::Regular | MessageType::Reply)
            })
            .map(Self::map_message)
            .collect())
    }

    async fn fetch_channel_after(
        &self,
        channel_id: &DiscordChannelId,
        after: Option<&MessageId>,
    ) -> Result<Vec<InboundDm>, DiscordError> {
        let channel = parse_id::<ChannelMarker>(&channel_id.0)?;
        let mut cursor = match after {
            Some(message_id) => Some(parse_id::<MessageMarker>(&message_id.0)?),
            None => None,
        };
        let mut messages = Vec::new();
        for _ in 0..10 {
            let response = match cursor {
                Some(message_id) => {
                    self.http
                        .channel_messages(channel)
                        .after(message_id)
                        .limit(100)
                        .await
                }
                None => self.http.channel_messages(channel).limit(100).await,
            }
            .map_err(map_http_error)?;
            let page = response.models().await.map_err(map_body_error)?;
            let full_page = page.len() == 100;
            let next = page.iter().map(|message| message.id).max();
            messages.extend(page);
            if !full_page {
                break;
            }
            match next {
                Some(message_id) if Some(message_id) != cursor => cursor = Some(message_id),
                _ => break,
            }
        }
        messages.sort_by_key(|message| message.id.get());
        Ok(messages
            .into_iter()
            .filter(|message| {
                !message.author.bot
                    && matches!(message.kind, MessageType::Regular | MessageType::Reply)
            })
            .map(Self::map_message)
            .collect())
    }

    async fn fetch_own_channel_messages(
        &self,
        channel_id: &DiscordChannelId,
        limit: usize,
    ) -> Result<Vec<ChannelMessage>, DiscordError> {
        let channel = parse_id::<ChannelMarker>(&channel_id.0)?;
        let me = self
            .http
            .current_user()
            .await
            .map_err(map_http_error)?
            .model()
            .await
            .map_err(map_body_error)?
            .id;
        let mut before = None;
        let mut seen = 0;
        let mut own = Vec::new();
        while seen < limit {
            let page_size = (limit - seen).min(100) as u16;
            let response = match before {
                Some(message_id) => {
                    self.http
                        .channel_messages(channel)
                        .before(message_id)
                        .limit(page_size)
                        .await
                }
                None => self.http.channel_messages(channel).limit(page_size).await,
            }
            .map_err(map_http_error)?;
            let page = response.models().await.map_err(map_body_error)?;
            seen += page.len();
            let full_page = page.len() == usize::from(page_size);
            before = page.iter().map(|message| message.id).min();
            own.extend(
                page.into_iter()
                    .filter(|message| message.author.id == me)
                    .map(|message| ChannelMessage {
                        message_id: MessageId::new(message.id.get().to_string()),
                        custom_ids: component_custom_ids(&message.components),
                        content: message.content,
                    }),
            );
            if !full_page || before.is_none() {
                break;
            }
        }
        Ok(own)
    }

    async fn current_user_id(&self) -> Result<DiscordUserId, DiscordError> {
        Ok(DiscordUserId::new(
            self.bot_user_id().await?.get().to_string(),
        ))
    }

    async fn fetch_own_dms(
        &self,
        user_id: &DiscordUserId,
        since: i64,
    ) -> Result<OwnHistory, DiscordError> {
        let channel = self.open_dm(user_id).await?;
        let me = self.bot_user_id().await?;
        self.own_history(channel, me, since).await
    }

    async fn fetch_own_channel_history(
        &self,
        channel_id: &DiscordChannelId,
        since: i64,
    ) -> Result<OwnHistory, DiscordError> {
        let channel = parse_id::<ChannelMarker>(&channel_id.0)?;
        let me = self.bot_user_id().await?;
        self.own_history(channel, me, since).await
    }

    async fn fetch_own_threads(
        &self,
        channel_id: &DiscordChannelId,
        since: i64,
    ) -> Result<Vec<ThreadHistory>, DiscordError> {
        let parent = parse_id::<ChannelMarker>(&channel_id.0)?;
        let me = self.bot_user_id().await?;
        let guild = self
            .http
            .channel(parent)
            .await
            .map_err(map_http_error)?
            .model()
            .await
            .map_err(map_body_error)?
            .guild_id
            .ok_or(DiscordError::MissingAccess)?;
        let mut threads = self
            .http
            .active_threads(guild)
            .await
            .map_err(map_http_error)?
            .model()
            .await
            .map_err(map_body_error)?
            .threads;
        // The bot made every fallback thread, so it is a member of each.
        let mut before = None;
        loop {
            let request = self.http.joined_private_archived_threads(parent).limit(100);
            let request = match before {
                Some(thread) => request.before(thread),
                None => request,
            };
            let listing = request
                .await
                .map_err(map_http_error)?
                .model()
                .await
                .map_err(map_body_error)?;
            before = listing.threads.iter().map(|thread| thread.id).min();
            let more = listing.has_more == Some(true) && before.is_some();
            threads.extend(listing.threads);
            if !more {
                break;
            }
        }
        let mut histories = Vec::new();
        for thread in threads {
            if thread.parent_id != Some(parent)
                || thread.kind != ChannelType::PrivateThread
                || thread.owner_id.is_some_and(|owner| owner != me)
            {
                continue;
            }
            let members = self
                .http
                .thread_members(thread.id)
                .await
                .map_err(map_http_error)?
                .models()
                .await
                .map_err(map_body_error)?
                .into_iter()
                .filter_map(|member| member.user_id)
                .filter(|user| *user != me)
                .map(|user| DiscordUserId::new(user.get().to_string()))
                .collect();
            histories.push(ThreadHistory {
                thread_id: DiscordChannelId::new(thread.id.get().to_string()),
                members,
                history: self.own_history(thread.id, me, since).await?,
            });
        }
        Ok(histories)
    }

    async fn pin_channel_message(
        &self,
        channel_id: &DiscordChannelId,
        message_id: &MessageId,
    ) -> Result<(), DiscordError> {
        let channel = parse_id::<ChannelMarker>(&channel_id.0)?;
        let message_id = parse_id::<MessageMarker>(&message_id.0)?;
        self.http
            .create_pin(channel, message_id)
            .await
            .map_err(map_http_error)?;
        Ok(())
    }

    async fn reply_ephemeral(
        &self,
        interaction: &InteractionRef,
        reply: InteractionReply,
    ) -> Result<(), DiscordError> {
        let interaction_id = parse_id(&interaction.id)?;
        let components = components(&reply.buttons, &[]);
        let response = InteractionResponse {
            kind: InteractionResponseType::ChannelMessageWithSource,
            data: Some(InteractionResponseData {
                allowed_mentions: Some(AllowedMentions::default()),
                components: (!components.is_empty()).then_some(components),
                content: Some(reply.content),
                flags: Some(MessageFlags::EPHEMERAL),
                ..InteractionResponseData::default()
            }),
        };
        // The callback route does not use the application id. Twilight still
        // needs one to build the interaction client, so the adapter passes a
        // placeholder instead of an extra request.
        let application = Id::<ApplicationMarker>::new(1);
        self.http
            .interaction(application)
            .create_response(interaction_id, interaction.token(), &response)
            .await
            .map_err(map_http_error)?;
        Ok(())
    }

    async fn reply_message(
        &self,
        interaction: &InteractionRef,
        reply: InteractionReply,
    ) -> Result<(), DiscordError> {
        let interaction_id = parse_id(&interaction.id)?;
        let components = components(&reply.buttons, &reply.selects);
        let response = InteractionResponse {
            kind: InteractionResponseType::ChannelMessageWithSource,
            data: Some(InteractionResponseData {
                allowed_mentions: Some(AllowedMentions::default()),
                components: (!components.is_empty()).then_some(components),
                content: Some(reply.content),
                ..InteractionResponseData::default()
            }),
        };
        let application = Id::<ApplicationMarker>::new(1);
        self.http
            .interaction(application)
            .create_response(interaction_id, interaction.token(), &response)
            .await
            .map_err(map_http_error)?;
        Ok(())
    }

    async fn show_modal(
        &self,
        interaction: &InteractionRef,
        modal: ModalRequest,
    ) -> Result<(), DiscordError> {
        let interaction_id = parse_id(&interaction.id)?;
        #[allow(deprecated)]
        let input = TextInput {
            custom_id: modal.field_id,
            id: None,
            label: None,
            max_length: Some(modal.max_length),
            min_length: Some(u16::from(modal.required)),
            placeholder: modal.numeric.then(|| "A whole number".to_string()),
            required: Some(modal.required),
            style: TextInputStyle::Short,
            value: modal.value,
        };
        let response = InteractionResponse {
            kind: InteractionResponseType::Modal,
            data: Some(InteractionResponseData {
                custom_id: Some(modal.custom_id),
                title: Some(modal.title),
                components: Some(vec![Component::Label(Label {
                    component: Box::new(Component::TextInput(input)),
                    description: None,
                    id: None,
                    label: modal.label,
                })]),
                ..InteractionResponseData::default()
            }),
        };
        let application = Id::<ApplicationMarker>::new(1);
        self.http
            .interaction(application)
            .create_response(interaction_id, interaction.token(), &response)
            .await
            .map_err(map_http_error)?;
        Ok(())
    }

    async fn update_interaction_message(
        &self,
        interaction: &InteractionRef,
        message: OutboundMessage,
    ) -> Result<(), DiscordError> {
        let interaction_id = parse_id(&interaction.id)?;
        let components = components(&message.buttons, &message.selects);
        let response = InteractionResponse {
            kind: InteractionResponseType::UpdateMessage,
            data: Some(InteractionResponseData {
                allowed_mentions: Some(AllowedMentions::default()),
                components: Some(components),
                content: Some(message.content),
                ..InteractionResponseData::default()
            }),
        };
        let application = Id::<ApplicationMarker>::new(1);
        self.http
            .interaction(application)
            .create_response(interaction_id, interaction.token(), &response)
            .await
            .map_err(map_http_error)?;
        Ok(())
    }
}

/// The create-message body with `nonce` and `enforce_nonce`. Twilight 0.18
/// has no `enforce_nonce` setter, so the body goes in as `payload_json`, and
/// Twilight then ignores its own fields except the attachment files.
fn nonce_payload(
    content: &str,
    components: &[Component],
    nonce: &str,
    filename: Option<&str>,
) -> Result<Vec<u8>, DiscordError> {
    let mut body = serde_json::json!({
        "allowed_mentions": AllowedMentions::default(),
        "nonce": nonce,
        "enforce_nonce": true,
    });
    if !content.trim().is_empty() {
        body["content"] = content.into();
    }
    if !components.is_empty() {
        body["components"] = serde_json::to_value(components)
            .map_err(|error| DiscordError::Other(error.to_string()))?;
    }
    if let Some(filename) = filename {
        body["attachments"] = serde_json::json!([{ "id": 0, "filename": filename }]);
    }
    serde_json::to_vec(&body).map_err(|error| DiscordError::Other(error.to_string()))
}

/// Put the buttons in action rows of five. Discord allows five rows.
fn components(buttons: &[Button], selects: &[SelectMenu]) -> Vec<Component> {
    let mut rows: Vec<Component> = buttons
        .chunks(5)
        .take(5)
        .map(|row| {
            Component::ActionRow(ActionRow {
                id: None,
                components: row
                    .iter()
                    .map(|button| {
                        Component::Button(DiscordButton {
                            custom_id: Some(button.custom_id.clone()),
                            disabled: false,
                            emoji: None,
                            id: None,
                            label: Some(button.label.clone()),
                            sku_id: None,
                            style: match button.style {
                                ButtonStyle::Primary => DiscordButtonStyle::Primary,
                                ButtonStyle::Secondary => DiscordButtonStyle::Secondary,
                                ButtonStyle::Danger => DiscordButtonStyle::Danger,
                            },
                            url: None,
                        })
                    })
                    .collect(),
            })
        })
        .collect();
    // A select takes a whole row and holds at most 25 options.
    for select in selects.iter().take(5_usize.saturating_sub(rows.len())) {
        rows.push(Component::ActionRow(ActionRow {
            id: None,
            components: vec![Component::SelectMenu(DiscordSelectMenu {
                channel_types: None,
                custom_id: select.custom_id.clone(),
                default_values: None,
                disabled: false,
                id: None,
                kind: DiscordSelectMenuType::Text,
                max_values: Some(1),
                min_values: Some(1),
                options: Some(
                    select
                        .options
                        .iter()
                        .take(25)
                        .map(|option| DiscordSelectOption {
                            default: false,
                            description: None,
                            emoji: None,
                            label: option.label.clone(),
                            value: option.value.clone(),
                        })
                        .collect(),
                ),
                placeholder: (!select.placeholder.is_empty()).then(|| select.placeholder.clone()),
                required: None,
            })],
        }));
    }
    rows
}

fn parse_id<M>(value: &str) -> Result<Id<M>, DiscordError> {
    value
        .parse::<u64>()
        .map(Id::new)
        .map_err(|_| DiscordError::Transport("Discord id is not a snowflake".to_string()))
}

fn safe_filename(value: &str) -> &str {
    let name = value.rsplit(['/', '\\']).next().unwrap_or(value).trim();
    if name.is_empty() || name == "." || name == ".." {
        "track.bin"
    } else {
        name
    }
}

fn map_body_error(error: twilight_http::response::DeserializeBodyError) -> DiscordError {
    DiscordError::Transport(format!("Discord response is unreadable: {error}"))
}

fn map_http_error(error: twilight_http::Error) -> DiscordError {
    if let ErrorType::Response {
        status, error: api, ..
    } = error.kind()
    {
        if status.get() == 429 {
            return DiscordError::RateLimited;
        }
        return map_api_error(api);
    }
    match error.kind() {
        ErrorType::Unauthorized => {
            DiscordError::Other("Discord rejected the bot token".to_string())
        }
        _ => DiscordError::Transport("Discord request failed".to_string()),
    }
}

fn map_api_error(error: &ApiError) -> DiscordError {
    match error {
        ApiError::General(api) => map_api_code(api.code),
        ApiError::Ratelimited(_) => DiscordError::RateLimited,
        ApiError::Message(_) => {
            DiscordError::Other("Discord rejected the message fields".to_string())
        }
        _ => DiscordError::Other("Discord rejected the request".to_string()),
    }
}

fn map_api_code(code: u64) -> DiscordError {
    match code {
        10013 => DiscordError::UnknownUser,
        10008 => DiscordError::UnknownMessage,
        50007 => DiscordError::DmClosed,
        50278 => DiscordError::NoMutualGuild,
        40003 => DiscordError::RateLimited,
        50001 | 50002 | 50013 => DiscordError::MissingAccess,
        code => DiscordError::Other(format!("Discord API error {code}")),
    }
}

/// Text-like channels the host can map for announcements and the reveal.
pub fn is_text_channel(kind: ChannelType) -> bool {
    matches!(
        kind,
        ChannelType::GuildText | ChannelType::GuildAnnouncement
    )
}

/// Downloads Discord CDN attachments and participant links for immediate
/// intake.
pub struct HttpAttachmentFetcher {
    client: reqwest::Client,
    link_client: reqwest::Client,
    prefixes: Vec<String>,
    /// The offline link check. Production uses `link_refusal`; only a unit
    /// test swaps it to reach a local server.
    link_check: LinkCheck,
}

type LinkCheck = fn(&str) -> Option<crate::link::LinkRefusal>;

/// The total time for one link download. A 20 MiB file on a slow line fits.
const LINK_TIMEOUT_SECS: u64 = 120;
const LINK_CONNECT_TIMEOUT_SECS: u64 = 10;

/// A link check failed during the download: in DNS or in a redirect. The
/// fetcher finds it in the reqwest error chain.
#[derive(Debug)]
struct LinkStop(AttachmentError);

impl std::fmt::Display for LinkStop {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(formatter)
    }
}

impl std::error::Error for LinkStop {}

/// Resolves a link host and refuses it when any address is not public. Every
/// connection, also after a redirect, resolves here (D-120).
struct PublicResolver;

impl reqwest::dns::Resolve for PublicResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            // hyper does not resolve an address host, but a name that reads
            // as an address must never reach the network either.
            if host
                .trim_matches(['[', ']'])
                .parse::<std::net::IpAddr>()
                .is_ok()
            {
                return Err(Box::new(LinkStop(AttachmentError::Link(
                    crate::link::LinkRefusal::PrivateAddress,
                )))
                    as Box<dyn std::error::Error + Send + Sync>);
            }
            let addresses: Vec<std::net::SocketAddr> =
                tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            if addresses.is_empty()
                || addresses
                    .iter()
                    .any(|address| !crate::link::is_public_ip(address.ip()))
            {
                return Err(Box::new(LinkStop(AttachmentError::Link(
                    crate::link::LinkRefusal::PrivateAddress,
                )))
                    as Box<dyn std::error::Error + Send + Sync>);
            }
            Ok(Box::new(addresses.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// Follow at most `MAX_LINK_REDIRECTS` redirects, and only to a link that
/// passes the same checks as the first one.
fn link_redirects(check: LinkCheck) -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() > crate::link::MAX_LINK_REDIRECTS {
            return attempt.error(LinkStop(AttachmentError::TooManyRedirects));
        }
        match check(attempt.url().as_str()) {
            Some(refusal) => attempt.error(LinkStop(AttachmentError::Link(refusal))),
            None => attempt.follow(),
        }
    })
}

/// The link check in a reqwest error chain, or a transport error.
fn link_error(error: &reqwest::Error) -> AttachmentError {
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(current) = source {
        if let Some(LinkStop(stop)) = current.downcast_ref::<LinkStop>() {
            return stop.clone();
        }
        source = current.source();
    }
    AttachmentError::Transport(if error.is_timeout() {
        "the link timed out".to_string()
    } else {
        "the link download failed".to_string()
    })
}

/// Read a response body with a hard cap. The body is never buffered past
/// `max_bytes`.
async fn capped_body(
    mut response: reqwest::Response,
    max_bytes: u64,
    error: fn(&reqwest::Error) -> AttachmentError,
) -> Result<Vec<u8>, AttachmentError> {
    if let Some(length) = response.content_length()
        && length > max_bytes
    {
        return Err(AttachmentError::TooLarge);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|source| error(&source))? {
        if bytes.len() as u64 + chunk.len() as u64 > max_bytes {
            return Err(AttachmentError::TooLarge);
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

impl HttpAttachmentFetcher {
    pub fn new() -> Result<Self, AttachmentError> {
        Self::with_prefixes(vec![
            "https://cdn.discordapp.com/".to_string(),
            "https://media.discordapp.net/".to_string(),
        ])
    }

    /// Accept one local base URL instead of the Discord CDN. This is a test
    /// hook for the local Discord simulator and is not part of the production
    /// API.
    #[cfg(feature = "test-proxy")]
    pub fn with_base(base: impl Into<String>) -> Result<Self, AttachmentError> {
        let mut base = base.into();
        if !base.ends_with('/') {
            base.push('/');
        }
        Self::with_prefixes(vec![base])
    }

    fn with_prefixes(prefixes: Vec<String>) -> Result<Self, AttachmentError> {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(REQUEST_TIMEOUT_SECS))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|error| AttachmentError::Transport(error.to_string()))?;
        // No proxy: a system proxy must not see a participant link or
        // reach an address that the resolver refuses.
        let link_client = link_client(
            crate::link::link_refusal,
            true,
            std::time::Duration::from_secs(LINK_TIMEOUT_SECS),
        )?;
        Ok(Self {
            client,
            link_client,
            prefixes,
            link_check: crate::link::link_refusal,
        })
    }

    /// A fetcher whose link client also reaches plain http on 127.0.0.1, so
    /// a unit test runs the real redirect, size, type, and timeout code
    /// against a local server. Every other link gets the production check.
    #[cfg(test)]
    fn for_local_test(timeout: std::time::Duration) -> Self {
        fn local_check(url: &str) -> Option<crate::link::LinkRefusal> {
            if url.starts_with("http://127.0.0.1:") {
                return None;
            }
            crate::link::link_refusal(url)
        }
        let link_client =
            link_client(local_check, false, timeout).expect("the test link client must build");
        Self {
            link_client,
            link_check: local_check,
            ..Self::new().expect("the attachment HTTP client must build")
        }
    }
}

/// The one link client. Production and the local-server tests share the
/// resolver, the proxy bypass, the redirect policy, and the timeouts, so a
/// test proves the same wires that a participant link uses.
fn link_client(
    check: LinkCheck,
    https_only: bool,
    timeout: std::time::Duration,
) -> Result<reqwest::Client, AttachmentError> {
    let mut builder = reqwest::Client::builder()
        .timeout(timeout)
        .connect_timeout(std::time::Duration::from_secs(LINK_CONNECT_TIMEOUT_SECS))
        .redirect(link_redirects(check))
        .dns_resolver(std::sync::Arc::new(PublicResolver))
        .no_proxy();
    if https_only {
        builder = builder.https_only(true);
    }
    builder
        .build()
        .map_err(|error| AttachmentError::Transport(error.to_string()))
}

impl Default for HttpAttachmentFetcher {
    fn default() -> Self {
        Self::new().expect("the attachment HTTP client must build")
    }
}

#[async_trait]
impl AttachmentFetcher for HttpAttachmentFetcher {
    async fn fetch(&self, url: &str, max_bytes: u64) -> Result<Vec<u8>, AttachmentError> {
        if !self.prefixes.iter().any(|prefix| url.starts_with(prefix)) {
            return Err(AttachmentError::InvalidUrl);
        }
        let response = self
            .client
            .get(url)
            .send()
            .await
            .map_err(|error| AttachmentError::Transport(error.to_string()))?;
        if !response.status().is_success() {
            return Err(AttachmentError::Transport(format!(
                "Discord CDN returned {}",
                response.status()
            )));
        }
        capped_body(response, max_bytes, |error| {
            AttachmentError::Transport(error.to_string())
        })
        .await
    }

    async fn fetch_link(&self, url: &str, max_bytes: u64) -> Result<Vec<u8>, AttachmentError> {
        if let Some(refusal) = (self.link_check)(url) {
            return Err(AttachmentError::Link(refusal));
        }
        let response = self
            .link_client
            .get(url)
            .send()
            .await
            .map_err(|error| link_error(&error))?;
        if !response.status().is_success() {
            return Err(AttachmentError::Transport(format!(
                "the link returned {}",
                response.status()
            )));
        }
        // A login page or a share page is HTML. The intake also checks the
        // bytes, so a page with another content type still fails there.
        let html = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.to_ascii_lowercase().contains("html"));
        if html {
            return Err(AttachmentError::WebPage);
        }
        capped_body(response, max_bytes, link_error).await
    }
}

/// The custom ids of every button in a message, in order (D-113).
fn component_custom_ids(components: &[Component]) -> Vec<String> {
    let mut ids = Vec::new();
    for component in components {
        match component {
            Component::ActionRow(row) => ids.extend(component_custom_ids(&row.components)),
            Component::Button(button) => ids.extend(button.custom_id.clone()),
            _ => {}
        }
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_attachment_fetcher_refuses_a_foreign_url() {
        let fetcher = HttpAttachmentFetcher::new().unwrap();
        assert_eq!(
            fetcher.fetch("http://localhost/file", 10).await,
            Err(AttachmentError::InvalidUrl)
        );
    }

    // scenario: The bot refuses a link to a private address
    #[tokio::test]
    async fn the_link_fetcher_refuses_a_link_before_any_request() {
        let fetcher = HttpAttachmentFetcher::new().unwrap();
        for (url, refusal) in [
            (
                "http://files.example.com/a.it",
                crate::link::LinkRefusal::NotHttps,
            ),
            (
                "https://cdn.discordapp.com/attachments/1/2/a.it",
                crate::link::LinkRefusal::Discord,
            ),
            (
                "https://127.0.0.1/a.it",
                crate::link::LinkRefusal::PrivateAddress,
            ),
        ] {
            assert_eq!(
                fetcher.fetch_link(url, 10).await,
                Err(AttachmentError::Link(refusal)),
                "{url}"
            );
        }
    }

    // scenario: The bot refuses a link to a private address
    #[tokio::test]
    async fn the_link_resolver_refuses_a_name_that_resolves_to_loopback() {
        use reqwest::dns::Resolve;
        use std::str::FromStr;
        // The plain name check passes `localhost.localdomain`; the resolver
        // is the guard for every name, also after a redirect.
        let name = reqwest::dns::Name::from_str("localhost").unwrap();
        let error = match PublicResolver.resolve(name).await {
            Ok(_) => panic!("a loopback name must not resolve"),
            Err(error) => error,
        };
        assert!(
            matches!(
                error.downcast_ref::<LinkStop>(),
                Some(LinkStop(AttachmentError::Link(
                    crate::link::LinkRefusal::PrivateAddress
                )))
            ),
            "{error}"
        );
    }

    /// One canned answer of the local test server.
    #[derive(Clone)]
    enum Reply {
        /// Raw response head and body; the server closes the connection.
        Raw(String, Vec<u8>),
        /// Never answer.
        Hang,
    }

    /// A plain HTTP/1.1 server on 127.0.0.1 that answers each path with its
    /// canned reply and records every requested path.
    async fn serve(
        routes: Vec<(&'static str, Reply)>,
    ) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let hits = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = hits.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let routes = routes.clone();
                let seen = seen.clone();
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    let mut buffer = [0_u8; 1024];
                    while !head.windows(4).any(|window| window == b"\r\n\r\n") {
                        match socket.read(&mut buffer).await {
                            Ok(0) | Err(_) => return,
                            Ok(read) => head.extend_from_slice(&buffer[..read]),
                        }
                    }
                    let head = String::from_utf8_lossy(&head);
                    let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                    seen.lock().unwrap().push(path.clone());
                    match routes
                        .iter()
                        .find(|(route, _)| *route == path)
                        .map(|(_, r)| r)
                    {
                        Some(Reply::Raw(head, body)) => {
                            let _ = socket.write_all(head.as_bytes()).await;
                            let _ = socket.write_all(body).await;
                        }
                        Some(Reply::Hang) => {
                            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                        }
                        None => {
                            let _ = socket
                                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                                .await;
                        }
                    }
                    let _ = socket.shutdown().await;
                });
            }
        });
        (base, hits)
    }

    fn file(body: &[u8], content_type: &str) -> Reply {
        Reply::Raw(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            ),
            body.to_vec(),
        )
    }

    fn redirect(location: &str) -> Reply {
        Reply::Raw(
            format!(
                "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            ),
            Vec::new(),
        )
    }

    fn local_fetcher() -> HttpAttachmentFetcher {
        HttpAttachmentFetcher::for_local_test(std::time::Duration::from_secs(5))
    }

    /// Tests that change process env must not overlap each other.
    static ENV_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[allow(unsafe_code)]
    fn set_env(key: &str, value: Option<&str>) {
        // Safety: the caller holds ENV_LOCK and restores every key.
        unsafe {
            match value {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }

    #[tokio::test]
    async fn the_link_client_ignores_a_system_proxy() {
        let _guard = ENV_LOCK.lock().await;
        let (proxy, proxy_hits) =
            serve(vec![("/a.it", file(b"PROXY", "application/octet-stream"))]).await;
        let (base, hits) = serve(vec![("/a.it", file(b"IMPM", "application/octet-stream"))]).await;
        for key in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
            set_env(key, Some(proxy.as_str()));
        }
        let fetched = local_fetcher()
            .fetch_link(&format!("{base}/a.it"), 100)
            .await;
        for key in ["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"] {
            set_env(key, None);
        }
        assert_eq!(fetched, Ok(b"IMPM".to_vec()));
        assert!(
            proxy_hits.lock().unwrap().is_empty(),
            "the link client went through the system proxy: {proxy_hits:?}"
        );
        assert_eq!(hits.lock().unwrap().as_slice(), ["/a.it"]);
    }

    #[tokio::test]
    async fn the_production_fetcher_never_reaches_a_local_server() {
        let (base, hits) = serve(vec![("/a.it", file(b"IMPM", "application/octet-stream"))]).await;
        let production = HttpAttachmentFetcher::new().unwrap();
        assert_eq!(
            production.fetch_link(&format!("{base}/a.it"), 100).await,
            Err(AttachmentError::Link(crate::link::LinkRefusal::NotHttps))
        );
        let https = base.replace("http://", "https://");
        assert_eq!(
            production.fetch_link(&format!("{https}/a.it"), 100).await,
            Err(AttachmentError::Link(
                crate::link::LinkRefusal::PrivateAddress
            ))
        );
        // The local fetcher reaches it, so the server is really there.
        assert_eq!(
            local_fetcher()
                .fetch_link(&format!("{base}/a.it"), 100)
                .await,
            Ok(b"IMPM".to_vec())
        );
        assert_eq!(hits.lock().unwrap().as_slice(), ["/a.it"]);
    }

    #[tokio::test]
    async fn the_link_fetcher_follows_three_redirects_and_refuses_a_fourth() {
        let (base, _) = serve(vec![
            ("/r4", redirect("/r3")),
            ("/r3", redirect("/r2")),
            ("/r2", redirect("/r1")),
            ("/r1", redirect("/a.it")),
            ("/a.it", file(b"IMPM", "application/octet-stream")),
        ])
        .await;
        let fetcher = local_fetcher();
        assert_eq!(
            fetcher.fetch_link(&format!("{base}/r3"), 100).await,
            Ok(b"IMPM".to_vec())
        );
        assert_eq!(
            fetcher.fetch_link(&format!("{base}/r4"), 100).await,
            Err(AttachmentError::TooManyRedirects)
        );
    }

    // scenario: The bot refuses a link to a private address
    #[tokio::test]
    async fn a_redirect_to_a_private_address_is_refused_before_it_connects() {
        let (base, hits) = serve(vec![
            ("/numeric", redirect("https://2130706433/a.it")),
            ("/lan", redirect("https://[::ffff:192.168.0.1]/a.it")),
            ("/loopback-name", redirect("https://localhost/a.it")),
            ("/extra-dots", redirect("https://127.0.0.1../a.it")),
            (
                "/unicode-dots",
                redirect("https://127.0.0.1\u{3002}\u{3002}/a.it"),
            ),
        ])
        .await;
        let fetcher = local_fetcher();
        for path in [
            "/numeric",
            "/lan",
            "/loopback-name",
            "/extra-dots",
            "/unicode-dots",
        ] {
            assert_eq!(
                fetcher.fetch_link(&format!("{base}{path}"), 100).await,
                Err(AttachmentError::Link(
                    crate::link::LinkRefusal::PrivateAddress
                )),
                "{path}"
            );
        }
        assert_eq!(
            hits.lock().unwrap().as_slice(),
            [
                "/numeric",
                "/lan",
                "/loopback-name",
                "/extra-dots",
                "/unicode-dots"
            ],
            "no request leaves for a refused target"
        );
    }

    #[tokio::test]
    async fn a_body_over_the_cap_is_refused_while_it_streams() {
        let big = vec![7_u8; 4096];
        let (base, _) = serve(vec![
            (
                "/no-length",
                Reply::Raw(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n"
                        .to_string(),
                    big.clone(),
                ),
            ),
            ("/declared", file(&big, "application/octet-stream")),
        ])
        .await;
        let fetcher = local_fetcher();
        for path in ["/no-length", "/declared"] {
            assert_eq!(
                fetcher.fetch_link(&format!("{base}{path}"), 1000).await,
                Err(AttachmentError::TooLarge),
                "{path}"
            );
        }
    }

    #[tokio::test]
    async fn a_web_page_and_a_slow_link_are_refused() {
        let (base, _) = serve(vec![
            ("/page", file(b"<html></html>", "text/html; charset=utf-8")),
            ("/slow", Reply::Hang),
        ])
        .await;
        let fetcher = HttpAttachmentFetcher::for_local_test(std::time::Duration::from_millis(300));
        assert_eq!(
            fetcher.fetch_link(&format!("{base}/page"), 1000).await,
            Err(AttachmentError::WebPage)
        );
        assert_eq!(
            fetcher.fetch_link(&format!("{base}/slow"), 1000).await,
            Err(AttachmentError::Transport("the link timed out".to_string()))
        );
    }

    #[test]
    fn a_filename_cannot_escape_the_store() {
        assert_eq!(safe_filename("../../secret.it"), "secret.it");
        assert_eq!(safe_filename("C:\\Users\\host\\track.it"), "track.it");
        assert_eq!(safe_filename(""), "track.bin");
        assert_eq!(safe_filename(".."), "track.bin");
    }

    #[test]
    fn discord_error_codes_are_classified() {
        assert_eq!(map_api_code(10013), DiscordError::UnknownUser);
        assert_eq!(map_api_code(10008), DiscordError::UnknownMessage);
        assert_eq!(map_api_code(50007), DiscordError::DmClosed);
        assert_eq!(map_api_code(50001), DiscordError::MissingAccess);
        assert_eq!(map_api_code(50002), DiscordError::MissingAccess);
        assert_eq!(map_api_code(50013), DiscordError::MissingAccess);
    }

    #[test]
    fn only_text_like_channels_are_accepted() {
        assert!(is_text_channel(ChannelType::GuildText));
        assert!(is_text_channel(ChannelType::GuildAnnouncement));
        assert!(!is_text_channel(ChannelType::GuildVoice));
        assert!(!is_text_channel(ChannelType::GuildCategory));
    }

    #[test]
    fn an_invalid_token_shape_is_refused_before_any_request() {
        assert!(HttpDiscordPort::new("short").is_err());
    }
}
