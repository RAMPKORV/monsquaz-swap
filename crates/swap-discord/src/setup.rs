use async_trait::async_trait;
use thiserror::Error;

const ADMINISTRATOR: u64 = 1 << 3;
const VIEW_CHANNEL: u64 = 1 << 10;
const SEND_MESSAGES: u64 = 1 << 11;
const EMBED_LINKS: u64 = 1 << 14;
const ATTACH_FILES: u64 = 1 << 15;
const READ_MESSAGE_HISTORY: u64 = 1 << 16;
const CREATE_PRIVATE_THREADS: u64 = 1 << 36;
const SEND_MESSAGES_IN_THREADS: u64 = 1 << 38;

/// What the bot needs to post event messages and files in a channel.
pub const POST_PERMISSIONS: u64 =
    VIEW_CHANNEL | SEND_MESSAGES | EMBED_LINKS | ATTACH_FILES | READ_MESSAGE_HISTORY;

/// What the private-thread fallback needs on top of `POST_PERMISSIONS`.
pub const THREAD_PERMISSIONS: u64 = CREATE_PRIVATE_THREADS | SEND_MESSAGES_IN_THREADS;

/// The invite asks for every permission the bot uses, and nothing more.
pub const RECOMMENDED_PERMISSIONS: u64 = POST_PERMISSIONS | THREAD_PERMISSIONS;

/// The Discord client names of the permissions the bot uses, in invite order.
const PERMISSION_NAMES: [(u64, &str); 7] = [
    (VIEW_CHANNEL, "View Channel"),
    (SEND_MESSAGES, "Send Messages"),
    (EMBED_LINKS, "Embed Links"),
    (ATTACH_FILES, "Attach Files"),
    (READ_MESSAGE_HISTORY, "Read Message History"),
    (CREATE_PRIVATE_THREADS, "Create Private Threads"),
    (SEND_MESSAGES_IN_THREADS, "Send Messages in Threads"),
];

/// The Discord names of the `needed` permissions that `granted` lacks.
pub fn missing_permissions(granted: u64, needed: u64) -> Vec<&'static str> {
    PERMISSION_NAMES
        .iter()
        .filter(|(bit, _)| needed & bit != 0 && granted & bit == 0)
        .map(|(_, name)| *name)
        .collect()
}

/// One channel permission overwrite. Role ids, user ids, and the guild id
/// (the everyone role) are distinct snowflakes, so the id alone names the
/// target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Overwrite {
    pub id: String,
    pub allow: u64,
    pub deny: u64,
}

/// The bot member as the permission calculation needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotMember<'a> {
    pub user_id: &'a str,
    pub role_ids: &'a [String],
    pub is_owner: bool,
}

/// Discord's effective channel permissions for one member: base role
/// permissions, then the everyone, role, and member overwrites.
pub fn channel_permissions(
    guild_id: &str,
    guild_roles: &[(String, u64)],
    member: &BotMember<'_>,
    overwrites: &[Overwrite],
) -> u64 {
    if member.is_owner {
        return u64::MAX;
    }
    let base = guild_roles
        .iter()
        .filter(|(id, _)| id == guild_id || member.role_ids.contains(id))
        .fold(0, |sum, (_, bits)| sum | bits);
    if base & ADMINISTRATOR != 0 {
        return u64::MAX;
    }
    let apply = |bits: u64, allow: u64, deny: u64| (bits & !deny) | allow;
    let mut bits = base;
    if let Some(everyone) = overwrites.iter().find(|o| o.id == guild_id) {
        bits = apply(bits, everyone.allow, everyone.deny);
    }
    let (allow, deny) = overwrites
        .iter()
        .filter(|o| member.role_ids.contains(&o.id))
        .fold((0, 0), |(allow, deny), o| (allow | o.allow, deny | o.deny));
    bits = apply(bits, allow, deny);
    if let Some(own) = overwrites.iter().find(|o| o.id == member.user_id) {
        bits = apply(bits, own.allow, own.deny);
    }
    // Discord drops everything when View Channel is missing, and the
    // message extras when Send Messages is missing.
    if bits & VIEW_CHANNEL == 0 {
        return 0;
    }
    if bits & SEND_MESSAGES == 0 {
        bits &= !(EMBED_LINKS | ATTACH_FILES);
    }
    bits
}

/// The application settings the setup checks. All come from
/// `GET /applications/@me`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplicationInfo {
    /// The OAuth2 client id for the invite. Old applications can have a bot
    /// user id that differs from it.
    pub id: String,
    /// The application owner, or the team owner. The test message default.
    pub owner: Option<MemberSummary>,
    /// "Requires OAuth2 Code Grant" on the Bot page. The invite fails when on.
    pub requires_code_grant: bool,
    /// "Server Members Intent" on the Bot page. The member picker needs it.
    pub members_intent: bool,
}

