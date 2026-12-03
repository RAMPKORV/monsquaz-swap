//! Discord adapter contract for Monsquaz Swap.
//!
//! The live Twilight gateway maps Discord payloads into these DTOs and calls
//! the application services through `DiscordPort`. Keeping the contract here
//! lets the scheduler, UI, and simulation use the same fake transport.

pub mod command;
pub mod custom_id;
pub mod gateway;
#[cfg(feature = "live")]
pub mod http;
pub mod ids;
pub mod inbound;
pub mod link;
pub mod port;
pub mod setup;
#[cfg(feature = "live")]
pub mod twilight;

pub use command::{SWAP_COMMAND, SlashCommand, parse_swap_subcommand};
pub use custom_id::{Action, CustomId, CustomIdError};
pub use gateway::{
    BackoffPolicy, Clock, GatewayConnector, GatewayError, GatewayHealth, GatewaySession,
    GatewayState, HealthSink, InboundHandler, SWAP_SUBCOMMANDS, SharedHealth, Supervisor,
    SystemClock, Timer, TokioTimer,
};
#[cfg(feature = "live")]
pub use http::{HttpAttachmentFetcher, HttpDiscordPort};
pub use ids::{DiscordChannelId, DiscordGuildId, DiscordUserId, MessageId};
pub use inbound::{DmAttachment, InboundEvent, InteractionRef};
pub use link::{
    LinkRefusal, MAX_LINK_REDIRECTS, is_public_ip, link_host, link_in, link_refusal, single_link,
};
pub use port::{
    AttachmentError, AttachmentFetcher, Button, ButtonStyle, ChannelMessage, DiscordError,
    DiscordPort, EphemeralReply, FakeAttachmentFetcher, FakeDiscord, InboundDm, InteractionReply,
    InteractionUpdate, ModalRequest, OutboundFile, OutboundMessage, OwnHistory, SelectMenu,
    SelectOption, SentDm, SentFile, ShownModal, ThreadHistory, UPLOAD_LIMIT_BYTES, VisibleReply,
    custom_ids,
};
pub use setup::{
    ApplicationInfo, BotIdentity, ChannelSummary, GuildSummary, MemberSummary,
    RECOMMENDED_PERMISSIONS, SetupDirectory, SetupError, TokenValidator, invite_url,
    validate_bot_token_shape,
};
#[cfg(all(feature = "live", feature = "test-proxy"))]
pub use twilight::connector_with_proxy;
#[cfg(feature = "live")]
pub use twilight::{
    TwilightConfig, TwilightConnector, TwilightSetup, TwilightTokenValidator, connector,
    subcommand_count,
};
