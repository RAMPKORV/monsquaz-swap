use std::collections::HashMap;
use std::sync::Mutex;

use async_trait::async_trait;
use thiserror::Error;

use crate::inbound::{DmAttachment, InteractionRef};
use crate::{DiscordChannelId, DiscordUserId, MessageId};

/// The look of a message button. Discord maps these to button styles 1, 2,
/// and 4.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ButtonStyle {
    Primary,
    Secondary,
    Danger,
}

/// One message button. The custom id is a `CustomId` string. The app checks
/// the event state and the actor again when a person presses the button.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Button {
    pub custom_id: String,
    pub label: String,
    pub style: ButtonStyle,
}

/// One option of a string select menu. Discord has no numeric select, so a
/// numeric choice is a text value with a numeric label.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SelectOption {
    pub label: String,
    pub value: String,
}

/// One string select menu. Discord allows one select per action row and at
/// most 25 options.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SelectMenu {
    pub custom_id: String,
    pub placeholder: String,
    pub options: Vec<SelectOption>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutboundMessage {
    pub content: String,
    /// Buttons in rows of five. Discord allows at most five rows.
    pub buttons: Vec<Button>,
    /// Select menus, one per row, after the button rows.
    pub selects: Vec<SelectMenu>,
    /// An idempotency key. Discord drops a repeat with the same nonce for a
    /// few minutes (`enforce_nonce`) and returns the first message.
    pub nonce: Option<String>,
}

/// A modal with one text field (D-086). It is the answer to a button press.
/// The submit carries `custom_id` and the field value under `field_id`.
/// Discord has no number input, so a numeric field is a short text input that
/// the app validates.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModalRequest {
    pub custom_id: String,
    pub title: String,
    pub field_id: String,
    pub label: String,
    pub max_length: u16,
    /// True when the field takes a whole number. The app checks the value.
    pub numeric: bool,
    /// The text that the field starts with, such as the current note.
    pub value: Option<String>,
    /// False when the person can send the field empty.
    pub required: bool,
}

impl OutboundMessage {
    pub fn text(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            buttons: Vec::new(),
            selects: Vec::new(),
            nonce: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutboundFile {
    pub filename: String,
    pub bytes: Vec<u8>,
    pub caption: String,
    /// Buttons in one action row under the file.
    pub buttons: Vec<Button>,
    /// The same idempotency key as `OutboundMessage::nonce`.
    pub nonce: Option<String>,
}

/// An ephemeral answer to an interaction. Only the person who pressed the
/// button or sent the command sees it. It is not a direct message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InteractionReply {
    pub content: String,
    pub buttons: Vec<Button>,
    pub selects: Vec<SelectMenu>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InboundDm {
    pub message_id: MessageId,
    pub content: String,
    pub attachments: Vec<DmAttachment>,
    /// The author of a channel or thread message. A DM has the person's own id
    /// and leaves this `None`; the thread backfill uses it to drop a message
    /// by a host or another member (D-123).
    pub author_id: Option<DiscordUserId>,
}

impl InboundDm {
    /// The files of the message: its attachments, or one link file when the
    /// message has no attachment and its whole text is one link (D-120,
    /// D-121). A chat message that holds a link among other words has no file.
    pub fn files(&self) -> Vec<DmAttachment> {
        if self.attachments.is_empty() {
            crate::link::single_link(&self.content)
                .map(DmAttachment::link)
                .into_iter()
                .collect()
        } else {
            self.attachments.clone()
        }
    }
}

/// A message the bot itself sent to a channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelMessage {
    pub message_id: MessageId,
    pub content: String,
    /// The custom ids of the message's buttons, in order. Restore recovery
    /// reads the sealed track token on an evidence button (D-090, D-113).
    pub custom_ids: Vec<String>,
}

/// The custom ids of a list of buttons.
pub fn custom_ids(buttons: &[Button]) -> Vec<String> {
    buttons
        .iter()
        .map(|button| button.custom_id.clone())
        .collect()
}

/// The bot's own messages in one channel, oldest first, back to a time.
/// `complete` is false when the read stopped before it reached that time or
/// the start of the channel. Restore recovery reads it (D-090).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OwnHistory {
    pub messages: Vec<ChannelMessage>,
    pub complete: bool,
}

/// One private thread that the bot made under a channel: its members and the
/// bot's own messages in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadHistory {
    pub thread_id: DiscordChannelId,
    pub members: Vec<DiscordUserId>,
    pub history: OwnHistory,
}