/// What the bot can do in one text channel of a guild.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelAccess {
    pub id: String,
    /// Effective permission bits for the bot.
    pub permissions: u64,
    /// Discord allows private threads only in plain text channels.
    pub private_threads: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotIdentity {
    pub id: String,
    pub username: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuildSummary {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelSummary {
    pub id: String,
    pub name: String,
    /// The everyone role cannot view the channel, so the bot role needs its
    /// own permission there.
    pub private: bool,
}

/// A Discord user the host can pick, such as the test message recipient.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberSummary {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SetupError {
    #[error("the bot token is empty")]
    EmptyToken,
    #[error("the bot token does not have the expected three-part shape")]
    InvalidShape,
    #[error("the bot token is not valid")]
    TokenRejected,
    #[error("the guild or channel is not valid")]
    InvalidSelection,
    #[error("the user id is not a Discord snowflake")]
    InvalidUserId,
    #[error("the bot cannot send a direct message to this user")]
    DmClosed,
    #[error("token validation failed: {0}")]
    Validation(String),
    #[error("Discord setup request failed: {0}")]
    Discord(String),
}

/// The live implementation calls the Discord REST API. The setup wizard uses
/// this trait so tests never touch the network.
#[async_trait]
pub trait TokenValidator: Send + Sync {
    async fn validate(&self, token: &str) -> Result<BotIdentity, SetupError>;
}

/// Directory and delivery operations for the setup wizard.
///
/// Each call takes the token because the host has not saved it yet. The
/// implementation must never print or persist the token.
#[async_trait]
pub trait SetupDirectory: Send + Sync {
    async fn validate_token(&self, token: &str) -> Result<BotIdentity, SetupError>;

    async fn guilds(&self, token: &str) -> Result<Vec<GuildSummary>, SetupError>;

    async fn channels(
        &self,
        token: &str,
        guild_id: &str,
    ) -> Result<Vec<ChannelSummary>, SetupError>;

    /// The bot application settings, with the owner. For a team application,
    /// the owner is the team owner.
    async fn application(&self, token: &str) -> Result<ApplicationInfo, SetupError>;

    /// The bot's effective permissions in each text channel of the guild.
    async fn channel_access(
        &self,
        token: &str,
        guild_id: &str,
    ) -> Result<Vec<ChannelAccess>, SetupError>;

    /// The human members of the guild that the bot can see.
    async fn members(&self, token: &str, guild_id: &str) -> Result<Vec<MemberSummary>, SetupError>;

    /// Send a test direct message and return the Discord message id.
    async fn send_test_dm(&self, token: &str, user_id: &str) -> Result<String, SetupError>;
}

pub fn validate_bot_token_shape(token: &str) -> Result<(), SetupError> {
    let token = token.trim();
    if token.is_empty() {
        return Err(SetupError::EmptyToken);
    }
    if token.len() < 20 {
        return Err(SetupError::InvalidShape);
    }
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 || parts.iter().any(|part| part.is_empty()) {
        return Err(SetupError::InvalidShape);
    }
    if !token
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    {
        return Err(SetupError::InvalidShape);
    }
    Ok(())
}

pub fn invite_url(application_id: &str, permissions: u64) -> String {
    format!(
        "https://discord.com/oauth2/authorize?client_id={application_id}&scope=bot%20applications.commands&permissions={permissions}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_token() -> String {
        format!("{}.{}.{}", "a".repeat(24), "b".repeat(6), "c".repeat(27))
    }

    #[test]
    fn a_three_part_token_is_accepted() {
        assert_eq!(validate_bot_token_shape(&valid_token()), Ok(()));
    }

    #[test]
    fn an_empty_or_short_token_is_refused() {
        assert_eq!(validate_bot_token_shape(""), Err(SetupError::EmptyToken));
        assert_eq!(
            validate_bot_token_shape("abc.def.ghi"),
            Err(SetupError::InvalidShape)
        );
    }

    #[test]
    fn a_token_with_an_unsafe_character_is_refused() {
        let token = format!("{}.{}.{}", "a".repeat(24), "b".repeat(6), "c".repeat(27));
        assert_eq!(
            validate_bot_token_shape(&format!("{token}!")),
            Err(SetupError::InvalidShape)
        );
    }

    // scenario: The app builds the invite for the bot
    #[test]
    fn the_invite_url_has_the_required_scopes() {
        let url = invite_url("123456789", RECOMMENDED_PERMISSIONS);
        assert!(url.contains("client_id=123456789"));
        assert!(url.contains("scope=bot%20applications.commands"));
        assert!(url.contains("permissions=343597501440"));
        // Only the permissions that a channel check names: no administrator,
        // no kick, no ban, no role or server management.
        let named = PERMISSION_NAMES
            .iter()
            .fold(0_u64, |sum, (bit, _)| sum | bit);
        assert_eq!(RECOMMENDED_PERMISSIONS, named);
        assert_eq!(RECOMMENDED_PERMISSIONS & ADMINISTRATOR, 0);
    }

    // scenario: The app builds the invite for the bot
    #[test]
    fn the_invite_permissions_cover_posts_files_and_private_threads() {
        let bits = [10, 11, 14, 15, 16, 36, 38];
        let expected = bits.iter().fold(0_u64, |sum, bit| sum | (1 << bit));
        assert_eq!(RECOMMENDED_PERMISSIONS, expected);
        assert_eq!(RECOMMENDED_PERMISSIONS, 343_597_501_440);
    }

    fn roles() -> Vec<(String, u64)> {
        vec![
            (
                "1".to_string(),
                VIEW_CHANNEL | SEND_MESSAGES | READ_MESSAGE_HISTORY,
            ),
            ("2".to_string(), POST_PERMISSIONS),
            ("3".to_string(), ADMINISTRATOR),
        ]
    }

    fn bot(role_ids: &[String]) -> BotMember<'_> {
        BotMember {
            user_id: "900",
            role_ids,
            is_owner: false,
        }
    }

    #[test]
    fn the_everyone_role_and_member_roles_add_up() {
        let member_roles = ["2".to_string()];
        let bits = channel_permissions("1", &roles(), &bot(&member_roles), &[]);
        assert_eq!(
            missing_permissions(bits, POST_PERMISSIONS),
            Vec::<&str>::new()
        );
        assert_eq!(
            missing_permissions(bits, THREAD_PERMISSIONS),
            vec!["Create Private Threads", "Send Messages in Threads"]
        );
    }

    #[test]
    fn a_private_channel_hides_itself_until_the_bot_role_is_added() {
        let member_roles = ["2".to_string()];
        let hidden = [Overwrite {
            id: "1".to_string(),
            allow: 0,
            deny: VIEW_CHANNEL,
        }];
        assert_eq!(
            channel_permissions("1", &roles(), &bot(&member_roles), &hidden),
            0
        );
        let added = [
            hidden[0].clone(),
            Overwrite {
                id: "2".to_string(),
                allow: VIEW_CHANNEL,
                deny: 0,
            },
        ];
        let bits = channel_permissions("1", &roles(), &bot(&member_roles), &added);
        assert!(missing_permissions(bits, POST_PERMISSIONS).is_empty());
    }

    #[test]
    fn a_member_overwrite_wins_over_a_role_overwrite() {
        let member_roles = ["2".to_string()];
        let overwrites = [
            Overwrite {
                id: "2".to_string(),
                allow: THREAD_PERMISSIONS,
                deny: 0,
            },
            Overwrite {
                id: "900".to_string(),
                allow: 0,
                deny: ATTACH_FILES,
            },
        ];
        let bits = channel_permissions("1", &roles(), &bot(&member_roles), &overwrites);
        assert_eq!(
            missing_permissions(bits, RECOMMENDED_PERMISSIONS),
            vec!["Attach Files"]
        );
    }

    #[test]
    fn no_send_messages_also_drops_files_and_links() {
        let member_roles = ["2".to_string()];
        let mute = [Overwrite {
            id: "1".to_string(),
            allow: 0,
            deny: SEND_MESSAGES,
        }];
        let bits = channel_permissions("1", &roles(), &bot(&member_roles), &mute);
        assert_eq!(
            missing_permissions(bits, POST_PERMISSIONS),
            vec!["Send Messages", "Embed Links", "Attach Files"]
        );
    }

    #[test]
    fn an_administrator_or_owner_has_every_permission() {
        let admin = ["3".to_string()];
        let deny_all = [Overwrite {
            id: "1".to_string(),
            allow: 0,
            deny: u64::MAX,
        }];
        assert_eq!(
            channel_permissions("1", &roles(), &bot(&admin), &deny_all),
            u64::MAX
        );
        let owner = BotMember {
            is_owner: true,
            ..bot(&[])
        };
        assert_eq!(
            channel_permissions("1", &roles(), &owner, &deny_all),
            u64::MAX
        );
    }
}