/// The largest file that a Discord server without boosts accepts in one
/// message, in bytes: 10 MiB. A boosted server accepts more, so the limit is a
/// property of the adapter and never a number that the caller guesses (D-106).
pub const UPLOAD_LIMIT_BYTES: u64 = 10 * 1024 * 1024;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum AttachmentError {
    #[error("the attachment URL is not a Discord CDN URL")]
    InvalidUrl,
    #[error("the attachment is larger than the configured limit")]
    TooLarge,
    #[error("the attachment download failed: {0}")]
    Transport(String),
    /// A participant link failed a link check (D-120).
    #[error("{0}")]
    Link(crate::link::LinkRefusal),
    /// A participant link redirected more than `MAX_LINK_REDIRECTS` times.
    #[error("the link redirected too many times")]
    TooManyRedirects,
    /// A participant link answered with a web page, not a file.
    #[error("the link opens a web page")]
    WebPage,
}

/// Downloads an attachment from a Discord CDN URL. The app calls this on
/// receipt; it must never forward the URL or store it as the file location.
#[async_trait]
pub trait AttachmentFetcher: Send + Sync {
    async fn fetch(&self, url: &str, max_bytes: u64) -> Result<Vec<u8>, AttachmentError>;

    /// Download a direct https link that a participant sent (D-120). The
    /// fetcher refuses a link that `link_refusal` refuses, an address that is
    /// not public (also after DNS and after each redirect), more than
    /// `MAX_LINK_REDIRECTS` redirects, a body over `max_bytes`, and a web page.
    async fn fetch_link(&self, url: &str, max_bytes: u64) -> Result<Vec<u8>, AttachmentError>;
}

#[derive(Debug, Default)]
struct FakeAttachmentState {
    files: HashMap<String, Vec<u8>>,
    fail_next: Option<AttachmentError>,
}

#[derive(Debug, Default)]
pub struct FakeAttachmentFetcher {
    state: Mutex<FakeAttachmentState>,
}

impl FakeAttachmentFetcher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&self, url: &str, bytes: &[u8]) {
        self.lock().files.insert(url.to_string(), bytes.to_vec());
    }

    pub fn fail_next(&self, error: AttachmentError) {
        self.lock().fail_next = Some(error);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FakeAttachmentState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[async_trait]
impl AttachmentFetcher for FakeAttachmentFetcher {
    /// The fake runs the same link checks as the real fetcher and then serves
    /// the bytes that a test added for the link.
    async fn fetch_link(&self, url: &str, max_bytes: u64) -> Result<Vec<u8>, AttachmentError> {
        if let Some(refusal) = crate::link::link_refusal(url) {
            return Err(AttachmentError::Link(refusal));
        }
        self.fetch(url, max_bytes).await
    }

    async fn fetch(&self, url: &str, max_bytes: u64) -> Result<Vec<u8>, AttachmentError> {
        let mut state = self.lock();
        if let Some(error) = state.fail_next.take() {
            return Err(error);
        }
        let bytes = state
            .files
            .get(url)
            .cloned()
            .ok_or_else(|| AttachmentError::Transport("not found".to_string()))?;
        if bytes.len() as u64 > max_bytes {
            return Err(AttachmentError::TooLarge);
        }
        Ok(bytes)
    }
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum DiscordError {
    #[error("direct messages are closed or the bot is blocked")]
    DmClosed,
    #[error("the user shares no guild with the bot")]
    NoMutualGuild,
    #[error("the Discord user does not exist")]
    UnknownUser,
    /// The message was deleted, or the bot never sent it.
    #[error("the Discord message does not exist")]
    UnknownMessage,
    #[error("Discord says the bot lacks access")]
    MissingAccess,
    #[error("Discord rate-limited the request")]
    RateLimited,
    #[error("transport error: {0}")]
    Transport(String),
    #[error("Discord error: {0}")]
    Other(String),
}

/// The app calls this port. The live adapter maps it to Twilight HTTP calls;
/// tests and simulations use `FakeDiscord`.
#[async_trait]
pub trait DiscordPort: Send + Sync {
    async fn send_dm(
        &self,
        user_id: &DiscordUserId,
        message: OutboundMessage,
    ) -> Result<MessageId, DiscordError>;

    async fn send_file(
        &self,
        user_id: &DiscordUserId,
        file: OutboundFile,
    ) -> Result<MessageId, DiscordError>;

    /// The largest file that this server accepts in one message (D-106). The
    /// reveal attaches the album only when its ZIP fits this limit.
    fn upload_limit(&self) -> u64 {
        UPLOAD_LIMIT_BYTES
    }

    async fn edit_dm(
        &self,
        user_id: &DiscordUserId,
        message_id: &MessageId,
        message: OutboundMessage,
    ) -> Result<(), DiscordError>;

    /// Edit a message in a channel or private thread, such as the track card
    /// in a fallback thread.
    async fn send_channel_message(
        &self,
        channel_id: &DiscordChannelId,
        message: OutboundMessage,
    ) -> Result<MessageId, DiscordError>;

    async fn create_private_thread(
        &self,
        channel_id: &DiscordChannelId,
        name: &str,
    ) -> Result<DiscordChannelId, DiscordError>;

    async fn add_thread_member(
        &self,
        thread_id: &DiscordChannelId,
        user_id: &DiscordUserId,
    ) -> Result<(), DiscordError>;

    async fn send_file_to_channel(
        &self,
        channel_id: &DiscordChannelId,
        file: OutboundFile,
    ) -> Result<MessageId, DiscordError>;

    async fn fetch_dm_after(
        &self,
        user_id: &DiscordUserId,
        after: Option<&MessageId>,
    ) -> Result<Vec<InboundDm>, DiscordError>;

    /// The user messages in one channel or private thread, newest last. The
    /// startup backfill reads a fallback thread when the DMs are closed.
    async fn fetch_channel_after(
        &self,
        channel_id: &DiscordChannelId,
        after: Option<&MessageId>,
    ) -> Result<Vec<InboundDm>, DiscordError>;

    /// The bot's own messages among the newest `limit` messages of a channel,
    /// newest first. The single-writer lease uses this.
    async fn fetch_own_channel_messages(
        &self,
        channel_id: &DiscordChannelId,
        limit: usize,
    ) -> Result<Vec<ChannelMessage>, DiscordError>;

    /// The user id of the bot account behind the token.
    async fn current_user_id(&self) -> Result<DiscordUserId, DiscordError>;

    /// The bot's own messages in the direct-message channel with a person,
    /// back to `since` (Unix seconds). A file message has its caption as the
    /// content. Restore recovery reads them (D-090); it never sends.
    async fn fetch_own_dms(
        &self,
        user_id: &DiscordUserId,
        since: i64,
    ) -> Result<OwnHistory, DiscordError>;

    /// The bot's own messages in one channel or thread, back to `since`.
    async fn fetch_own_channel_history(
        &self,
        channel_id: &DiscordChannelId,
        since: i64,
    ) -> Result<OwnHistory, DiscordError>;

    /// Every private thread that the bot made under `channel_id` (the
    /// private-thread fallback), with members and the bot's own messages.
    async fn fetch_own_threads(
        &self,
        channel_id: &DiscordChannelId,
        since: i64,
    ) -> Result<Vec<ThreadHistory>, DiscordError>;

    /// Replace the text of a message that the bot sent to a channel.
    async fn edit_channel_message(
        &self,
        channel_id: &DiscordChannelId,
        message_id: &MessageId,
        message: OutboundMessage,
    ) -> Result<(), DiscordError>;

    /// Pin a message in a channel. The bot needs the Manage Messages
    /// permission. A channel holds at most 50 pins, and a person can unpin
    /// the message. The caller treats a failure as a non-fatal notice.
    async fn pin_channel_message(
        &self,
        channel_id: &DiscordChannelId,
        message_id: &MessageId,
    ) -> Result<(), DiscordError>;

    /// Answer an interaction with an ephemeral message (callback type 4,
    /// flag 64). Discord accepts the answer only within 3 seconds of the
    /// interaction, and the token expires after 15 minutes.
    async fn reply_ephemeral(
        &self,
        interaction: &InteractionRef,
        reply: InteractionReply,
    ) -> Result<(), DiscordError>;

    /// Answer an interaction with a new visible message (callback type 4,
    /// without the ephemeral flag). The pressed message stays as it is. The
    /// claim cap picker uses this, so the join message keeps its record.
    async fn reply_message(
        &self,
        interaction: &InteractionRef,
        reply: InteractionReply,
    ) -> Result<(), DiscordError>;

    /// Answer an interaction with a modal (callback type 9). The modal is
    /// the one answer to that interaction.
    async fn show_modal(
        &self,
        interaction: &InteractionRef,
        modal: ModalRequest,
    ) -> Result<(), DiscordError>;

    /// Replace the message that carries the component the person pressed
    /// (callback type 7, `UPDATE_MESSAGE`). This edits the DM in place
    /// instead of adding a message. A message older than one hour can fail;
    /// the caller then sends a new message.
    async fn update_interaction_message(
        &self,
        interaction: &InteractionRef,
        message: OutboundMessage,
    ) -> Result<(), DiscordError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownModal {
    pub interaction_id: String,
    pub modal: ModalRequest,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EphemeralReply {
    pub interaction_id: String,
    pub reply: InteractionReply,
}

/// A new visible message that answers an interaction (callback type 4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisibleReply {
    pub interaction_id: String,
    pub reply: InteractionReply,
}

/// One in-place edit through an interaction (`UPDATE_MESSAGE`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InteractionUpdate {
    pub interaction_id: String,
    pub message: OutboundMessage,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentDm {
    pub user_id: DiscordUserId,
    pub message_id: MessageId,
    pub message: OutboundMessage,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentFile {
    pub user_id: DiscordUserId,
    pub file: OutboundFile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentChannelMessage {
    pub channel_id: DiscordChannelId,
    pub message: OutboundMessage,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedThread {
    pub channel_id: DiscordChannelId,
    pub parent_id: DiscordChannelId,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadMember {
    pub thread_id: DiscordChannelId,
    pub user_id: DiscordUserId,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentChannelFile {
    pub channel_id: DiscordChannelId,
    pub file: OutboundFile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditedMessage {
    pub user_id: DiscordUserId,
    pub message_id: MessageId,
    pub message: OutboundMessage,
}

#[derive(Debug, Default)]
struct FakeState {
    next_id: u64,
    dms: Vec<SentDm>,
    files: Vec<SentFile>,
    channel_messages: Vec<SentChannelMessage>,
    threads: Vec<CreatedThread>,
    thread_members: Vec<ThreadMember>,
    channel_files: Vec<SentChannelFile>,
    edits: Vec<EditedMessage>,
    replies: Vec<EphemeralReply>,
    visible_replies: Vec<VisibleReply>,
    modals: Vec<ShownModal>,
    updates: Vec<InteractionUpdate>,
    inbound: Vec<(DiscordUserId, InboundDm)>,
    /// Messages that a person sends in a private fallback thread.
    thread_inbound: Vec<(DiscordChannelId, InboundDm)>,
    /// Every channel message with its id and current text, oldest first.
    channel_log: Vec<(DiscordChannelId, ChannelMessage)>,
    /// Every DM and file the bot sent, with its id, oldest first.
    dm_log: Vec<(DiscordUserId, ChannelMessage)>,
    /// The bot user id; `bot` when unset.
    bot_id: Option<String>,
    /// The next history read stops before the backup time.
    partial_next_fetch: bool,
    /// People whose DMs are closed: every DM and file fails.
    closed_dms: Vec<DiscordUserId>,
    /// People whose DM history the bot cannot read.
    unreadable: Vec<DiscordUserId>,
    fail_next_dm: Option<DiscordError>,
    fail_next_thread: Option<DiscordError>,
    fail_next_member: Option<DiscordError>,
    fail_next_fetch: Option<DiscordError>,
    fail_next_channel_message: Option<DiscordError>,
    fail_next_edit: Option<DiscordError>,
    fail_next_pin: Option<DiscordError>,
    lose_next_response: bool,
    nonces: HashMap<String, MessageId>,
    /// Pinned messages, in the order that the bot pinned them.
    pins: Vec<(DiscordChannelId, MessageId)>,
    /// The upload limit that this fake server reports (D-106).
    upload_limit: Option<u64>,
}

#[derive(Debug, Default)]
pub struct FakeDiscord {
    state: Mutex<FakeState>,
}

impl FakeDiscord {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push_inbound(&self, user_id: DiscordUserId, message: InboundDm) {
        let mut state = self.lock();
        state.inbound.push((user_id, message));
    }

    pub fn push_thread_inbound(&self, channel_id: DiscordChannelId, message: InboundDm) {
        let mut state = self.lock();
        state.thread_inbound.push((channel_id, message));
    }

    pub fn fail_next_dm(&self, error: DiscordError) {
        self.lock().fail_next_dm = Some(error);
    }

    pub fn fail_next_thread(&self, error: DiscordError) {
        self.lock().fail_next_thread = Some(error);
    }

    /// Make the next thread member add fail, as when the thread is archived.
    pub fn fail_next_member(&self, error: DiscordError) {
        self.lock().fail_next_member = Some(error);
    }

    pub fn fail_next_fetch(&self, error: DiscordError) {
        self.lock().fail_next_fetch = Some(error);
    }

    pub fn set_bot_id(&self, bot_id: &str) {
        self.lock().bot_id = Some(bot_id.to_string());
    }

    /// The next history read reports that it did not reach the time.
    pub fn partial_next_fetch(&self) {
        self.lock().partial_next_fetch = true;
    }

    /// Close the DMs of a person: each later DM and file fails.
    pub fn close_dms(&self, user_id: DiscordUserId) {
        self.lock().closed_dms.push(user_id);
    }

    /// The bot cannot read the DM history with this person, or can again.
    pub fn set_unreadable(&self, user_id: DiscordUserId, unreadable: bool) {
        let mut state = self.lock();
        state.unreadable.retain(|user| user != &user_id);
        if unreadable {
            state.unreadable.push(user_id);
        }
    }

    /// The person leaves a private thread.
    pub fn remove_thread_member(&self, thread_id: &DiscordChannelId, user_id: &DiscordUserId) {
        self.lock()
            .thread_members
            .retain(|member| !(&member.thread_id == thread_id && &member.user_id == user_id));
    }

    fn history(state: &mut FakeState, messages: Vec<ChannelMessage>) -> OwnHistory {
        OwnHistory {
            messages,
            complete: !std::mem::take(&mut state.partial_next_fetch),
        }
    }

    pub fn fail_next_channel_message(&self, error: DiscordError) {
        self.lock().fail_next_channel_message = Some(error);
    }

    /// Make the next channel edit fail, as when the bot lacks a permission.
    pub fn fail_next_edit(&self, error: DiscordError) {
        self.lock().fail_next_edit = Some(error);
    }

    /// Make the next pin fail, as when the bot lacks Manage Messages.
    pub fn fail_next_pin(&self, error: DiscordError) {
        self.lock().fail_next_pin = Some(error);
    }

    /// Remove a pin, as a person can in Discord.
    pub fn unpin(&self, channel_id: &DiscordChannelId, message_id: &MessageId) {
        self.lock()
            .pins
            .retain(|(channel, message)| !(channel == channel_id && message == message_id));
    }

    /// Delete a channel message, as a person can in Discord.
    pub fn delete_channel_message(&self, channel_id: &DiscordChannelId, message_id: &MessageId) {
        let mut state = self.lock();
        state
            .channel_log
            .retain(|(channel, sent)| !(channel == channel_id && &sent.message_id == message_id));
    }

    /// Accept the next message, then report a timeout, as when the HTTP
    /// response is lost after Discord stored the message.
    pub fn lose_next_response(&self) {
        self.lock().lose_next_response = true;
    }

    /// Report a server upload limit other than the standard one (D-106).
    pub fn set_upload_limit(&self, limit: u64) {
        self.lock().upload_limit = Some(limit);
    }

    pub fn sent_dms(&self) -> Vec<SentDm> {
        self.lock().dms.clone()
    }

    pub fn sent_files(&self) -> Vec<SentFile> {
        self.lock().files.clone()
    }

    pub fn channel_messages(&self) -> Vec<SentChannelMessage> {
        self.lock().channel_messages.clone()
    }

    pub fn created_threads(&self) -> Vec<CreatedThread> {
        self.lock().threads.clone()
    }

    pub fn thread_members(&self) -> Vec<ThreadMember> {
        self.lock().thread_members.clone()
    }

    pub fn channel_files(&self) -> Vec<SentChannelFile> {
        self.lock().channel_files.clone()
    }

    pub fn edits(&self) -> Vec<EditedMessage> {
        self.lock().edits.clone()
    }

    /// Every message that the bot pinned, oldest first.
    pub fn pins(&self) -> Vec<(DiscordChannelId, MessageId)> {
        self.lock().pins.clone()
    }

    pub fn ephemeral_replies(&self) -> Vec<EphemeralReply> {
        self.lock().replies.clone()
    }

    /// Every new visible message that answered an interaction, oldest first.
    pub fn visible_replies(&self) -> Vec<VisibleReply> {
        self.lock().visible_replies.clone()
    }

    pub fn modals(&self) -> Vec<ShownModal> {
        self.lock().modals.clone()
    }

    /// Every in-place edit through an interaction, oldest first.
    pub fn updates(&self) -> Vec<InteractionUpdate> {
        self.lock().updates.clone()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn next_message_id(state: &mut FakeState) -> MessageId {
        state.next_id += 1;
        MessageId::new(format!("m{}", state.next_id))
    }

    /// Store one message like Discord does: a known nonce returns the first
    /// message and stores nothing. A lost response stores, then fails.
    fn accept(
        state: &mut FakeState,
        nonce: Option<&String>,
        store: impl FnOnce(&mut FakeState, &MessageId),
    ) -> Result<MessageId, DiscordError> {
        if let Some(id) = nonce.and_then(|nonce| state.nonces.get(nonce)) {
            return Ok(id.clone());
        }
        let message_id = Self::next_message_id(state);
        if let Some(nonce) = nonce {
            state.nonces.insert(nonce.clone(), message_id.clone());
        }
        store(state, &message_id);
        if std::mem::take(&mut state.lose_next_response) {
            return Err(DiscordError::Transport("timeout".to_string()));
        }
        Ok(message_id)
    }
}

#[async_trait]
impl DiscordPort for FakeDiscord {
    async fn send_dm(
        &self,
        user_id: &DiscordUserId,
        message: OutboundMessage,
    ) -> Result<MessageId, DiscordError> {
        let mut state = self.lock();
        if let Some(error) = state.fail_next_dm.take() {
            return Err(error);
        }
        if state.closed_dms.contains(user_id) {
            return Err(DiscordError::DmClosed);
        }
        let nonce = message.nonce.clone();
        Self::accept(&mut state, nonce.as_ref(), |state, message_id| {
            state.dm_log.push((
                user_id.clone(),
                ChannelMessage {
                    message_id: message_id.clone(),
                    content: message.content.clone(),
                    custom_ids: custom_ids(&message.buttons),
                },
            ));
            state.dms.push(SentDm {
                user_id: user_id.clone(),
                message_id: message_id.clone(),
                message,
            })
        })
    }

    async fn send_file(
        &self,
        user_id: &DiscordUserId,
        file: OutboundFile,
    ) -> Result<MessageId, DiscordError> {
        let mut state = self.lock();
        if state.closed_dms.contains(user_id) {
            return Err(DiscordError::DmClosed);
        }
        let nonce = file.nonce.clone();
        Self::accept(&mut state, nonce.as_ref(), |state, message_id| {
            state.dm_log.push((
                user_id.clone(),
                ChannelMessage {
                    message_id: message_id.clone(),
                    content: file.caption.clone(),
                    custom_ids: custom_ids(&file.buttons),
                },
            ));
            state.files.push(SentFile {
                user_id: user_id.clone(),
                file,
            })
        })
    }

    fn upload_limit(&self) -> u64 {
        self.lock().upload_limit.unwrap_or(UPLOAD_LIMIT_BYTES)
    }

    async fn edit_dm(
        &self,
        user_id: &DiscordUserId,
        message_id: &MessageId,
        message: OutboundMessage,
    ) -> Result<(), DiscordError> {
        let mut state = self.lock();
        if let Some(error) = state.fail_next_edit.take() {
            return Err(error);
        }
        state.edits.push(EditedMessage {
            user_id: user_id.clone(),
            message_id: message_id.clone(),
            message: message.clone(),
        });
        // Keep the DM log current, as Discord does, so a later read sees the
        // edit.
        if let Some((_, entry)) = state
            .dm_log
            .iter_mut()
            .find(|(user, entry)| user == user_id && &entry.message_id == message_id)
        {
            entry.content = message.content.clone();
            entry.custom_ids = custom_ids(&message.buttons);
        }
        if let Some(sent) = state
            .dms
            .iter_mut()
            .find(|sent| &sent.user_id == user_id && &sent.message_id == message_id)
        {
            sent.message = message;
        }
        Ok(())
    }

    async fn send_channel_message(
        &self,
        channel_id: &DiscordChannelId,
        message: OutboundMessage,
    ) -> Result<MessageId, DiscordError> {
        let mut state = self.lock();
        if let Some(error) = state.fail_next_channel_message.take() {
            return Err(error);
        }
        let nonce = message.nonce.clone();
        Self::accept(&mut state, nonce.as_ref(), |state, message_id| {
            state.channel_log.push((
                channel_id.clone(),
                ChannelMessage {
                    message_id: message_id.clone(),
                    content: message.content.clone(),
                    custom_ids: custom_ids(&message.buttons),
                },
            ));
            state.channel_messages.push(SentChannelMessage {
                channel_id: channel_id.clone(),
                message,
            })
        })
    }

    async fn create_private_thread(
        &self,
        channel_id: &DiscordChannelId,
        name: &str,
    ) -> Result<DiscordChannelId, DiscordError> {
        let mut state = self.lock();
        if let Some(error) = state.fail_next_thread.take() {
            return Err(error);
        }
        let thread_id = DiscordChannelId::new(format!("thread-{}", state.next_id + 1));
        state.next_id += 1;
        state.threads.push(CreatedThread {
            channel_id: thread_id.clone(),
            parent_id: channel_id.clone(),
            name: name.to_string(),
        });
        Ok(thread_id)
    }

    async fn add_thread_member(
        &self,
        thread_id: &DiscordChannelId,
        user_id: &DiscordUserId,
    ) -> Result<(), DiscordError> {
        let mut state = self.lock();
        if let Some(error) = state.fail_next_member.take() {
            return Err(error);
        }
        state.thread_members.push(ThreadMember {
            thread_id: thread_id.clone(),
            user_id: user_id.clone(),
        });
        Ok(())
    }

    async fn send_file_to_channel(
        &self,
        channel_id: &DiscordChannelId,
        file: OutboundFile,
    ) -> Result<MessageId, DiscordError> {
        let mut state = self.lock();
        let nonce = file.nonce.clone();
        Self::accept(&mut state, nonce.as_ref(), |state, message_id| {
            state.channel_log.push((
                channel_id.clone(),
                ChannelMessage {
                    message_id: message_id.clone(),
                    content: file.caption.clone(),
                    custom_ids: custom_ids(&file.buttons),
                },
            ));
            state.channel_files.push(SentChannelFile {
                channel_id: channel_id.clone(),
                file,
            })
        })
    }

    async fn fetch_dm_after(
        &self,
        user_id: &DiscordUserId,
        after: Option<&MessageId>,
    ) -> Result<Vec<InboundDm>, DiscordError> {
        let mut state = self.lock();
        if let Some(error) = state.fail_next_fetch.take() {
            return Err(error);
        }
        if state.closed_dms.contains(user_id) {
            return Err(DiscordError::DmClosed);
        }
        let mut messages: Vec<InboundDm> = state
            .inbound
            .iter()
            .filter(|(candidate, _)| candidate == user_id)
            .map(|(_, message)| message.clone())
            .collect();
        if let Some(after) = after
            && let Some(position) = messages
                .iter()
                .position(|message| &message.message_id == after)
        {
            messages = messages.split_off(position + 1);
        }
        Ok(messages)
    }

    async fn fetch_channel_after(
        &self,
        channel_id: &DiscordChannelId,
        after: Option<&MessageId>,
    ) -> Result<Vec<InboundDm>, DiscordError> {
        let mut state = self.lock();
        if let Some(error) = state.fail_next_fetch.take() {
            return Err(error);
        }
        let messages: Vec<InboundDm> = state
            .thread_inbound
            .iter()
            .filter(|(candidate, _)| candidate == channel_id)
            .map(|(_, message)| message.clone())
            .collect();
        if let Some(after) = after
            && let Some(position) = messages
                .iter()
                .position(|message| message.message_id == *after)
        {
            return Ok(messages.into_iter().skip(position + 1).collect());
        }
        Ok(messages)
    }

    async fn fetch_own_channel_messages(
        &self,
        channel_id: &DiscordChannelId,
        limit: usize,
    ) -> Result<Vec<ChannelMessage>, DiscordError> {
        let mut state = self.lock();
        if let Some(error) = state.fail_next_fetch.take() {
            return Err(error);
        }
        Ok(state
            .channel_log
            .iter()
            .rev()
            .filter(|(channel, _)| channel == channel_id)
            .take(limit)
            .map(|(_, message)| message.clone())
            .collect())
    }

    async fn current_user_id(&self) -> Result<DiscordUserId, DiscordError> {
        Ok(DiscordUserId::new(
            self.lock()
                .bot_id
                .clone()
                .unwrap_or_else(|| "bot".to_string()),
        ))
    }

    async fn fetch_own_dms(
        &self,
        user_id: &DiscordUserId,
        _since: i64,
    ) -> Result<OwnHistory, DiscordError> {
        let mut state = self.lock();
        if let Some(error) = state.fail_next_fetch.take() {
            return Err(error);
        }
        if state.unreadable.contains(user_id) {
            return Err(DiscordError::MissingAccess);
        }
        let messages = state
            .dm_log
            .iter()
            .filter(|(candidate, _)| candidate == user_id)
            .map(|(_, message)| message.clone())
            .collect();
        Ok(Self::history(&mut state, messages))
    }

    async fn fetch_own_channel_history(
        &self,
        channel_id: &DiscordChannelId,
        _since: i64,
    ) -> Result<OwnHistory, DiscordError> {
        let mut state = self.lock();
        if let Some(error) = state.fail_next_fetch.take() {
            return Err(error);
        }
        let known = state
            .threads
            .iter()
            .any(|thread| &thread.channel_id == channel_id)
            || state
                .channel_log
                .iter()
                .any(|(channel, _)| channel == channel_id);
        if !known {
            return Err(DiscordError::Other("Discord API error 10003".to_string()));
        }
        let messages = state
            .channel_log
            .iter()
            .filter(|(channel, _)| channel == channel_id)
            .map(|(_, message)| message.clone())
            .collect();
        Ok(Self::history(&mut state, messages))
    }

    async fn fetch_own_threads(
        &self,
        channel_id: &DiscordChannelId,
        _since: i64,
    ) -> Result<Vec<ThreadHistory>, DiscordError> {
        let mut state = self.lock();
        if let Some(error) = state.fail_next_fetch.take() {
            return Err(error);
        }
        Ok(state
            .threads
            .iter()
            .filter(|thread| &thread.parent_id == channel_id)
            .map(|thread| ThreadHistory {
                thread_id: thread.channel_id.clone(),
                members: state
                    .thread_members
                    .iter()
                    .filter(|member| member.thread_id == thread.channel_id)
                    .map(|member| member.user_id.clone())
                    .collect(),
                history: OwnHistory {
                    messages: state
                        .channel_log
                        .iter()
                        .filter(|(channel, _)| channel == &thread.channel_id)
                        .map(|(_, message)| message.clone())
                        .collect(),
                    complete: true,
                },
            })
            .collect())
    }

    async fn edit_channel_message(
        &self,
        channel_id: &DiscordChannelId,
        message_id: &MessageId,
        message: OutboundMessage,
    ) -> Result<(), DiscordError> {
        let mut state = self.lock();
        if let Some(error) = state.fail_next_edit.take() {
            return Err(error);
        }
        let entry = state
            .channel_log
            .iter_mut()
            .find(|(channel, sent)| channel == channel_id && &sent.message_id == message_id)
            .ok_or(DiscordError::UnknownMessage)?;
        entry.1.content = message.content.clone();
        entry.1.custom_ids = custom_ids(&message.buttons);
        state.edits.push(EditedMessage {
            user_id: DiscordUserId::new(""),
            message_id: message_id.clone(),
            message,
        });
        Ok(())
    }

    async fn pin_channel_message(
        &self,
        channel_id: &DiscordChannelId,
        message_id: &MessageId,
    ) -> Result<(), DiscordError> {
        let mut state = self.lock();
        if let Some(error) = state.fail_next_pin.take() {
            return Err(error);
        }
        if !state
            .channel_log
            .iter()
            .any(|(channel, sent)| channel == channel_id && &sent.message_id == message_id)
        {
            return Err(DiscordError::UnknownMessage);
        }
        if !state
            .pins
            .iter()
            .any(|(channel, message)| channel == channel_id && message == message_id)
        {
            state.pins.push((channel_id.clone(), message_id.clone()));
        }
        Ok(())
    }

    async fn reply_ephemeral(
        &self,
        interaction: &InteractionRef,
        reply: InteractionReply,
    ) -> Result<(), DiscordError> {
        self.lock().replies.push(EphemeralReply {
            interaction_id: interaction.id.clone(),
            reply,
        });
        Ok(())
    }

    async fn reply_message(
        &self,
        interaction: &InteractionRef,
        reply: InteractionReply,
    ) -> Result<(), DiscordError> {
        self.lock().visible_replies.push(VisibleReply {
            interaction_id: interaction.id.clone(),
            reply,
        });
        Ok(())
    }

    async fn show_modal(
        &self,
        interaction: &InteractionRef,
        modal: ModalRequest,
    ) -> Result<(), DiscordError> {
        self.lock().modals.push(ShownModal {
            interaction_id: interaction.id.clone(),
            modal,
        });
        Ok(())
    }

    async fn update_interaction_message(
        &self,
        interaction: &InteractionRef,
        message: OutboundMessage,
    ) -> Result<(), DiscordError> {
        self.lock().updates.push(InteractionUpdate {
            interaction_id: interaction.id.clone(),
            message,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_dm_and_a_file_are_recorded() {
        let discord = FakeDiscord::new();
        let user = DiscordUserId::new("u1");
        let id = discord
            .send_dm(&user, OutboundMessage::text("Track S7F3A is yours"))
            .await
            .unwrap();
        assert_eq!(id, MessageId::new("m1"));
        discord
            .send_file(
                &user,
                OutboundFile {
                    nonce: None,
                    filename: "S7F3A.it".to_string(),
                    bytes: vec![1, 2, 3],
                    caption: "claim".to_string(),
                    buttons: Vec::new(),
                },
            )
            .await
            .unwrap();
        assert_eq!(discord.sent_dms().len(), 1);
        assert_eq!(discord.sent_files().len(), 1);
    }

    // D-113: the read path returns the button custom ids, so restore recovery
    // can open the sealed token. An edit replaces them.
    #[tokio::test]
    async fn the_own_history_carries_the_button_custom_ids() {
        let discord = FakeDiscord::new();
        let user = DiscordUserId::new("u1");
        let button = |id: &str| Button {
            custom_id: id.to_string(),
            label: "Leave event".to_string(),
            style: ButtonStyle::Secondary,
        };
        let id = discord
            .send_dm(
                &user,
                OutboundMessage {
                    content: "card".to_string(),
                    buttons: vec![button("swap:e:leave:tok1")],
                    ..OutboundMessage::default()
                },
            )
            .await
            .unwrap();
        discord
            .send_file(
                &user,
                OutboundFile {
                    filename: "x.it".to_string(),
                    caption: "file".to_string(),
                    buttons: vec![button("swap:e:leave:tok2")],
                    ..OutboundFile::default()
                },
            )
            .await
            .unwrap();
        let history = discord.fetch_own_dms(&user, 0).await.unwrap();
        assert_eq!(history.messages[0].custom_ids, ["swap:e:leave:tok1"]);
        assert_eq!(history.messages[1].custom_ids, ["swap:e:leave:tok2"]);
        discord
            .edit_dm(&user, &id, OutboundMessage::text("closed"))
            .await
            .unwrap();
        let history = discord.fetch_own_dms(&user, 0).await.unwrap();
        assert!(history.messages[0].custom_ids.is_empty());
    }

    #[test]
    fn the_upload_limit_is_the_adapter_default_and_can_change() {
        let discord = FakeDiscord::new();
        assert_eq!(discord.upload_limit(), UPLOAD_LIMIT_BYTES);
        discord.set_upload_limit(25 * 1024 * 1024);
        assert_eq!(discord.upload_limit(), 25 * 1024 * 1024);
    }

    #[tokio::test]
    async fn a_failure_can_be_injected() {
        let discord = FakeDiscord::new();
        discord.fail_next_dm(DiscordError::DmClosed);
        let result = discord
            .send_dm(&DiscordUserId::new("u1"), OutboundMessage::text("hello"))
            .await;
        assert_eq!(result, Err(DiscordError::DmClosed));
        assert!(discord.sent_dms().is_empty());
    }

    #[tokio::test]
    async fn inbound_messages_can_be_resumed_after_a_cursor() {
        let discord = FakeDiscord::new();
        let user = DiscordUserId::new("u1");
        for index in 1..=3 {
            discord.push_inbound(
                user.clone(),
                InboundDm {
                    author_id: None,
                    message_id: MessageId::new(format!("m{index}")),
                    content: format!("message {index}"),
                    attachments: vec![],
                },
            );
        }
        let messages = discord
            .fetch_dm_after(&user, Some(&MessageId::new("m1")))
            .await
            .unwrap();
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].message_id, MessageId::new("m2"));
    }
}
